//! Optional external reference display backend. No executable is bundled.
pub use crate::capture::Message as MonitorMessage;
use crate::metrics::FrameSample;
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TrySendError},
        Arc,
    },
    thread,
};

pub struct Monitor {
    child: Child,
    pub messages: Receiver<MonitorMessage>,
    dropped: Arc<AtomicU64>,
}
impl Monitor {
    pub fn start(binary: &Path, pid: u32) -> Result<Self, String> {
        if !binary.is_file() {
            return Err(format!(
                "PresentMon executable not found: {}",
                binary.display()
            ));
        }
        let mut command = Command::new(binary);
        command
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
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Failed to start PresentMon: {e}"))?;
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("PresentMon stdout unavailable".into());
        };
        let (sender, receiver) = mpsc::sync_channel(8192);
        let dropped = Arc::new(AtomicU64::new(0));
        let losses = dropped.clone();
        let reader=thread::Builder::new().name("rustfps-presentmon".into()).spawn(move ||{
            let mut columns=None;let mut chosen_chain=None;
            for line in BufReader::new(stdout).lines(){
                let Ok(line)=line else{break;};let fields=csv_fields(line.trim_start_matches('\u{feff}'));
                if let Some(display)=fields.iter().position(|v|v.trim()=="MsBetweenDisplayChange"){
                    columns=fields.iter().position(|v|v.trim()=="ProcessID").zip(fields.iter().position(|v|v.trim()=="SwapChainAddress")).map(|(p,c)|(display,p,c));continue;
                }
                let Some((display,pid_col,chain_col))=columns else{continue;};
                if fields.get(pid_col).and_then(|v|v.trim().parse::<u32>().ok())!=Some(pid){continue;}
                let Some(chain)=fields.get(chain_col).filter(|c|!c.trim().is_empty()) else{continue;};
                let Some(sample)=fields.get(display).and_then(|v|v.trim().parse().ok()).and_then(FrameSample::from_display_interval) else{continue;};
                if chosen_chain.as_ref().is_some_and(|c:&String|c!=chain){continue;}
                chosen_chain.get_or_insert_with(||chain.clone());
                match sender.try_send(MonitorMessage::Frame(sample)){
                    Ok(())=>{},Err(TrySendError::Full(_))=>{losses.fetch_add(1,Ordering::Relaxed);},Err(TrySendError::Disconnected(_))=>break,
                }
            }
            if columns.is_none(){let _=sender.try_send(MonitorMessage::Status("PresentMon produced no compatible CSV header (including SwapChainAddress). Check CLI version and ETW permissions.".into()));}
            let _=sender.try_send(MonitorMessage::Exit);
        });
        if let Err(e) = reader {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.to_string());
        }
        Ok(Self {
            child,
            messages: receiver,
            dropped,
        })
    }
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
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

/// CSV fields may contain commas and doubled quote escapes.
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    fields.push(field);
    fields
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_real_capture_binary() {
        assert!(Monitor::start(Path::new("nonexistent-presentmon-test-binary.exe"), 1).is_err());
    }
    #[test]
    fn csv_handles_quoted_fields() {
        assert_eq!(
            csv_fields("\"game,\"\"demo\"\".exe\",42,16.0"),
            vec!["game,\"demo\".exe", "42", "16.0"]
        );
    }
}
