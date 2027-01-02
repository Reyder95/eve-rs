//! How much of the computer the server is using, and the most it has used since it started.
//!
//! It's read once a second in a thread of its own. The page can't do it, since Windows slows the
//! page down while the launcher is minimized.

use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// In bytes.
    pub memory: u64,
    /// The percent of the whole computer's CPU, like in Task Manager.
    pub cpu: f32,
    pub peak_memory: u64,
    pub peak_cpu: f32,
}

/// One reading of a process.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    memory: u64,
    cpu: f32,
}

/// The usage of one process, until it ends.
pub struct Watch {
    usage: Arc<Mutex<Option<Usage>>>,
}

impl Watch {
    pub fn start(process_id: u32) -> Watch {
        let usage = Arc::new(Mutex::new(None));
        let watched = usage.clone();

        thread::spawn(move || watch(process_id, &watched));

        Watch { usage }
    }

    /// `None` until the first reading, and after the process has ended.
    pub fn usage(&self) -> Option<Usage> {
        *lock(&self.usage)
    }
}

fn watch(process_id: u32, usage: &Mutex<Option<Usage>>) {
    let mut system = match System::new() {
        Ok(system) => system,
        Err(error) => {
            println!("Couldn't read the server's RAM and CPU: {error}");
            return;
        }
    };

    // The CPU is measured from one reading to the next, so the first one is always 0%
    while let Some(reading) = read(&mut system, process_id) {
        let before = *lock(usage);
        *lock(usage) = Some(add_reading(before, reading));

        thread::sleep(INTERVAL);
    }

    *lock(usage) = None;
}

/// `None` if the process has ended.
fn read(system: &mut System, process_id: u32) -> Option<Reading> {
    let id = Pid::from_u32(process_id);
    let kind = ProcessRefreshKind::nothing().with_memory().with_cpu();

    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), true, kind);

    let process = system.process(id)?;

    // 100% is one core here, so it's divided between all of them
    let cores = match thread::available_parallelism() {
        Ok(cores) => cores.get(),
        Err(_) => 1,
    };

    Some(Reading {
        memory: process.memory(),
        cpu: process.cpu_usage() / cores as f32,
    })
}

fn add_reading(before: Option<Usage>, reading: Reading) -> Usage {
    let (peak_memory, peak_cpu) = match before {
        Some(before) => (before.peak_memory, before.peak_cpu),
        None => (0, 0.0),
    };

    Usage {
        memory: reading.memory,
        cpu: reading.cpu,
        peak_memory: peak_memory.max(reading.memory),
        peak_cpu: peak_cpu.max(reading.cpu),
    }
}

fn lock(usage: &Mutex<Option<Usage>>) -> MutexGuard<'_, Option<Usage>> {
    match usage.lock() {
        Ok(usage) => usage,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peak_stays_when_the_usage_drops() {
        let high = Reading {
            memory: 500,
            cpu: 2.0,
        };

        let low = Reading {
            memory: 300,
            cpu: 6.0,
        };

        let usage = add_reading(Some(add_reading(None, high)), low);

        let expected = Usage {
            memory: 300,
            cpu: 6.0,
            peak_memory: 500,
            peak_cpu: 6.0,
        };

        assert_eq!(usage, expected);
    }

    #[cfg(windows)]
    #[test]
    fn a_process_is_watched_until_it_ends() {
        use std::process::{Command, Stdio};

        let mut command = Command::new("ping");
        command.args(["-n", "60", "127.0.0.1"]);
        command.stdout(Stdio::null());

        let mut child = command.spawn().unwrap();
        let watch = Watch::start(child.id());

        assert!(wait_for(&watch, true), "it was never read");
        assert!(watch.usage().unwrap().peak_memory > 0);

        child.kill().unwrap();
        child.wait().unwrap();

        assert!(wait_for(&watch, false), "it was still read after it ended");
    }

    /// Waits up to 5 seconds until there's a reading, or until there isn't one.
    #[cfg(windows)]
    fn wait_for(watch: &Watch, reading: bool) -> bool {
        for _ in 0..100 {
            if watch.usage().is_some() == reading {
                return true;
            }

            thread::sleep(Duration::from_millis(50));
        }

        false
    }
}
