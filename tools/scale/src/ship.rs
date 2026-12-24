//! A fake pilot's ship. This is the part that travels between systems. Where it is inside a
//! system belongs to that system.

use crate::random::Random;

#[derive(Debug, Clone)]
pub struct Ship {
    pub speed: f64,      // Metres per second, on grid
    pub warp_speed: f64, // AU per second
}

impl Ship {
    pub fn new(random: &mut Random) -> Ship {
        Ship {
            speed: random.between(100.0, 2_000.0),
            warp_speed: random.between(2.0, 6.0),
        }
    }
}
