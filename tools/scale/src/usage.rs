//! How much memory and CPU this process is using.

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, get_current_pid};

pub struct Sample {
    pub memory_bytes: u64,
    /// CPU time used since the process started, added up across every core.
    pub cpu_milliseconds: u64,
}

pub fn sample() -> Option<Sample> {
    let pid = match get_current_pid() {
        Ok(pid) => pid,
        Err(_) => return None,
    };

    let mut system = match System::new() {
        Ok(system) => system,
        Err(_) => return None,
    };

    let what = ProcessRefreshKind::nothing().with_memory().with_cpu();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, what);

    if let Some(process) = system.process(pid) {
        return Some(Sample {
            memory_bytes: process.memory(),
            cpu_milliseconds: process.accumulated_cpu_time(),
        });
    }

    None
}
