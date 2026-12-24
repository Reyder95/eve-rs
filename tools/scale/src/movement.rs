//! Rough EVE movement: flying about on grid, and how long a warp takes.

/// One astronomical unit, in metres.
pub const AU: f64 = 149_597_870_700.0;

/// A ship drops out of warp once it has slowed to this, in metres per second.
const DROP_OUT_SPEED: f64 = 100.0;

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    let z = a[2] - b[2];

    (x * x + y * y + z * z).sqrt()
}

/// Moves `step` metres from `position` towards `destination`, or onto it if it's closer than that.
pub fn step_towards(position: [f64; 3], destination: [f64; 3], step: f64) -> [f64; 3] {
    let distance = distance(position, destination);

    if distance <= step {
        return destination;
    }

    let fraction = step / distance;
    let mut moved = position;

    for axis in 0..3 {
        moved[axis] += (destination[axis] - position[axis]) * fraction;
    }

    moved
}

/// Roughly how many seconds a warp takes. `warp_speed` is in AU per second.
///
/// A warp has three parts. The ship speeds up exponentially and covers about 1 AU doing it.
/// It cruises at full speed. Then it slows down exponentially, at a third of the rate it sped
/// up (but never faster than 2), until it drops out. A warp too short to reach full speed is
/// counted as if it did, which is close enough for a cost test.
pub fn warp_seconds(distance: f64, warp_speed: f64) -> f64 {
    let full_speed = warp_speed * AU;
    let speed_up_rate = warp_speed;
    let slow_down_rate = (warp_speed / 3.0).min(2.0);

    // Speeding up covers e^(rate * t) metres, so reaching 1 AU takes ln(AU) / rate
    let speed_up_time = AU.ln() / speed_up_rate;
    let slow_down_time = (full_speed / DROP_OUT_SPEED).ln() / slow_down_rate;

    let speed_up_distance = AU;
    let slow_down_distance = full_speed / slow_down_rate;
    let cruise_distance = (distance - speed_up_distance - slow_down_distance).max(0.0);

    speed_up_time + cruise_distance / full_speed + slow_down_time
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_towards_the_destination() {
        let moved = step_towards([0.0, 0.0, 0.0], [1_000.0, 0.0, 0.0], 300.0);
        assert_eq!(moved, [300.0, 0.0, 0.0]);
    }

    #[test]
    fn stops_on_the_destination() {
        let moved = step_towards([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], 300.0);
        assert_eq!(moved, [100.0, 0.0, 0.0]);
    }

    #[test]
    fn warps_take_as_long_as_in_eve() {
        // 10 AU at 3 AU/s is a bit over half a minute in game
        let seconds = warp_seconds(10.0 * AU, 3.0);
        assert!((30.0..36.0).contains(&seconds), "took {seconds}");
    }

    #[test]
    fn farther_is_longer_and_faster_is_shorter() {
        assert!(warp_seconds(30.0 * AU, 3.0) > warp_seconds(10.0 * AU, 3.0));
        assert!(warp_seconds(10.0 * AU, 5.0) < warp_seconds(10.0 * AU, 3.0));
    }
}
