//! A solar system actor. It owns every ship in its space, ticks once a second, and hears from
//! the rest of the server only through its mailbox.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::Receiver;
use tokio::time;

use crate::movement::{self, AU};
use crate::random::Random;
use crate::ship::Ship;

const TICK: Duration = Duration::from_secs(1);

/// Spots are the places ships warp between: the sun, planets, gates, stations and belts.
const SPOT_COUNT: usize = 12;
const SYSTEM_SIZE: f64 = 40.0 * AU;

/// Ships at a spot move about within this distance of it.
const GRID_SIZE: f64 = 100_000.0;

/// How long a ship stays at a spot before warping off, in seconds.
const SHORTEST_STAY: f64 = 30.0;
const LONGEST_STAY: f64 = 300.0;

pub enum Message {
    Arrive(Ship),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Activity {
    /// At a spot, where it sees every other ship there, like EVE's bubbles.
    /// It warps off once `ticks_left` runs out.
    AtSpot { spot: usize, ticks_left: u32 },
    /// In warp. Nobody can see a ship in warp, and it sees nobody.
    Warping { to_spot: usize, seconds_left: f64 },
}

struct ShipInSpace {
    ship: Ship,
    position: [f64; 3],
    destination: [f64; 3],
    activity: Activity,
}

/// What a tick found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TickCounts {
    pub at_spots: usize,
    pub warping: usize,
    pub visible_pairs: usize,
    /// Each time a ship comes into or goes out of another's view. In the real server each one
    /// is a message to a client, adding or removing a ship.
    pub view_changes: usize,
}

pub struct SolarSystem {
    spots: Vec<[f64; 3]>,
    ships_at_spot: Vec<usize>,
    ships: Vec<ShipInSpace>,
    view_changes: usize, // Since the last tick
    random: Random,
}

impl SolarSystem {
    pub fn new(seed: u64) -> SolarSystem {
        let mut random = Random::new(seed);
        let mut spots = Vec::new();

        for _ in 0..SPOT_COUNT {
            spots.push(random.point(SYSTEM_SIZE));
        }

        SolarSystem {
            spots,
            ships_at_spot: vec![0; SPOT_COUNT],
            ships: Vec::new(),
            view_changes: 0,
            random,
        }
    }

    pub fn handle(&mut self, message: Message) {
        match message {
            Message::Arrive(ship) => {
                let spot = self.random.below(self.spots.len());
                self.add_at(ship, spot);
            }
        }
    }

    /// One second of game time.
    pub fn tick(&mut self) -> TickCounts {
        for index in 0..self.ships.len() {
            match self.ships[index].activity {
                Activity::AtSpot { spot, ticks_left } => {
                    if ticks_left == 0 {
                        self.warp_off(index, spot);
                    } else {
                        self.ships[index].activity = Activity::AtSpot {
                            spot,
                            ticks_left: ticks_left - 1,
                        };
                        self.move_on_grid(index, spot);
                    }
                }
                Activity::Warping {
                    to_spot,
                    seconds_left,
                } => {
                    if seconds_left <= 1.0 {
                        self.land(index, to_spot);
                    } else {
                        self.ships[index].activity = Activity::Warping {
                            to_spot,
                            seconds_left: seconds_left - 1.0,
                        };
                    }
                }
            }
        }

        self.count()
    }

    /// A ship comes in as if it had just dropped out of warp at the spot.
    fn add_at(&mut self, ship: Ship, spot: usize) {
        self.ships.push(ShipInSpace {
            ship,
            position: self.spots[spot],
            destination: self.spots[spot],
            activity: Activity::Warping {
                to_spot: spot,
                seconds_left: 0.0,
            },
        });

        self.land(self.ships.len() - 1, spot);
    }

    fn land(&mut self, index: usize, spot: usize) {
        // Everyone at the spot sees it arrive, and it sees all of them
        self.view_changes += 2 * self.ships_at_spot[spot];
        self.ships_at_spot[spot] += 1;

        let stay = self.random.between(SHORTEST_STAY, LONGEST_STAY) as u32;
        let position = self.near(spot);
        let destination = self.near(spot);

        let ship = &mut self.ships[index];
        ship.position = position;
        ship.destination = destination;
        ship.activity = Activity::AtSpot {
            spot,
            ticks_left: stay,
        };
    }

    fn warp_off(&mut self, index: usize, spot: usize) {
        // It stops seeing everyone still at the spot, and they stop seeing it
        self.ships_at_spot[spot] -= 1;
        self.view_changes += 2 * self.ships_at_spot[spot];

        let to_spot = self.other_spot(spot);
        let distance = movement::distance(self.ships[index].position, self.spots[to_spot]);
        let seconds = movement::warp_seconds(distance, self.ships[index].ship.warp_speed);

        self.ships[index].activity = Activity::Warping {
            to_spot,
            seconds_left: seconds,
        };
    }

