//! A solar system actor. It owns every ship in its space, ticks once a second, and hears from
//! the rest of the server only through its mailbox.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time;

use crate::movement::{self, AU};
use crate::random::Random;
use crate::ship::Ship;

const TICK: Duration = Duration::from_secs(1);

/// Spots that aren't gates: the sun, planets, stations and belts. Gates come after these.
const PLAIN_SPOTS: usize = 9;
const SYSTEM_SIZE: f64 = 40.0 * AU;

/// Ships at a spot move about within this distance of it.
const GRID_SIZE: f64 = 100_000.0;

/// How long a ship stays at a spot before warping off, in seconds.
const SHORTEST_STAY: f64 = 30.0;
const LONGEST_STAY: f64 = 300.0;

/// About how many ships are in warp once things settle: an average stay of 165 seconds,
/// against warps of about 30.
const WARPING_AT_START: f64 = 0.15;

/// How often a ship that lands on a gate jumps through it, rather than just passing by.
const JUMP_CHANCE: f64 = 0.5;

pub enum Message {
    /// A ship placed at the start of the run, part way through whatever it was doing.
    Spawn(Ship),
    /// A ship coming through a gate from another system.
    Jump { ship: Ship, from_system: usize },
}

/// A gate, and the mailbox of the system on the other side.
///
/// The mailboxes are unbounded so a tick never waits on another system. With a size limit,
/// two systems could each wait for room in the other's full mailbox, and both would stall.
pub struct Gate {
    pub to_system: usize,
    pub mailbox: UnboundedSender<Message>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Activity {
    /// At a spot, where it sees every other ship there, like EVE's bubbles.
    /// It warps off once `ticks_left` runs out.
    AtSpot { spot: usize, ticks_left: u32 },
    /// In warp. Nobody can see a ship in warp, and it sees nobody.
    Warping { to_spot: usize, seconds_left: f64 },
    /// Going through a gate. It's sent on at the end of the tick.
    Jumping { gate: usize },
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
    pub jumps: usize,
}

pub struct SolarSystem {
    id: usize,
    spots: Vec<[f64; 3]>,
    ships_at_spot: Vec<usize>,
    gates: Vec<Gate>,
    ships: Vec<ShipInSpace>,
    view_changes: usize,    // Since the last tick
    jumps_this_tick: usize, // Ships waiting to be sent through a gate
    jumps_in: usize,
    random: Random,
}

impl SolarSystem {
    pub fn new(id: usize, gates: Vec<Gate>) -> SolarSystem {
        let mut random = Random::new(id as u64);
        let mut spots = Vec::new();

        for _ in 0..PLAIN_SPOTS + gates.len() {
            spots.push(random.point(SYSTEM_SIZE));
        }

        SolarSystem {
            id,
            ships_at_spot: vec![0; spots.len()],
            spots,
            gates,
            ships: Vec::new(),
            view_changes: 0,
            jumps_this_tick: 0,
            jumps_in: 0,
            random,
        }
    }

    pub fn handle(&mut self, message: Message) {
        match message {
            Message::Spawn(ship) => self.spawn(ship),
            Message::Jump { ship, from_system } => {
                self.jumps_in += 1;
                let spot = self.gate_back_to(from_system);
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
                    if seconds_left > 1.0 {
                        self.ships[index].activity = Activity::Warping {
                            to_spot,
                            seconds_left: seconds_left - 1.0,
                        };
                    } else {
                        self.land(index, to_spot);

                        if self.is_gate(to_spot) && self.random.next() < JUMP_CHANCE {
                            self.start_jump(index, to_spot);
                        }
                    }
                }
                Activity::Jumping { .. } => {}
            }
        }

        self.send_jumpers();
        self.count()
    }

    /// Placed as if the run had been going for hours, so the first ticks look like any other.
    /// Nobody sees it arrive, because it didn't.
    fn spawn(&mut self, ship: Ship) {
        let spot = self.random.below(self.spots.len());
        let position = self.near(spot);
        let destination = self.near(spot);

        let activity = if self.random.next() < WARPING_AT_START {
            Activity::Warping {
                to_spot: spot,
                seconds_left: self.random.between(0.0, 30.0),
            }
        } else {
            self.ships_at_spot[spot] += 1;

            Activity::AtSpot {
                spot,
                ticks_left: self.random.between(0.0, LONGEST_STAY) as u32,
            }
        };

        self.ships.push(ShipInSpace {
            ship,
            position,
            destination,
            activity,
        });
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

    fn leave_spot(&mut self, spot: usize) {
        // It stops seeing everyone still at the spot, and they stop seeing it
        self.ships_at_spot[spot] -= 1;
        self.view_changes += 2 * self.ships_at_spot[spot];
    }

    fn warp_off(&mut self, index: usize, spot: usize) {
        self.leave_spot(spot);

        let to_spot = self.other_spot(spot);
        let distance = movement::distance(self.ships[index].position, self.spots[to_spot]);
        let seconds = movement::warp_seconds(distance, self.ships[index].ship.warp_speed);

        self.ships[index].activity = Activity::Warping {
            to_spot,
            seconds_left: seconds,
        };
    }

    fn start_jump(&mut self, index: usize, spot: usize) {
        self.leave_spot(spot);
        self.ships[index].activity = Activity::Jumping {
            gate: spot - PLAIN_SPOTS,
        };
        self.jumps_this_tick += 1;
    }

    /// Sends every jumping ship to the system on the other side of its gate.
    fn send_jumpers(&mut self) {
        if self.jumps_this_tick == 0 {
            return;
        }

        let mut staying = Vec::new();

        for in_space in self.ships.drain(..) {
            match in_space.activity {
                Activity::Jumping { gate } => {
                    let message = Message::Jump {
                        ship: in_space.ship,
                        from_system: self.id,
                    };

                    // Fails only if the other system has already finished its run
                    let _ = self.gates[gate].mailbox.send(message);
                }
                _ => staying.push(in_space),
            }
        }

        self.ships = staying;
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

    fn is_gate(&self, spot: usize) -> bool {
        spot >= PLAIN_SPOTS
    }

    /// The spot of the gate that leads to `system`. A ship that jumps in lands there.
    fn gate_back_to(&mut self, system: usize) -> usize {
        for (index, gate) in self.gates.iter().enumerate() {
            if gate.to_system == system {
                return PLAIN_SPOTS + index;
            }
        }

        self.random.below(self.spots.len())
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
                Activity::Jumping { .. } => {}
            }
        }

        for ships_here in &self.ships_at_spot {
            if *ships_here > 1 {
                counts.visible_pairs += ships_here * (ships_here - 1) / 2;
            }
        }

        counts.view_changes = self.view_changes;
        counts.jumps = self.jumps_this_tick;
        self.view_changes = 0;
        self.jumps_this_tick = 0;

        counts
    }
}

