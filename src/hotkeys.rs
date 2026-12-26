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
    #[cfg(windows)]
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Hotkeys {
    pub fn start(overlay: u8, benchmark: u8) -> Result<Self, String> {
        if overlay == benchmark || !(1..=11).contains(&overlay) || !(1..=11).contains(&benchmark) {
            return Err("Choose two different F1–F11 hotkeys".into());
        }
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
            let worker = thread::Builder::new()
                .name("rustfps-hotkeys".into())
                .spawn(move || unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    let hwnd = std::ptr::null_mut();
                    // Ensure this thread has a message queue before registration.
                    PeekMessageW(&mut msg, hwnd, 0, 0, 0);
                    let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
                    let a = RegisterHotKey(hwnd, 1, mods, 111 + u32::from(overlay)) != 0;
                    let b = RegisterHotKey(hwnd, 2, mods, 111 + u32::from(benchmark)) != 0;
                    if !a || !b {
                        let _ = tx.try_send(Hotkey::Error(
                            "One or both global hotkeys are already in use or unavailable".into(),
                        ));
                    }
                    while !flag.load(Ordering::Acquire) {
                        while PeekMessageW(&mut msg, hwnd, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) != 0 {
                            if msg.wParam == 1 && a {
                                let _ = tx.try_send(Hotkey::Overlay);
                            } else if msg.wParam == 2 && b {
                                let _ = tx.try_send(Hotkey::Benchmark);
                            }
                        }
                        thread::sleep(Duration::from_millis(25));
                    }
                    if a {
                        UnregisterHotKey(hwnd, 1);
                    }
                    if b {
                        UnregisterHotKey(hwnd, 2);
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(Self {
                events,
                stop,
                worker: Some(worker),
            })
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
