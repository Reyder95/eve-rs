//! Who is docked in each station. Everyone there is told when someone arrives or leaves.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// The guests of each station, by station ID and then character ID.
#[derive(Default)]
pub struct Guests(Mutex<HashMap<i64, BTreeMap<i64, Docked>>>);

#[derive(Debug, Clone, PartialEq)]
pub struct Guest {
    pub character_id: i64,
    pub corporation_id: i64,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Arrived(Guest),
    Left(Guest),
}

struct Docked {
    guest: Guest,
    connection: usize,
    events: UnboundedSender<Event>,
}

impl Guests {
    /// Adds the character, and gives what happens in the station from now on.
    pub fn enter(
        &self,
        station_id: i64,
        guest: Guest,
        connection: usize,
    ) -> UnboundedReceiver<Event> {
        let (sender, receiver) = mpsc::unbounded_channel();

        let docked = Docked {
            guest: guest.clone(),
            connection,
            events: sender,
        };

        let mut stations = self.lock();
        let station = stations.entry(station_id).or_default();

        // An account that logs in again can arrive before its old connection has left. The others
        // already see that character, and the client would list it twice
        if station.insert(guest.character_id, docked).is_some() {
            return receiver;
        }

        for other in station.values() {
            if other.guest != guest {
                // Fails when the other one is disconnecting
                let _ = other.events.send(Event::Arrived(guest.clone()));
            }
        }

        receiver
    }

    /// Does nothing if a newer connection is playing the character.
    pub fn leave(&self, station_id: i64, character_id: i64, connection: usize) {
        let mut stations = self.lock();

        let station = match stations.get_mut(&station_id) {
            Some(station) => station,
            None => return,
        };

        let newest = match station.get(&character_id) {
            Some(docked) => docked.connection,
            None => return,
        };

        if newest != connection {
            return;
        }

        if let Some(left) = station.remove(&character_id) {
            for other in station.values() {
                let _ = other.events.send(Event::Left(left.guest.clone()));
            }
        }

        if station.is_empty() {
            stations.remove(&station_id);
        }
    }

    pub fn list(&self, station_id: i64) -> Vec<Guest> {
        match self.lock().get(&station_id) {
            Some(station) => station
                .values()
                .map(|docked| docked.guest.clone())
                .collect(),
            None => Vec::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i64, BTreeMap<i64, Docked>>> {
        match self.0.lock() {
            Ok(stations) => stations,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest(character_id: i64) -> Guest {
        Guest {
            character_id,
            corporation_id: 5,
        }
    }

    #[test]
    fn guests_are_told_who_arrives_and_leaves() {
        let guests = Guests::default();
        let mut bob = guests.enter(2000, guest(1), 10);
        let mut ann = guests.enter(2000, guest(2), 11);
        let mut elsewhere = guests.enter(2001, guest(3), 12);

        assert_eq!(guests.list(2000), vec![guest(1), guest(2)]);
        assert_eq!(bob.try_recv(), Ok(Event::Arrived(guest(2))));

        guests.leave(2000, 1, 10);

        assert_eq!(guests.list(2000), vec![guest(2)]);
        assert_eq!(ann.try_recv(), Ok(Event::Left(guest(1))));

        // Nobody hears about themselves or other stations
        assert!(bob.try_recv().is_err());
        assert!(ann.try_recv().is_err());
        assert!(elsewhere.try_recv().is_err());

        guests.leave(2000, 2, 11);
        assert_eq!(guests.list(2000), vec![]);
    }

    #[test]
    fn logging_in_again_keeps_the_guest() {
        let guests = Guests::default();
        let mut ann = guests.enter(2000, guest(2), 10);

        guests.enter(2000, guest(1), 11);
        assert_eq!(ann.try_recv(), Ok(Event::Arrived(guest(1))));

        guests.enter(2000, guest(1), 12);
        guests.leave(2000, 1, 11);

        assert_eq!(guests.list(2000), vec![guest(1), guest(2)]);
        assert!(ann.try_recv().is_err());
    }
}
