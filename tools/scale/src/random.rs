//! Random enough for fake ships. The same seed gives the same numbers, so runs can be compared.

pub struct Random {
    state: u64,
}

impl Random {
    pub fn new(seed: u64) -> Random {
        Random { state: seed }
    }

    /// A number from 0 up to, but not including, 1.
    pub fn next(&mut self) -> f64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);

        // The top 53 bits, because that's how many an f64 can hold exactly
        (self.state >> 11) as f64 / (1_u64 << 53) as f64
    }

    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }

    /// A whole number from 0 up to, but not including, `count`.
    pub fn below(&mut self, count: usize) -> usize {
        (self.next() * count as f64) as usize
    }

    /// A point inside a cube that is `size` wide.
    pub fn point(&mut self, size: f64) -> [f64; 3] {
        [
            self.between(0.0, size),
            self.between(0.0, size),
            self.between(0.0, size),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_range() {
        let mut random = Random::new(7);

        for _ in 0..10_000 {
            let number = random.between(5.0, 10.0);
            assert!((5.0..10.0).contains(&number));
            assert!(random.below(3) < 3);
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        let mut first = Random::new(42);
        let mut second = Random::new(42);

        for _ in 0..100 {
            assert_eq!(first.next(), second.next());
        }
    }
}
