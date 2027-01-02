//! Ends the server when the launcher ends, however that happens.
//!
//! The launcher stops the server when it closes, but it can't if it crashes or is ended from
//! outside, like with Ctrl+C. A Windows job object covers those: Windows closes the launcher's
//! handle to the job when the launcher ends, and that ends every process in the job.

use std::os::windows::io::AsRawHandle;
use std::process::Child;

use win32job::{ExtendedLimitInfo, Job, JobError};

/// The child ends once the job is dropped.
pub fn end_with_launcher(child: &Child) -> Result<Job, JobError> {
    let mut limits = ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();

    let job = Job::create_with_limit_info(&limits)?;
    job.assign_process(child.as_raw_handle() as isize)?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn the_child_ends_with_the_job() {
        let mut command = Command::new("ping");
        command.args(["-n", "60", "127.0.0.1"]);
        command.stdout(Stdio::null());

        let mut child = command.spawn().unwrap();
        let job = end_with_launcher(&child).unwrap();

        thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_none());

        drop(job);

        for _ in 0..50 {
            if child.try_wait().unwrap().is_some() {
                return;
            }

            thread::sleep(Duration::from_millis(100));
        }

        child.kill().unwrap();
        panic!("the child kept running");
    }
}
