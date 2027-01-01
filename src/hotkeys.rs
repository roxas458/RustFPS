//! Register explicit system hotkeys; no general keyboard capture.
use std::sync::mpsc::Receiver;
#[derive(Debug)]
pub enum Hotkey {
    Overlay,
    Benchmark,
    Error(String),
}

pub struct Hotkeys {
    pub events: Receiver<Hotkey>,
    overlay_key: u8,
    benchmark_key: u8,
    #[cfg(windows)]
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    worker: Option<std::thread::JoinHandle<()>>,
}
fn validate_keys(overlay: u8, benchmark: u8) -> Result<(), String> {
    if overlay == benchmark || !(1..=11).contains(&overlay) || !(1..=11).contains(&benchmark) {
        Err("Choose two different F1–F11 hotkeys".into())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn virtual_key(function_key: u8) -> u32 {
    0x70 + u32::from(function_key - 1)
}

impl Hotkeys {
    pub fn keys(&self) -> (u8, u8) {
        (self.overlay_key, self.benchmark_key)
    }

    pub fn start(overlay: u8, benchmark: u8) -> Result<Self, String> {
        validate_keys(overlay, benchmark)?;

        #[cfg(not(windows))]
        {
            Err("Global hotkeys require Windows".into())
        }
        #[cfg(windows)]
        {
            use std::{
                sync::{
                    atomic::{AtomicBool, Ordering},
                    mpsc, Arc,
                },
                thread,
                time::Duration,
            };
            use windows_sys::Win32::UI::{
                Input::KeyboardAndMouse::{
                    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
                },
                WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY},
            };

            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let (tx, events) = mpsc::sync_channel(32);
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

            let worker = thread::Builder::new()
                .name("rustfps-hotkeys".into())
                .spawn(move || unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    let hwnd = std::ptr::null_mut();
                    // Creating the queue on this thread is required before RegisterHotKey.
                    PeekMessageW(&mut msg, hwnd, 0, 0, 0);
                    let modifiers = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
                    let overlay_id = 1;
                    let benchmark_id = 2;
                    let overlay_ok =
                        RegisterHotKey(hwnd, overlay_id, modifiers, virtual_key(overlay)) != 0;
                    let benchmark_ok =
                        RegisterHotKey(hwnd, benchmark_id, modifiers, virtual_key(benchmark)) != 0;

                    if !overlay_ok || !benchmark_ok {
                        if overlay_ok {
                            UnregisterHotKey(hwnd, overlay_id);
                        }
                        if benchmark_ok {
                            UnregisterHotKey(hwnd, benchmark_id);
                        }
                        let message = match (overlay_ok, benchmark_ok) {
                            (false, false) => {
                                "Both Ctrl+Shift+F hotkeys are unavailable".to_string()
                            }
                            (false, true) => {
                                "Ctrl+Shift+F overlay hotkey is already in use".to_string()
                            }
                            (true, false) => {
                                "Ctrl+Shift+F benchmark hotkey is already in use".to_string()
                            }
                            (true, true) => unreachable!(),
                        };
                        let _ = ready_tx.send(Err(message));
                        return;
                    }

                    if ready_tx.send(Ok(())).is_err() {
                        UnregisterHotKey(hwnd, overlay_id);
                        UnregisterHotKey(hwnd, benchmark_id);
                        return;
                    }

                    while !flag.load(Ordering::Acquire) {
                        while PeekMessageW(&mut msg, hwnd, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                            if msg.wParam == overlay_id as usize {
                                let _ = tx.try_send(Hotkey::Overlay);
                            } else if msg.wParam == benchmark_id as usize {
                                let _ = tx.try_send(Hotkey::Benchmark);
                            }
                        }
                        thread::sleep(Duration::from_millis(20));
                    }

                    UnregisterHotKey(hwnd, overlay_id);
                    UnregisterHotKey(hwnd, benchmark_id);
                })
                .map_err(|error| error.to_string())?;

            match ready_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(Ok(())) => Ok(Self {
                    events,
                    overlay_key: overlay,
                    benchmark_key: benchmark,
                    stop,
                    worker: Some(worker),
                }),
                Ok(Err(message)) => {
                    let _ = worker.join();
                    Err(message)
                }
                Err(error) => {
                    stop.store(true, Ordering::Release);
                    worker.thread().unpark();
                    let _ = worker.join();
                    Err(format!("Global hotkey registration timed out: {error}"))
                }
            }
        }
    }
}
impl Drop for Hotkeys {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            self.stop.store(true, std::sync::atomic::Ordering::Release);
            if let Some(t) = self.worker.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_selection_requires_distinct_f1_to_f11_keys() {
        assert!(validate_keys(8, 9).is_ok());
        assert!(validate_keys(1, 11).is_ok());
        assert!(validate_keys(8, 8).is_err());
        assert!(validate_keys(0, 9).is_err());
        assert!(validate_keys(8, 12).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn function_key_virtual_codes_match_windows_constants() {
        assert_eq!(virtual_key(1), 0x70);
        assert_eq!(virtual_key(8), 0x77);
        assert_eq!(virtual_key(11), 0x7a);
    }
}
