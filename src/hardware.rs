//! Low-frequency hardware samples, isolated from frame/event processing.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Clone, Debug, Default)]
pub struct HardwareSample {
    pub cpu: Option<f32>,
    pub ram_used: u64,
    pub ram_total: u64,
    pub gpu_busiest_engine: Option<f64>,
    pub dedicated_gpu_bytes: Option<f64>,
}

pub struct HardwareMonitor {
    pub samples: Receiver<HardwareSample>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl HardwareMonitor {
    pub fn start() -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (sender, samples) = mpsc::sync_channel(2);
        let worker = thread::Builder::new()
            .name("rustfps-hardware".into())
            .spawn(move || {
                let mut sys = sysinfo::System::new();
                sys.refresh_cpu_usage();
                #[cfg(windows)]
                let gpu = windows_gpu::GpuCounters::open();
                while !flag.load(Ordering::Acquire) {
                    thread::park_timeout(Duration::from_secs(1));
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    sys.refresh_cpu_usage();
                    sys.refresh_memory();
                    #[cfg(windows)]
                    let (gpu_busiest_engine, dedicated_gpu_bytes) =
                        gpu.as_ref().map(|g| g.read()).unwrap_or_default();
                    #[cfg(not(windows))]
                    let (gpu_busiest_engine, dedicated_gpu_bytes) = (None, None);
                    let cpu = sys.global_cpu_usage();
                    let frame = HardwareSample {
                        cpu: cpu.is_finite().then_some(cpu),
                        ram_used: sys.used_memory(),
                        ram_total: sys.total_memory(),
                        gpu_busiest_engine,
                        dedicated_gpu_bytes,
                    };
                    match sender.try_send(frame) {
                        Ok(()) | Err(mpsc::TrySendError::Full(_)) => {}
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                }
            })?;
        Ok(Self {
            samples,
            stop,
            worker: Some(worker),
        })
    }
}
impl Drop for HardwareMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[cfg(windows)]
mod windows_gpu {
    use std::{
        collections::HashMap,
        mem::size_of,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::System::Performance::*;

    pub struct GpuCounters {
        query: isize,
        engine: Option<isize>,
        memory: Option<isize>,
    }
    impl GpuCounters {
        pub fn open() -> Option<Self> {
            unsafe {
                let mut query = 0;
                if PdhOpenQueryW(null(), 0, &mut query) != 0 {
                    return None;
                }
                let counter = |path: &str| {
                    let name: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
                    let mut c = 0;
                    (PdhAddEnglishCounterW(query, name.as_ptr(), 0, &mut c) == 0).then_some(c)
                };
                let engine = counter(r"\GPU Engine(*)\Utilization Percentage");
                let memory = counter(r"\GPU Adapter Memory(*)\Dedicated Usage");
                let this = Self {
                    query,
                    engine,
                    memory,
                };
                PdhCollectQueryData(query); // Prime rate counters before the first sample.
                (engine.is_some() || memory.is_some()).then_some(this)
            }
        }
        pub fn read(&self) -> (Option<f64>, Option<f64>) {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return (None, None);
                }
                let engine = self.engine.and_then(|c| array(c)).and_then(|values| {
                    let mut totals: HashMap<String, f64> = HashMap::new();
                    for (name, value) in values {
                        // GPU Engine instance includes PID followed by adapter+engine identity.
                        let key = name.find("_luid_").map(|i| &name[i..]).unwrap_or(&name);
                        *totals.entry(key.into()).or_default() += value;
                    }
                    totals
                        .into_values()
                        .reduce(f64::max)
                        .map(|v| v.clamp(0.0, 100.0))
                });
                let memory = self.memory.and_then(|c| array(c)).and_then(|values| {
                    (!values.is_empty()).then(|| {
                        if let Some((_, total)) = values
                            .iter()
                            .find(|(n, _)| n.eq_ignore_ascii_case("_Total"))
                        {
                            *total
                        } else {
                            values.into_iter().map(|(_, v)| v).sum()
                        }
                    })
                });
                (engine, memory)
            }
        }
    }
    impl Drop for GpuCounters {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }

    unsafe fn array(counter: isize) -> Option<Vec<(String, f64)>> {
        let mut bytes = 0u32;
        let mut count = 0u32;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, null_mut())
            != PDH_MORE_DATA
            || bytes == 0
            || bytes > 16 * 1024 * 1024
        {
            return None;
        }
        // u64-aligned backing storage for the returned array and strings.
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        if PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            buffer.as_mut_ptr().cast(),
        ) != 0
        {
            return None;
        }
        if count as usize > buffer.len() * 8 / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() {
            return None;
        }
        let items = std::slice::from_raw_parts(
            buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            count as usize,
        );
        let mut out = Vec::new();
        let begin = buffer.as_ptr() as usize;
        let end = begin + buffer.len() * 8;
        for item in items {
            if !matches!(
                item.FmtValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) {
                continue;
            }
            let v = item.FmtValue.Anonymous.doubleValue;
            let address = item.szName as usize;
            if !v.is_finite() || v < 0.0 || address < begin || address >= end || address % 2 != 0 {
                continue;
            }
            let data = std::slice::from_raw_parts(item.szName, (end - address) / 2);
            let Some(len) = data.iter().position(|&x| x == 0) else {
                continue;
            };
            out.push((String::from_utf16_lossy(&data[..len]), v));
        }
        Some(out)
    }
}
