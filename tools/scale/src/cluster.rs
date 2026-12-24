//! Builds the systems and the gates between them, like a small New Eden.

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::random::Random;
use crate::system::{Gate, Message, SolarSystem};

/// Every system gets gates to its two neighbours round a ring, and about half of them get one
/// more to somewhere random, so most have 2 or 3 gates, like a lot of EVE.
const EXTRA_GATE_CHANCE: f64 = 0.5;

pub struct Cluster {
    pub systems: Vec<(SolarSystem, UnboundedReceiver<Message>)>,
    pub mailboxes: Vec<UnboundedSender<Message>>,
}

pub fn build(count: usize, random: &mut Random) -> Cluster {
    // Every mailbox has to exist before a system can be given its neighbours' mailboxes
    let mut mailboxes = Vec::new();
    let mut receivers = Vec::new();

    for _ in 0..count {
        let (sender, receiver) = mpsc::unbounded_channel();
        mailboxes.push(sender);
        receivers.push(receiver);
    }

    let links = gate_links(count, random);
    let mut systems = Vec::new();

    for (id, receiver) in receivers.into_iter().enumerate() {
        let mut gates = Vec::new();

        for to_system in &links[id] {
            gates.push(Gate {
                to_system: *to_system,
                mailbox: mailboxes[*to_system].clone(),
            });
        }

        systems.push((SolarSystem::new(id, gates), receiver));
    }

    Cluster { systems, mailboxes }
}

/// Which systems each system has gates to. Linking each system to the next one round a ring
/// means every system can be reached.
fn gate_links(count: usize, random: &mut Random) -> Vec<Vec<usize>> {
    let mut links = vec![Vec::new(); count];

    for system in 0..count {
        connect(&mut links, system, (system + 1) % count);

        if random.next() < EXTRA_GATE_CHANCE {
            let other = random.below(count);
            connect(&mut links, system, other);
        }
    }

    links
}

/// Gates go both ways. A gate to itself, or one that's already there, is skipped.
fn connect(links: &mut [Vec<usize>], a: usize, b: usize) {
    if a == b || links[a].contains(&b) {
        return;
    }

    links[a].push(b);
    links[b].push(a);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_has_gates_that_go_both_ways() {
        let mut random = Random::new(1);
        let links = gate_links(500, &mut random);

        for (system, gates) in links.iter().enumerate() {
            assert!(
                gates.len() >= 2,
                "system {system} has {} gates",
                gates.len()
            );

            for other in gates {
                assert!(links[*other].contains(&system));
            }
        }
    }

    #[test]
    fn a_lone_system_has_no_gates() {
        let mut random = Random::new(1);
        assert_eq!(gate_links(1, &mut random), [Vec::<usize>::new()]);
    }
}