    fn move_on_grid(&mut self, index: usize, spot: usize) {
        let position = self.ships[index].position;
        let destination = self.ships[index].destination;
        let speed = self.ships[index].ship.speed;

        let moved = movement::step_towards(position, destination, speed);
        self.ships[index].position = moved;

        if moved == destination {
            self.ships[index].destination = self.near(spot);
        }
    }

    /// Somewhere on the spot's grid.
    fn near(&mut self, spot: usize) -> [f64; 3] {
        let mut point = self.spots[spot];

        for coordinate in &mut point {
            *coordinate += self.random.between(-GRID_SIZE, GRID_SIZE);
        }

        point
    }

    fn other_spot(&mut self, current: usize) -> usize {
        loop {
            let spot = self.random.below(self.spots.len());

            if spot != current {
                return spot;
            }
        }
    }

    fn count(&mut self) -> TickCounts {
        let mut counts = TickCounts::default();

        for ship in &self.ships {
            match ship.activity {
                Activity::AtSpot { .. } => counts.at_spots += 1,
                Activity::Warping { .. } => counts.warping += 1,
            }
        }

        for ships_here in &self.ships_at_spot {
            if *ships_here > 1 {
                counts.visible_pairs += ships_here * (ships_here - 1) / 2;
            }
        }

        counts.view_changes = self.view_changes;
        self.view_changes = 0;

        counts
    }
}

/// What a system measured about itself.
pub struct Report {
    pub ships: usize,
    pub tick_times: Vec<Duration>,
    pub view_changes: usize,
    pub last_tick: TickCounts,
}

/// Runs the system for `ticks` ticks, handling its mail in between, and reports how long each
/// tick took.
pub async fn run(mut system: SolarSystem, mut mailbox: Receiver<Message>, ticks: usize) -> Report {
    // The first tick is a full second away, which gives the ships time to arrive
    let mut timer = time::interval_at(time::Instant::now() + TICK, TICK);
    let mut tick_times = Vec::new();
    let mut view_changes = 0;
    let mut last_tick = TickCounts::default();

    while tick_times.len() < ticks {
        // Waits for whichever comes first: the next tick, or a message
        tokio::select! {
            _ = timer.tick() => {
                let started = Instant::now();
                last_tick = system.tick();
                tick_times.push(started.elapsed());
                view_changes += last_tick.view_changes;
            }
            Some(message) = mailbox.recv() => system.handle(message),
        }
    }

    Report {
        ships: system.ships.len(),
        tick_times,
        view_changes,
        last_tick,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn ship() -> Ship {
        Ship {
            speed: 500.0,
            warp_speed: 3.0,
        }
    }

    fn system_with_two_spots() -> SolarSystem {
        let mut system = SolarSystem::new(1);
        system.spots = vec![[0.0, 0.0, 0.0], [10.0 * AU, 0.0, 0.0]];
        system.ships_at_spot = vec![0, 0];
        system
    }

    #[test]
    fn ships_at_the_same_spot_see_each_other() {
        let mut system = system_with_two_spots();

        for _ in 0..3 {
            system.add_at(ship(), 0);
        }

        // The second ship to land sees the first (2 changes), the third sees both (4 changes)
        let expected = TickCounts {
            at_spots: 3,
            warping: 0,
            visible_pairs: 3,
            view_changes: 6,
        };

        assert_eq!(system.tick(), expected);
    }

    #[test]
    fn a_ship_warps_off_and_lands_at_another_spot() {
        let mut system = system_with_two_spots();
        system.add_at(ship(), 0);
        system.add_at(ship(), 0);
        system.tick();

        system.ships[0].activity = Activity::AtSpot {
            spot: 0,
            ticks_left: 0,
        };

        let leaving = system.tick();
        assert_eq!(leaving.warping, 1);
        assert_eq!(leaving.visible_pairs, 0);
        assert_eq!(leaving.view_changes, 2);

        let mut seconds_in_warp = 0;
        let mut landing = system.tick();

        while landing.warping == 1 {
            seconds_in_warp += 1;
            landing = system.tick();
        }

        // 10 AU at 3 AU/s, and nobody was waiting at the other spot
        assert!(
            (30..36).contains(&seconds_in_warp),
            "took {seconds_in_warp}"
        );
        assert_eq!(system.ships_at_spot, [1, 1]);
        assert_eq!(landing.view_changes, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn the_actor_ticks_once_a_second() {
        let started = time::Instant::now();
        let (sender, mailbox) = mpsc::channel(16);
        let actor = tokio::spawn(run(SolarSystem::new(1), mailbox, 3));

        sender.send(Message::Arrive(ship())).await.unwrap();
        sender.send(Message::Arrive(ship())).await.unwrap();

        let report = actor.await.unwrap();

        assert_eq!(report.ships, 2);
        assert_eq!(report.tick_times.len(), 3);
        assert_eq!(started.elapsed(), Duration::from_secs(3));
    }
}
