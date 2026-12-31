//! The stacking penalty: the strongest module that changes an attribute counts in full, and each
//! one after it counts for less.

/// How many modules count at all, for bonuses and for drawbacks.
const MOST: usize = 8;

const SPREAD: f64 = 2.67;

/// What the factors come to together. Bonuses and drawbacks don't count against each other.
pub fn total(factors: Vec<f64>) -> f64 {
    let mut lower = Vec::new();
    let mut higher = Vec::new();

    for factor in factors {
        if factor < 1.0 {
            lower.push(factor);
        } else {
            higher.push(factor);
        }
    }

    // The strongest first
    lower.sort_by(f64::total_cmp);
    higher.sort_by(|a, b| b.total_cmp(a));

    penalized(&lower) * penalized(&higher)
}

fn penalized(factors: &[f64]) -> f64 {
    let mut total = 1.0;

    for (index, factor) in factors.iter().take(MOST).enumerate() {
        let steps = index as f64 / SPREAD;
        let share = (-steps * steps).exp();

        total *= 1.0 + (factor - 1.0) * share;
    }

    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(value: f64, expected: f64) {
        assert!((value - expected).abs() < 0.0001, "{value}, not {expected}");
    }

    #[test]
    fn the_strongest_counts_in_full() {
        assert_close(total(vec![]), 1.0);
        assert_close(total(vec![1.2]), 1.2);

        // The second one counts for 86.9%, and the third for 57.1%
        assert_close(total(vec![1.1, 1.2]), 1.2 * 1.08691);
        assert_close(total(vec![1.2, 1.2, 1.2]), 1.2 * 1.17382 * 1.11412);
    }

    #[test]
    fn bonuses_and_drawbacks_are_separate() {
        assert_close(total(vec![1.2, 0.5]), 0.6);
        assert_close(total(vec![0.9, 0.5, 1.2]), 0.5 * 0.91309 * 1.2);
    }

    #[test]
    fn the_ninth_does_nothing() {
        assert_eq!(total(vec![1.5; 9]), total(vec![1.5; 8]));
    }
}
