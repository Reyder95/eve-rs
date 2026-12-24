//! Throwaway scale test for step 0.7 of the plan. Fake ships in solar system actors, to see how
//! far the design goes before we build the real server on it.

mod movement;
mod random;
mod ship;
mod system;

use std::env;
use std::process;

use tokio::sync::mpsc;

use crate::random::Random;
use crate::ship::Ship;
use crate::system::{Message, Report, SolarSystem};

const USAGE: &str = "Usage:
  scale [ships] [seconds]";

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let ship_count = number_argument(&args, 1, 1_000);
    let seconds = number_argument(&args, 2, 60);

    println!("{ship_count} ships in one system for {seconds} seconds");

    let (sender, mailbox) = mpsc::channel(1_024);
    let actor = tokio::spawn(system::run(SolarSystem::new(1), mailbox, seconds));

    let mut random = Random::new(2);

    for _ in 0..ship_count {
        let ship = Ship::new(&mut random);

        match sender.send(Message::Arrive(ship)).await {
            Ok(()) => {}
            Err(_) => {
                println!("The system stopped before every ship arrived");
                return;
            }
        }
    }

    match actor.await {
        Ok(report) => print_report(&report),
        Err(error) => println!("The system crashed: {error}"),
    }
}

fn number_argument(args: &[String], index: usize, default: usize) -> usize {
    match args.get(index) {
        None => default,
        Some(text) => match text.parse() {
            Ok(number) => number,
            Err(_) => {
                println!("{USAGE}");
                process::exit(1);
            }
        },
    }
}

fn print_report(report: &Report) {
    let mut times = report.tick_times.clone();
    times.sort();

    if times.is_empty() {
        println!("No ticks ran");
        return;
    }

    let fastest = times[0];
    let median = times[times.len() / 2];
    let slowest = times[times.len() - 1];
    let last = report.last_tick;

    println!("Tick time: fastest {fastest:?}, median {median:?}, slowest {slowest:?} (budget 1s)");
    println!(
        "Last tick: {} at spots, {} in warp, {} pairs can see each other",
        last.at_spots, last.warping, last.visible_pairs
    );
    println!(
        "{} ships, {} view changes over the run",
        report.ships, report.view_changes
    );
}