/// What a system measured about itself, one entry per tick.
pub struct Report {
    pub tick_times: Vec<Duration>,
    /// How long after its scheduled moment each tick started. If the threads can't keep up
    /// with every system, ticks start late even when each one is quick.
    pub lateness: Vec<Duration>,
    pub view_changes: Vec<usize>,
    pub jumps_out: usize,
    pub jumps_in: usize,
    pub ships: usize, // At the end of the run
}

/// Runs the system for `ticks` ticks, handling its mail in between.
pub async fn run(
    mut system: SolarSystem,
    mut mailbox: UnboundedReceiver<Message>,
    ticks: usize,
) -> Report {
    // The first tick is a full second away, which gives the ships time to arrive
    let mut timer = time::interval_at(time::Instant::now() + TICK, TICK);

    let mut report = Report {
        tick_times: Vec::new(),
        lateness: Vec::new(),
        view_changes: Vec::new(),
        jumps_out: 0,
        jumps_in: 0,
        ships: 0,
    };

    while report.tick_times.len() < ticks {
        // Waits for whichever comes first: the next tick, or a message
        tokio::select! {
            scheduled = timer.tick() => {
                report.lateness.push(scheduled.elapsed());

                let started = Instant::now();
                let counts = system.tick();
                report.tick_times.push(started.elapsed());

                report.view_changes.push(counts.view_changes);
                report.jumps_out += counts.jumps;
            }
            Some(message) = mailbox.recv() => system.handle(message),
        }
    }

    report.jumps_in = system.jumps_in;
    report.ships = system.ships.len();
    report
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
        let mut system = SolarSystem::new(1, Vec::new());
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
            jumps: 0,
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

    #[test]
    fn ships_landing_on_a_gate_can_jump_through_it() {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let gate = Gate {
            to_system: 7,
            mailbox: sender,
        };
        let mut system = SolarSystem::new(3, vec![gate]);

        // 100 ships about to drop out of warp on the gate
        for _ in 0..100 {
            system.ships.push(ShipInSpace {
                ship: ship(),
                position: [0.0, 0.0, 0.0],
                destination: [0.0, 0.0, 0.0],
                activity: Activity::Warping {
                    to_spot: PLAIN_SPOTS,
                    seconds_left: 0.5,
                },
            });
        }

        let counts = system.tick();
        assert!(counts.jumps > 0);
        assert_eq!(counts.at_spots + counts.jumps, 100);
        assert_eq!(system.ships.len(), counts.at_spots);

        let mut received = 0;

        while let Ok(message) = receiver.try_recv() {
            match message {
                Message::Jump { from_system, .. } => assert_eq!(from_system, 3),
                Message::Spawn(_) => panic!("expected a jump"),
            }

            received += 1;
        }

        assert_eq!(received, counts.jumps);
    }

    #[test]
    fn a_ship_that_jumps_in_lands_on_the_gate_back() {
        let (sender, _receiver) = mpsc::unbounded_channel();
        let gates = vec![
            Gate {
                to_system: 1,
                mailbox: sender.clone(),
            },
            Gate {
                to_system: 3,
                mailbox: sender,
            },
        ];
        let mut system = SolarSystem::new(7, gates);

        system.handle(Message::Jump {
            ship: ship(),
            from_system: 3,
        });

        assert_eq!(system.ships_at_spot[PLAIN_SPOTS + 1], 1);
        assert_eq!(system.jumps_in, 1);
    }

    #[test]
    fn spawned_ships_start_part_way_through() {
        let mut system = SolarSystem::new(1, Vec::new());

        for _ in 0..1_000 {
            system.handle(Message::Spawn(ship()));
        }

        let mut warping = 0;

        for in_space in &system.ships {
            if let Activity::Warping { .. } = in_space.activity {
                warping += 1;
            }
        }

        assert_eq!(system.view_changes, 0);
        assert!((100..200).contains(&warping), "{warping} warping");
    }

    #[tokio::test(start_paused = true)]
    async fn the_actor_ticks_once_a_second() {
        let started = time::Instant::now();
        let (sender, mailbox) = mpsc::unbounded_channel();
        let actor = tokio::spawn(run(SolarSystem::new(1, Vec::new()), mailbox, 3));

        sender.send(Message::Spawn(ship())).unwrap();
        sender.send(Message::Spawn(ship())).unwrap();

        let report = actor.await.unwrap();

        assert_eq!(report.ships, 2);
        assert_eq!(report.tick_times.len(), 3);
        assert_eq!(started.elapsed(), Duration::from_secs(3));
    }
}
