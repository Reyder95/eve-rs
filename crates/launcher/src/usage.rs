//! How much of the computer the server is using.

use std::thread;

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// In bytes.
    pub memory: u64,
    /// The percent of the whole computer's CPU, like in Task Manager.
    pub cpu: f32,
}

/// Kept between readings, since the CPU is measured from one reading to the next. The first
/// reading of a process is always 0%.
pub struct Meter {
    /// `None` if the computer doesn't allow reading it.
    system: Option<System>,
}

impl Default for Meter {
    fn default() -> Meter {
        Meter {
            system: System::new().ok(),
        }
    }
}

impl Meter {
    /// `None` if the process has ended.
    pub fn read(&mut self, process_id: u32) -> Option<Usage> {
        let system = self.system.as_mut()?;
        let id = Pid::from_u32(process_id);
        let kind = ProcessRefreshKind::nothing().with_memory().with_cpu();

        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), true, kind);

        let process = system.process(id)?;

        // 100% is one core here, so it's divided between all of them
        let cores = match thread::available_parallelism() {
            Ok(cores) => cores.get(),
            Err(_) => 1,
        };

        Some(Usage {
            memory: process.memory(),
            cpu: process.cpu_usage() / cores as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    #[test]
    fn a_running_process_uses_memory() {
        let usage = Meter::default().read(process::id()).unwrap();

        assert!(usage.memory > 0);
    }

    #[test]
    fn a_process_that_does_not_exist_has_no_usage() {
        assert_eq!(Meter::default().read(999_999_999), None);
    }
}
