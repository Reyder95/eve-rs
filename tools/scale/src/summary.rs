//! Puts every system's report together into a few numbers.

use std::time::Duration;

use crate::system::Report;

pub fn print(reports: &[Report], seconds: usize) {
    let mut tick_times = Vec::new();
    let mut lateness = Vec::new();
    let mut view_changes = Vec::new();
    let mut bytes_sent = 0;
    let mut jumps_out = 0;
    let mut jumps_in = 0;
    let mut ships = 0;

    for report in reports {
        tick_times.extend_from_slice(&report.tick_times);
        lateness.extend_from_slice(&report.lateness);
        view_changes.extend_from_slice(&report.view_changes);
        jumps_out += report.jumps_out;

        for bytes in &report.bytes_sent {
            bytes_sent += bytes;
        }

        jumps_in += report.jumps_in;
        ships += report.ships;
    }

    if tick_times.is_empty() {
        println!("No ticks ran");
        return;
    }

    tick_times.sort();
    lateness.sort();
    view_changes.sort();

    let busy: Duration = tick_times.iter().sum();
    let busy_each_second = busy / seconds as u32;
    let all_view_changes: usize = view_changes.iter().sum();

    println!(
        "Tick time: median {:?}, 99th percentile {:?}, slowest {:?}",
        percentile(&tick_times, 0.5),
        percentile(&tick_times, 0.99),
        percentile(&tick_times, 1.0),
    );
    println!(
        "Tick lateness: median {:?}, 99th percentile {:?}, worst {:?}",
        percentile(&lateness, 0.5),
        percentile(&lateness, 0.99),
        percentile(&lateness, 1.0),
    );
    println!("Time spent ticking, all systems together: {busy_each_second:?} each second");
    println!(
        "View changes in one system's tick: median {}, 99th percentile {}, most {}",
        percentile(&view_changes, 0.5),
        percentile(&view_changes, 0.99),
        percentile(&view_changes, 1.0),
    );
    println!(
        "View changes, all systems together: {} each second",
        all_view_changes / seconds
    );
    println!(
        "Sent to clients, all systems together: {} each second",
        readable_bytes(bytes_sent / seconds)
    );
    println!(
        "Jumps: {jumps_out} sent, {jumps_in} arrived, {} each second",
        jumps_out / seconds
    );
    println!(
        "Ships: {ships} in systems at the end, {} were mid-jump when the run ended",
        jumps_out - jumps_in
    );
}

/// `fraction` of the way through a sorted list: 0.5 is the median, 1.0 the largest.
pub fn percentile<T: Copy>(sorted: &[T], fraction: f64) -> T {
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index]
}

pub fn readable_bytes(bytes: usize) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1_024 {
        format!("{:.1} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles() {
        let numbers: Vec<usize> = (1..=101).collect();

        assert_eq!(percentile(&numbers, 0.0), 1);
        assert_eq!(percentile(&numbers, 0.5), 51);
        assert_eq!(percentile(&numbers, 0.99), 100);
        assert_eq!(percentile(&numbers, 1.0), 101);
    }

    #[test]
    fn bytes_in_readable_units() {
        assert_eq!(readable_bytes(500), "500 B");
        assert_eq!(readable_bytes(2_048), "2.0 KB");
        assert_eq!(readable_bytes(3_145_728), "3.0 MB");
    }
}
