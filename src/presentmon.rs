//! ETW-based frame collection through Intel PresentMon's standalone CLI.
//! This is an external, independent process, not injection and not a mock ETW source.
//! A future release can replace this adapter with a native Rust ETW correlation engine.

use crate::metrics::FrameSample;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub enum MonitorMessage {
    Frame(FrameSample),
    Status(String),
    Exit,
}

/// Each capture belongs to a single selected PID. No external process is started
/// until the user explicitly clicks Start.
pub struct Monitor {
    child: Child,
    pub messages: Receiver<MonitorMessage>,
}

impl Monitor {
    pub fn start(binary: &Path, pid: u32) -> Result<Self, String> {
        if !binary.is_file() {
            return Err(format!(
                "PresentMon executable not found: {}. See README.",
                binary.display()
            ));
        }
        let mut child = Command::new(binary)
            .args([
                "--process_id",
                &pid.to_string(),
                "--output_stdout",
                "--no_console_stats",
                "--v1_metrics",
                "--exclude_dropped",
                "--no_track_gpu",
                "--no_track_input",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start PresentMon: {e}"))?;
        let stdout = child.stdout.take().ok_or("PresentMon stdout unavailable")?;
        let (sender, receiver) = mpsc::sync_channel(2048);
        thread::spawn(move || {
            let mut display_col = None;
            let mut pid_col = None;
            let mut saw_header = false;
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let fields: Vec<&str> = line.trim_start_matches('\u{feff}').split(',').collect();
                if let Some(position) = fields
                    .iter()
                    .position(|v| v.trim() == "MsBetweenDisplayChange")
                {
                    display_col = Some(position);
                    pid_col = fields.iter().position(|v| v.trim() == "ProcessID");
                    saw_header = true;
                    continue;
                }
                let (Some(col), Some(pid_index)) = (display_col, pid_col) else {
                    continue;
                };
                if fields
                    .get(pid_index)
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    != Some(pid)
                {
                    continue;
                }
                if let Some(sample) = fields
                    .get(col)
                    .and_then(|value| value.trim().parse::<f64>().ok())
                    .and_then(FrameSample::from_display_interval)
                {
                    match sender.try_send(MonitorMessage::Frame(sample)) {
                        Ok(()) | Err(mpsc::TrySendError::Full(_)) => {},
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                }
            }
            if !saw_header {
                let _ = sender.try_send(MonitorMessage::Status(
                    "PresentMon produced no compatible CSV header; verify CLI version and ETW permissions.".into()));
            }
            let _ = sender.try_send(MonitorMessage::Exit);
        });
        Ok(Self {
            child,
            messages: receiver,
        })
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn has_exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_real_capture_binary() {
        let missing = std::path::PathBuf::from("nonexistent-presentmon-test-binary.exe");
        assert!(Monitor::start(&missing, 1).is_err());
    }
}
