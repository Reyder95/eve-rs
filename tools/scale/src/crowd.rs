//! One system with everyone at the same spot, like Jita's undock or a big fight, at a few sizes.

use tokio::sync::mpsc;

use crate::random::Random;
use crate::ship::Ship;
use crate::summary::{percentile, readable_bytes};
use crate::system::{self, Message, Report, SolarSystem};

pub async fn run(sizes: &[usize], seconds: usize) {
    println!("Each size runs for {seconds} seconds. The budget for a tick is 1s.");
    println!();
    println!(
        "{:>6}  {:>12}  {:>12}  {:>12}  {:>12}  {:>12}  {:>8}",
        "Ships", "Tick median", "Tick 99th", "Slowest", "Latest start", "Sent a tick", "Views"
    );

    for size in sizes {
        let (sender, mailbox) = mpsc::unbounded_channel();
        let actor = tokio::spawn(system::run(SolarSystem::crowded(), mailbox, seconds));
        let mut random = Random::new(2);

        for id in 0..*size {
            let ship = Ship::new(id as u32, &mut random);
            let _ = sender.send(Message::Spawn(ship));
        }

        match actor.await {
            Ok(report) => print_row(*size, &report),
            Err(error) => println!("{size:>6}  the system crashed: {error}"),
        }
    }

    println!();
    println!(
        "Sent a tick and Views are medians: bytes queued to every client, and ships coming into or going out of view."
    );
}

fn print_row(size: usize, report: &Report) {
    if report.tick_times.is_empty() {
        println!("{size:>6}  no ticks ran");
        return;
    }

    let mut tick_times = report.tick_times.clone();
    let mut lateness = report.lateness.clone();
    let mut bytes_sent = report.bytes_sent.clone();
    let mut view_changes = report.view_changes.clone();

    tick_times.sort();
    lateness.sort();
    bytes_sent.sort();
    view_changes.sort();

    // Durations print their own units, but only line up once they're strings
    let median = format!("{:?}", percentile(&tick_times, 0.5));
    let high = format!("{:?}", percentile(&tick_times, 0.99));
    let slowest = format!("{:?}", percentile(&tick_times, 1.0));
    let latest = format!("{:?}", percentile(&lateness, 1.0));
    let sent = readable_bytes(percentile(&bytes_sent, 0.5));
    let views = percentile(&view_changes, 0.5);

    println!(
        "{size:>6}  {median:>12}  {high:>12}  {slowest:>12}  {latest:>12}  {sent:>12}  {views:>8}"
    );
}
