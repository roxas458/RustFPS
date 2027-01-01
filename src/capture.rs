use crate::{correlation::Mode, metrics::FrameSample, presentmon};
use std::{path::Path, sync::mpsc::TryRecvError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    NativeApplication,
    NativeFlip,
    PresentMon,
}

impl Backend {
    pub const ALL: [Self; 3] = [Self::NativeApplication, Self::NativeFlip, Self::PresentMon];
    pub fn label(self) -> &'static str {
        match self {
            Self::NativeApplication => "Native ETW · application Present (experimental)",
            Self::NativeFlip => "Native ETW · displayed frames (direct flip; limited paths)",
            Self::PresentMon => "PresentMon · display changes",
        }
    }
    pub fn metric(self) -> &'static str {
        match self {
            Self::NativeApplication => "Present FPS",
            Self::NativeFlip => "Display FPS",
            Self::PresentMon => "Display FPS",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::NativeApplication => "application",
            Self::NativeFlip => "flip",
            Self::PresentMon => "presentmon",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == s)
    }
}

pub enum Message {
    Frame(FrameSample),
    Status(String),
    Exit,
    Gap,
}

pub enum Capture {
    PresentMon(presentmon::Monitor),
    #[cfg(windows)]
    Native(crate::native_etw::NativeMonitor),
}
impl Capture {
    pub fn start(backend: Backend, path: &Path, pid: u32) -> Result<Self, String> {
        match backend {
            Backend::PresentMon => presentmon::Monitor::start(path, pid).map(Self::PresentMon),
            Backend::NativeApplication | Backend::NativeFlip => {
                let mode = if backend == Backend::NativeFlip {
                    Mode::DirectFlip
                } else {
                    Mode::Application
                };
                #[cfg(windows)]
                {
                    crate::native_etw::NativeMonitor::start(pid, mode).map(Self::Native)
                }
                #[cfg(not(windows))]
                {
                    let _ = mode;
                    Err("Native graphics tracing requires Windows 10/11".into())
                }
            }
        }
    }
    pub fn receive(&self) -> Result<Message, TryRecvError> {
        match self {
            Self::PresentMon(m) => m.messages.try_recv(),
            #[cfg(windows)]
            Self::Native(m) => m.messages.try_recv(),
        }
    }
    pub fn dropped(&self) -> u64 {
        match self {
            Self::PresentMon(m) => m.dropped(),
            #[cfg(windows)]
            Self::Native(m) => m.dropped(),
        }
    }
}
