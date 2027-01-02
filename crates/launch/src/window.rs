//! Finding out when a client's window has opened, which is a while after its process starts.

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
use crate::start::CREATE_NO_WINDOW;

/// The ones of these processes that have a window on screen.
pub fn with_windows(process_ids: &[u32]) -> Result<Vec<u32>, String> {
    let query = query(process_ids);

    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", &query]);

    // The launcher has no console, so PowerShell would open a window of its own
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let output = match command.output() {
        Ok(output) => output,
        Err(error) => return Err(format!("couldn't check for client windows: {error}")),
    };

    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("couldn't check for client windows: {error}"));
    }

    let report = String::from_utf8_lossy(&output.stdout);
    Ok(read_ids(&report))
}

/// Asks about every process at once. One that has closed is left out, and `exit 0` keeps
/// PowerShell from calling that a failure.
fn query(process_ids: &[u32]) -> String {
    let mut ids = Vec::new();

    for id in process_ids {
        ids.push(id.to_string());
    }

    format!(
        "Get-Process -Id {} -ErrorAction SilentlyContinue | \
         Where-Object {{ $_.MainWindowHandle -ne 0 }} | ForEach-Object {{ $_.Id }}; exit 0",
        ids.join(",")
    )
}

/// One process ID on each line.
fn read_ids(report: &str) -> Vec<u32> {
    let mut ids = Vec::new();

    for line in report.lines() {
        if let Ok(id) = line.trim().parse() {
            ids.push(id);
        }
    }

    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_process_is_asked_about_at_once() {
        let query = query(&[12, 345]);

        assert!(query.starts_with("Get-Process -Id 12,345 "), "{query}");
        assert!(query.contains("{ $_.MainWindowHandle -ne 0 }"), "{query}");
    }

    #[test]
    fn the_ids_are_read_a_line_at_a_time() {
        assert_eq!(read_ids("30352\r\n5236\r\n"), [30352, 5236]);
        assert!(read_ids("").is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_process_that_is_not_there_has_no_window() {
        // Windows' process IDs are multiples of 4, so this is never one
        assert_eq!(with_windows(&[999_999]), Ok(vec![]));
    }
}
