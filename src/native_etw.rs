//! Windows ETW session, using public runtime and display provider manifests.
//! No DLL injection, kernel driver or other process modification.
use crate::{
    capture::Message,
    correlation::{Api, Mode, RuntimeCorrelator},
};
use std::{
    mem::{size_of, zeroed},
    ptr::null,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    core::GUID,
    Win32::System::{Diagnostics::Etw::*, Performance::QueryPerformanceFrequency},
};

// Public Microsoft ETW manifest identifiers. See docs/VALIDATION.md for references.
const DXGI: GUID = GUID {
    data1: 0xca11c036,
    data2: 0x0102,
    data3: 0x4a2d,
    data4: [0xa6, 0xad, 0xf0, 0x3c, 0xfe, 0xd5, 0xd3, 0xc9],
};
const D3D9: GUID = GUID {
    data1: 0x783aca0a,
    data2: 0x790e,
    data3: 0x4d7f,
    data4: [0x84, 0x51, 0xaa, 0x85, 0x05, 0x11, 0xc6, 0xb9],
};
const DXGK: GUID = GUID {
    data1: 0x802ec45a,
    data2: 0x1e99,
    data3: 0x4b83,
    data4: [0x99, 0x20, 0x87, 0xc9, 0x82, 0x77, 0xba, 0x9d],
};

