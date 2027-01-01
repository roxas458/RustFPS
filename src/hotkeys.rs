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
    thread_id: u32,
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
            use std::{ptr::null_mut, sync::mpsc, thread};
            use windows_sys::Win32::{
                System::Threading::GetCurrentThreadId,
                UI::{
                    Input::KeyboardAndMouse::{
                        RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
                    },
                    WindowsAndMessaging::{
                        GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY,
                        WM_QUIT,
                    },
                },
            };

            let (sender, events) = mpsc::sync_channel(32);
            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);
            let worker = thread::Builder::new()
                .name("rustfps-hotkeys".into())
                .spawn(move || unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    let hwnd = null_mut();
                    PeekMessageW(&mut msg, hwnd, 0, 0, PM_NOREMOVE);
                    let thread_id = GetCurrentThreadId();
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

                    if ready_tx.send(Ok(thread_id)).is_err() {
                        UnregisterHotKey(hwnd, overlay_id);
                        UnregisterHotKey(hwnd, benchmark_id);
                        return;
                    }

                    // Block in the Windows message queue instead of waking every 20 ms.
                    loop {
                        let result = GetMessageW(&mut msg, hwnd, 0, 0);
                        if result == 0 {
                            break;
                        }
                        if result < 0 {
                            let _ = sender.try_send(Hotkey::Error(format!(
                                "GetMessageW failed ({})",
                                windows_sys::Win32::Foundation::GetLastError()
                            )));
                            break;
                        }
                        if msg.message == WM_HOTKEY {
                            if msg.wParam == overlay_id as usize {
                                let _ = sender.try_send(Hotkey::Overlay);
                            } else if msg.wParam == benchmark_id as usize {
                                let _ = sender.try_send(Hotkey::Benchmark);
                            }
                        }
                    }

                    UnregisterHotKey(hwnd, overlay_id);
                    UnregisterHotKey(hwnd, benchmark_id);
                })
                .map_err(|error| error.to_string())?;

            let thread_id = match ready_rx.recv() {
                Ok(Ok(thread_id)) => thread_id,
                Ok(Err(message)) => {
                    let _ = worker.join();
                    return Err(message);
                }
                Err(error) => {
                    let _ = worker.join();
                    return Err(format!(
                        "Global hotkey worker stopped during startup: {error}"
                    ));
                }
            };

            Ok(Self {
                events,
                overlay_key: overlay,
                benchmark_key: benchmark,
                thread_id,
                worker: Some(worker),
            })
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                PostThreadMessageW, WM_QUIT,
            };
            unsafe {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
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
