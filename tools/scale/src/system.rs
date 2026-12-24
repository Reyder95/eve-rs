//! A solar system actor. It owns every ship in its space, ticks once a second, and hears from
//! the rest of the server only through its mailbox.

use std::time::{Duration, Instant};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time;
use wire::PyValue;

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

/// The chance each second that a pilot on grid gives a new order. About every 10 seconds,
/// which is someone flying actively.
const ORDER_CHANCE: f64 = 0.1;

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
    /// Set during a tick, so the update at the end of it knows what to tell everyone.
    new_order: bool,
    just_landed: bool,
    /// Bytes waiting to go to this pilot's client. The network side would take them.
    outbox: Vec<u8>,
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
    /// Added up across every pilot's outbox.
    pub bytes_sent: usize,
}

pub struct SolarSystem {
    id: usize,
    spots: Vec<[f64; 3]>,
    ships_at_spot: Vec<usize>,
    gates: Vec<Gate>,
    ships: Vec<ShipInSpace>,
    /// When set, every ship starts here and comes back here after warping off.
    crowd_spot: Option<usize>,
    stamp: i64,             // Counts ticks, and goes on each update like EVE's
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
            crowd_spot: None,
            stamp: 0,
            view_changes: 0,
            jumps_this_tick: 0,
            jumps_in: 0,
            random,
        }
    }

    /// A system where everyone is at one spot, like Jita's undock or a big fight. Ships that
    /// leave come back about 30 seconds later, like docking and undocking.
    pub fn crowded() -> SolarSystem {
        let mut system = SolarSystem::new(0, Vec::new());
        system.crowd_spot = Some(0);
        system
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
        self.stamp += 1;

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
        let bytes_sent = self.send_updates();

        let mut counts = self.count();
        counts.bytes_sent = bytes_sent;
        counts
    }

    /// Placed as if the run had been going for hours, so the first ticks look like any other.
    /// Nobody sees it arrive, because it didn't.
    fn spawn(&mut self, ship: Ship) {
        let spot = match self.crowd_spot {
            Some(spot) => spot,
            None => self.random.below(self.spots.len()),
        };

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
            new_order: false,
            just_landed: false,
            outbox: Vec::new(),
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
            new_order: false,
            just_landed: false,
            outbox: Vec::new(),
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
        ship.just_landed = true;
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

        let to_spot = self.next_spot(spot);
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

    /// Tells every client what changed at its spot this tick. As in EVE, everyone at a spot
    /// gets the same update, so it's encoded once and copied to each of them. A ship that just
    /// landed also needs everyone already there, so its client can show them.
    ///
    /// Returns how many bytes were queued, across every outbox.
    fn send_updates(&mut self) -> usize {
        // Last tick's bytes have gone out, so every queue starts empty
        for in_space in &mut self.ships {
            in_space.outbox = Vec::new();
        }

        let mut ships_at = vec![Vec::new(); self.spots.len()];

        for (index, in_space) in self.ships.iter().enumerate() {
            if let Activity::AtSpot { spot, .. } = in_space.activity {
                ships_at[spot].push(index);
            }
        }

        let mut bytes_sent = 0;

        for here in &ships_at {
            let mut events = Vec::new();
            let mut landed = Vec::new();

            for index in here {
                let in_space = &self.ships[*index];

                if in_space.just_landed {
                    events.push(full_state(in_space));
                    landed.push(*index);
                } else if in_space.new_order {
                    events.push(order(in_space, self.stamp));
                }
            }

            if !events.is_empty() {
                let update = wire::encode(&PyValue::PyList(events));

                for index in here {
                    self.ships[*index].outbox.extend_from_slice(&update);
                    bytes_sent += update.len();
                }
            }

            if !landed.is_empty() {
                let mut everyone = Vec::new();

                for index in here {
                    everyone.push(full_state(&self.ships[*index]));
                }

                let everyone = wire::encode(&PyValue::PyList(everyone));

                for index in &landed {
                    self.ships[*index].outbox.extend_from_slice(&everyone);
                    bytes_sent += everyone.len();
                }
            }
        }

        for in_space in &mut self.ships {
            in_space.new_order = false;
            in_space.just_landed = false;
        }

        bytes_sent
    }

    fn move_on_grid(&mut self, index: usize, spot: usize) {
        let position = self.ships[index].position;
        let destination = self.ships[index].destination;
        let speed = self.ships[index].ship.speed;

        let moved = movement::step_towards(position, destination, speed);
        self.ships[index].position = moved;

        if moved == destination || self.random.next() < ORDER_CHANCE {
            self.ships[index].destination = self.near(spot);
            self.ships[index].new_order = true;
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

    /// Where a ship leaving `current` warps to.
    fn next_spot(&mut self, current: usize) -> usize {
        if let Some(spot) = self.crowd_spot {
            return spot;
        }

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

/// A stand-in for everything a client needs when a ship comes into view, about the size of
/// the real thing. The real format comes in Phase 3.
fn full_state(in_space: &ShipInSpace) -> PyValue {
    let id = i64::from(in_space.ship.id);

    PyValue::PyTuple(vec![
        PyValue::PyInteger(id),
        PyValue::PyInteger(587),             // Type
        PyValue::PyInteger(90_000_000 + id), // Owner
        PyValue::PyInteger(98_000_000 + id), // Corporation
        PyValue::PyFloat(in_space.position[0]),
        PyValue::PyFloat(in_space.position[1]),
        PyValue::PyFloat(in_space.position[2]),
        PyValue::PyFloat(in_space.destination[0]),
        PyValue::PyFloat(in_space.destination[1]),
        PyValue::PyFloat(in_space.destination[2]),
        PyValue::PyFloat(in_space.ship.speed),
        PyValue::PyFloat(1_000_000.0), // Mass
        PyValue::PyFloat(50.0),        // Radius
        PyValue::PyString(b"Fake Pilot".to_vec()),
    ])
}

/// A new order, shaped like EVE's: (stamp, ("GotoPoint", (ship, x, y, z))).
fn order(in_space: &ShipInSpace, stamp: i64) -> PyValue {
    let arguments = PyValue::PyTuple(vec![
        PyValue::PyInteger(i64::from(in_space.ship.id)),
        PyValue::PyFloat(in_space.destination[0]),
        PyValue::PyFloat(in_space.destination[1]),
        PyValue::PyFloat(in_space.destination[2]),
    ]);

    let command = PyValue::PyTuple(vec![PyValue::PyString(b"GotoPoint".to_vec()), arguments]);

    PyValue::PyTuple(vec![PyValue::PyInteger(stamp), command])
}

/// What a system measured about itself, one entry per tick.
pub struct Report {
    pub tick_times: Vec<Duration>,
    /// How long after its scheduled moment each tick started. If the threads can't keep up
    /// with every system, ticks start late even when each one is quick.
    pub lateness: Vec<Duration>,
    pub view_changes: Vec<usize>,
    pub bytes_sent: Vec<usize>,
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
        bytes_sent: Vec::new(),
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
                report.bytes_sent.push(counts.bytes_sent);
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
            id: 1,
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

        let counts = system.tick();

        // The second ship to land sees the first (2 changes), the third sees both (4 changes)
        assert_eq!(counts.at_spots, 3);
        assert_eq!(counts.visible_pairs, 3);
        assert_eq!(counts.view_changes, 6);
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
                new_order: false,
                just_landed: false,
                outbox: Vec::new(),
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

    #[test]
    fn everyone_at_a_spot_gets_the_update() {
        let mut system = system_with_two_spots();

        for _ in 0..3 {
            system.add_at(ship(), 0);
        }

        let counts = system.tick();
        let mut queued = 0;

        for in_space in &system.ships {
            assert!(!in_space.outbox.is_empty());
            queued += in_space.outbox.len();
        }

        assert_eq!(counts.bytes_sent, queued);
    }

    #[test]
    fn a_ship_that_lands_is_told_about_everyone_there() {
        let mut system = system_with_two_spots();
        system.add_at(ship(), 0);
        system.add_at(ship(), 0);
        system.tick();

        system.add_at(ship(), 0);
        system.tick();

        // All three get the same update, and the new one also gets everyone already there
        let first = system.ships[0].outbox.len();
        let second = system.ships[1].outbox.len();
        let newest = system.ships[2].outbox.len();

        assert_eq!(first, second);
        assert!(newest > first);
    }

    #[test]
    fn a_crowded_system_keeps_everyone_at_one_spot() {
        let mut system = SolarSystem::crowded();

        for _ in 0..100 {
            system.handle(Message::Spawn(ship()));
        }

        // Long enough for every ship to leave and come back at least once
        for _ in 0..400 {
            system.tick();
        }

        for (spot, ships_here) in system.ships_at_spot.iter().enumerate() {
            if spot != 0 {
                assert_eq!(*ships_here, 0);
            }
        }

        assert_eq!(system.ships.len(), 100);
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