fn matches(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[repr(C)]
struct Properties {
    header: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}
impl Properties {
    fn new() -> Self {
        let mut p: Self = unsafe { zeroed() };
        p.header.Wnode.BufferSize = size_of::<Self>() as u32;
        p.header.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.header.Wnode.ClientContext = 1; // QPC timestamps
        p.header.BufferSize = 64;
        p.header.MinimumBuffers = 16;
        p.header.MaximumBuffers = 128;
        p.header.FlushTimer = 1;
        p.header.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        p.header.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        p
    }
}
struct Session {
    handle: CONTROLTRACE_HANDLE,
    name: Vec<u16>,
}
impl Session {
    fn start() -> Result<Self, String> {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let name = wide(&format!("RustFPS-{}-{id}", std::process::id()));
        let mut properties = Properties::new();
        let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
        let status = unsafe { StartTraceW(&mut handle, name.as_ptr(), &mut properties.header) };
        if status != 0 {
            return Err(format!(
                "StartTraceW failed ({status}); check ETW permissions"
            ));
        }
        Ok(Self { handle, name })
    }
    fn enable<const N: usize>(
        &self,
        provider: &GUID,
        keywords: u64,
        ids: [u16; N],
        only_pid: Option<u32>,
    ) -> Result<(), String> {
        #[repr(C)]
        struct EventIdFilter<const N: usize> {
            include: u8,
            reserved: u8,
            count: u16,
            ids: [u16; N],
        }
        let filter = EventIdFilter {
            include: 1,
            reserved: 0,
            count: N as u16,
            ids,
        };
        let pid = only_pid.unwrap_or_default();
        let mut descriptors = [
            EVENT_FILTER_DESCRIPTOR {
                Ptr: &filter as *const _ as u64,
                Size: size_of::<EventIdFilter<N>>() as u32,
                Type: EVENT_FILTER_TYPE_EVENT_ID,
            },
            EVENT_FILTER_DESCRIPTOR {
                Ptr: &pid as *const u32 as u64,
                Size: size_of::<u32>() as u32,
                Type: EVENT_FILTER_TYPE_PID,
            },
        ];
        let mut parameters: ENABLE_TRACE_PARAMETERS = unsafe { zeroed() };
        parameters.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
        parameters.EnableFilterDesc = descriptors.as_mut_ptr();
        parameters.FilterDescCount = if only_pid.is_some() { 2 } else { 1 };
        let status = unsafe {
            EnableTraceEx2(
                self.handle,
                provider,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                5,
                keywords,
                0,
                0,
                &parameters,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "EnableTraceEx2 failed for {:08x} ({status})",
                provider.data1
            ))
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let mut p = Properties::new();
        unsafe {
            ControlTraceW(
                self.handle,
                self.name.as_ptr(),
                &mut p.header,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }
}

struct State {
    pid: u32,
    mode: Mode,
    correlation: RuntimeCorrelator,
    sender: SyncSender<Message>,
    dropped: Arc<AtomicU64>,
    lost: u64,
}
impl State {
    fn emit(&self, message: Message) {
        if let Err(TrySendError::Full(_)) = self.sender.try_send(message) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn gap(&mut self) {
        self.correlation.reset();
        self.dropped.fetch_add(1, Ordering::Relaxed);
        self.emit(Message::Gap);
    }
}

/// TDH decodes the real event schema (including 32-bit pointer payloads) rather
/// than relying on hardcoded payload offsets. No unknown schema is guessed.
unsafe fn property(record: &EVENT_RECORD, name: &str) -> Option<u64> {
    let mut wide_name = [0u16; 64];
    if name.len() >= wide_name.len() {
        return None;
    }
    for (i, c) in name.encode_utf16().enumerate() {
        wide_name[i] = c;
    }
    let desc = PROPERTY_DATA_DESCRIPTOR {
        PropertyName: wide_name.as_ptr() as u64,
        ArrayIndex: u32::MAX,
        Reserved: 0,
    };
    let mut size = 0;
    if TdhGetPropertySize(record, 0, null(), 1, &desc, &mut size) != 0
        || !matches!(size, 1 | 2 | 4 | 8)
    {
        return None;
    }
    let mut bytes = [0u8; 8];
    if TdhGetProperty(record, 0, null(), 1, &desc, size, bytes.as_mut_ptr()) != 0 {
        return None;
    }
    Some(u64::from_le_bytes(bytes))
}

unsafe extern "system" fn record_callback(ptr: *mut EVENT_RECORD) {
    let Some(record) = ptr.as_ref() else {
        return;
    };
    let Some(state) = (record.UserContext as *mut State).as_mut() else {
        return;
    };
    let h = &record.EventHeader;
    if h.TimeStamp <= 0 {
        return;
    }
    let ticks = h.TimeStamp as u64;
    let id = h.EventDescriptor.Id;
    let pid = h.ProcessId;
    let tid = h.ThreadId;
    let mut sample = None;
    let api = if matches(&h.ProviderId, &DXGI) {
        Some(Api::Dxgi)
    } else if matches(&h.ProviderId, &D3D9) {
        Some(Api::D3d9)
    } else {
        None
    };
    if let Some(api) = api {
        if pid != state.pid {
            return;
        }
        let is_start = matches!((api, id), (Api::Dxgi, 0x2a | 0x37) | (Api::D3d9, 1));
        let is_stop = matches!((api, id), (Api::Dxgi, 0x2b | 0x38) | (Api::D3d9, 2));
        if is_start {
            let chain_name = if api == Api::Dxgi {
                "pIDXGISwapChain"
            } else {
                "pSwapchain"
            };
            if let (Some(chain), Some(flags)) =
                (property(record, chain_name), property(record, "Flags"))
            {
                state
                    .correlation
                    .start(pid, tid, api, chain, flags as u32, ticks);
            } else {
                state.gap();
            }
        } else if is_stop {
            if let Some(result) = property(record, "Result") {
                sample = state.correlation.stop(pid, tid, api, result as u32, ticks);
            } else {
                state.gap();
            }
        }
    } else if state.mode == Mode::DirectFlip && matches(&h.ProviderId, &DXGK) {
        match id {
            0xa8 if pid == state.pid => {
                if let Some(mmio) = property(record, "MMIOFlip") {
                    state.correlation.flip(pid, tid, mmio != 0);
                }
            }
            0xab | 0xd7 | 0xfc if pid == state.pid => state.correlation.composed(pid, tid),
            0xb2 => {
                if let Some(seq) = property(record, "SubmitSequence") {
                    let present = pid == state.pid
                        && (property(record, "PacketType") == Some(3)
                            || property(record, "bPresent").is_some_and(|x| x != 0));
                    state
                        .correlation
                        .submit(pid, tid, seq as u32, present, ticks);
                }
            }
            0x74 => {
                if let (Some(seq), Some(flags)) = (
                    property(record, "FlipSubmitSequence"),
                    property(record, "Flags"),
                ) {
                    if flags & 2 != 0 {
                        sample = state.correlation.screen(seq as u32, ticks);
                    }
                }
            }
            0x11 => {
                if let Some(fence) = property(record, "FlipFenceId") {
                    sample = state.correlation.screen((fence >> 32) as u32, ticks);
                }
            }
            _ => {}
        }
    }
    if state.correlation.take_overflow() {
        state.gap();
    }
    if let Some(frame) = sample {
        state.emit(Message::Frame(frame));
    }
}

unsafe extern "system" fn buffer_callback(ptr: *mut EVENT_TRACE_LOGFILEW) -> u32 {
    if let Some(log) = ptr.as_ref() {
        if let Some(state) = (log.Context as *mut State).as_mut() {
            let lost = u64::from(log.EventsLost) + u64::from(log.LogfileHeader.BuffersLost);
            if lost != state.lost {
                state.lost = lost;
                state.gap();
            }
        }
    }
    1
}

pub struct NativeMonitor {
    session: Option<Session>,
    handle: u64,
    closed: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pub messages: Receiver<Message>,
    dropped: Arc<AtomicU64>,
}
fn close_once(handle: u64, closed: &AtomicBool) {
    if !closed.swap(true, Ordering::AcqRel) {
        unsafe {
            CloseTrace(PROCESSTRACE_HANDLE { Value: handle });
        }
    }
}
impl NativeMonitor {
    pub fn start(pid: u32, mode: Mode) -> Result<Self, String> {
        let mut frequency = 0i64;
        if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0 || frequency <= 0 {
            return Err("QPC unavailable".into());
        }
        let session = Session::start()?;
        session.enable(&DXGI, 2, [0x2a, 0x2b, 0x37, 0x38], Some(pid))?;
        session.enable(&D3D9, 2, [1, 2], Some(pid))?;
        if mode == Mode::DirectFlip {
            session.enable(&DXGK, 1, [0xa8, 0xab, 0xd7, 0xfc, 0xb2, 0x74, 0x11], None)?;
        }
        let (sender, messages) = mpsc::sync_channel(8192);
        let dropped = Arc::new(AtomicU64::new(0));
        let mut state = Box::new(State {
            pid,
            mode,
            correlation: RuntimeCorrelator::new(pid, frequency as u64, mode),
            sender,
            dropped: dropped.clone(),
            lost: 0,
        });
        let mut log: EVENT_TRACE_LOGFILEW = unsafe { zeroed() };
        log.LoggerName = session.name.as_ptr() as *mut u16;
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP
            | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(record_callback);
        log.BufferCallback = Some(buffer_callback);
        log.Context = (&mut *state as *mut State).cast();
        let handle = unsafe { OpenTraceW(&mut log) }.Value;
        if handle == u64::MAX {
            return Err(format!(
                "OpenTraceW failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let closed = Arc::new(AtomicBool::new(false));
        let worker_closed = closed.clone();
        let worker = match thread::Builder::new()
            .name("rustfps-etw".into())
            .spawn(move || {
                let trace = PROCESSTRACE_HANDLE { Value: handle };
                let status = unsafe { ProcessTrace(&trace, 1, null(), null()) };
                close_once(handle, &worker_closed);
                if status != 0 && status != 1223 {
                    state.emit(Message::Status(format!("ProcessTrace stopped ({status})")));
                }
                state.emit(Message::Exit);
                // State must remain allocated for the entire ProcessTrace call.
                drop(state);
            }) {
            Ok(worker) => worker,
            Err(e) => {
                close_once(handle, &closed);
                return Err(e.to_string());
            }
        };
        Ok(Self {
            session: Some(session),
            handle,
            closed,
            worker: Some(worker),
            messages,
            dropped,
        })
    }
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}
impl Drop for NativeMonitor {
    fn drop(&mut self) {
        self.session.take(); // Stop the owned session, never another program's session.
        close_once(self.handle, &self.closed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Windows ETW session permissions; runs separately on Windows CI"]
    fn owned_native_session_start_stop() {
        for mode in [Mode::Application, Mode::DirectFlip] {
            let monitor =
                NativeMonitor::start(std::process::id(), mode).expect("start owned ETW session");
            let session = monitor.session.as_ref().unwrap();
            let name = session.name.clone();
            let mut props = Properties::new();
            let rc = unsafe {
                ControlTraceW(
                    session.handle,
                    name.as_ptr(),
                    &mut props.header,
                    EVENT_TRACE_CONTROL_QUERY,
                )
            };
            assert_eq!(rc, 0, "query active session");
            drop(monitor);
            let mut props = Properties::new();
            let rc = unsafe {
                ControlTraceW(
                    CONTROLTRACE_HANDLE { Value: 0 },
                    name.as_ptr(),
                    &mut props.header,
                    EVENT_TRACE_CONTROL_QUERY,
                )
            };
            assert_eq!(
                rc, 4201,
                "owned session should no longer exist (ERROR_WMI_INSTANCE_NOT_FOUND)"
            );
        }
    }
}
