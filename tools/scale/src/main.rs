//! Throwaway scale test for step 0.7 of the plan. Fake ships in solar system actors, to see how
//! far the design goes before we build the real server on it.

mod cluster;
mod crowd;
mod movement;
mod random;
mod ship;
mod summary;
mod system;
mod usage;

use std::env;
use std::process;
use std::thread;
use std::time::Duration;

use crate::random::Random;
use crate::ship::Ship;
use crate::system::Message;
use crate::usage::Sample;

const USAGE: &str = "Usage:
  scale cluster [pilots] [systems] [seconds]
  scale crowd [seconds] [ship counts...]";

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();

    let command = match args.get(1) {
        Some(command) => command.as_str(),
        None => "",
    };

    match command {
        "cluster" => run_cluster(&args).await,
        "crowd" => {
            let seconds = number_argument(&args, 2, 30);
            let mut sizes = Vec::new();

            for index in 3..args.len() {
                sizes.push(number_argument(&args, index, 0));
            }

            if sizes.is_empty() {
                sizes = vec![100, 300, 1_000, 2_000];
            }

            crowd::run(&sizes, seconds).await;
        }
        _ => println!("{USAGE}"),
    }
}

async fn run_cluster(args: &[String]) {
    let pilots = number_argument(args, 2, 15_000);
    let systems = number_argument(args, 3, 3_000);
    let seconds = number_argument(args, 4, 60);

    if systems == 0 {
        println!("{USAGE}");
        process::exit(1);
    }

    println!("{pilots} pilots in {systems} systems for {seconds} seconds");

    let before = usage::sample();
    let mut random = Random::new(1);
    let cluster = cluster::build(systems, &mut random);

    for id in 0..pilots {
        let ship = Ship::new(id as u32, &mut random);
        let system = random.below(systems);
        let _ = cluster.mailboxes[system].send(Message::Spawn(ship));
    }

    let mut actors = Vec::new();

    for (solar_system, mailbox) in cluster.systems {
        actors.push(tokio::spawn(system::run(solar_system, mailbox, seconds)));
    }

    // Halfway through, while every system is busy
    tokio::time::sleep(Duration::from_secs(seconds as u64) / 2).await;
    let halfway = usage::sample();

    let mut reports = Vec::new();

    for actor in actors {
        match actor.await {
            Ok(report) => reports.push(report),
            Err(error) => println!("A system crashed: {error}"),
        }
    }

    let after = usage::sample();

    summary::print(&reports, seconds);
    print_usage(before, halfway, after, pilots, seconds);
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

fn print_usage(
    before: Option<Sample>,
    halfway: Option<Sample>,
    after: Option<Sample>,
    pilots: usize,
    seconds: usize,
) {
    let (before, halfway, after) = match (before, halfway, after) {
        (Some(before), Some(halfway), Some(after)) => (before, halfway, after),
        _ => {
            println!("Couldn't read this process's memory and CPU use");
            return;
        }
    };

    let megabytes = halfway.memory_bytes as f64 / 1_048_576.0;
    let grown = halfway.memory_bytes.saturating_sub(before.memory_bytes);

    if pilots > 0 {
        let per_pilot = grown as f64 / pilots as f64;
        println!(
            "Memory: {megabytes:.1} MB halfway through, about {per_pilot:.0} bytes per pilot with the systems included"
        );
    } else {
        println!("Memory: {megabytes:.1} MB halfway through");
    }

    let cores = match thread::available_parallelism() {
        Ok(count) => count.get(),
        Err(_) => 1,
    };

    if seconds > 0 {
        let cpu_milliseconds = after.cpu_milliseconds - before.cpu_milliseconds;
        let one_core_percent = cpu_milliseconds as f64 / (seconds as f64 * 1_000.0) * 100.0;
        println!(
            "CPU: {one_core_percent:.1}% of one core on average, with {cores} cores available"
        );
    }
}
