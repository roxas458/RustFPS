use std::path::PathBuf;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Debug)]
pub struct GameProcess {
    pub pid: u32,
    pub name: String,
    pub exe: PathBuf,
    pub started_at: u64,
}

pub fn enumerate(system: &mut System) -> Vec<GameProcess> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut processes: Vec<_> = system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            let name = process.name().to_string_lossy().to_string();
            let exe = process.exe()?;
            if !name.to_ascii_lowercase().ends_with(".exe") || exe.as_os_str().is_empty() {
                return None;
            }
            Some(GameProcess {
                pid: pid.as_u32(),
                name,
                exe: exe.to_path_buf(),
                started_at: process.start_time(),
            })
        })
        .collect();
    processes.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then(a.pid.cmp(&b.pid))
    });
    processes
}

pub fn alive(system: &System, pid: u32) -> bool {
    system.process(Pid::from_u32(pid)).is_some()
}
