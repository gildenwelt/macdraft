//! The subtractive random number generator that the distortion table is filled with (DEC-008).

const RANGE: i32 = i32::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Random {
    state: [i32; 56],
    next: usize,
}

impl Random {
    pub fn new(seed: i32) -> Self {
        let mut state = [0; 56];
        let mut last = 161_803_398 - seed.checked_abs().unwrap_or(i32::MAX);
        let mut value = 1;
        state[55] = last;
        for i in 1..55 {
            let at = 21 * i % 55;
            state[at] = value;
            value = last.wrapping_sub(value);
            if value < 0 {
                value += RANGE;
            }
            last = state[at];
        }
        for _ in 0..4 {
            for i in 1..56 {
                let other = state[1 + (i + 30) % 55];
                state[i] = i32::wrapping_sub(state[i], other);
                if state[i] < 0 {
                    state[i] = state[i].wrapping_add(RANGE);
                }
            }
        }
        Self { state, next: 0 }
    }

    /// The next number from 0 up to, but not including, the largest whole number.
    pub fn integer(&mut self) -> i32 {
        self.next = self.next % 55 + 1;
        let other = (self.next + 20) % 55 + 1;
        let mut value = self.state[self.next].wrapping_sub(self.state[other]);
        if value == RANGE {
            value -= 1;
        }
        if value < 0 {
            value = value.wrapping_add(RANGE);
        }
        self.state[self.next] = value;
        value
    }

    /// From 0 up to, but not including, 1.
    pub fn share(&mut self) -> f64 {
        f64::from(self.integer()) / f64::from(RANGE)
    }

    /// From `low` to `high`; `low` if they are not finite.
    pub fn float(&mut self, low: f64, high: f64) -> f64 {
        let value = low + self.share() * (high - low);
        if value.is_finite() {
            value
        } else {
            low
        }
    }

    /// One of `0..count`; 0 for no count.
    pub fn index(&mut self, count: usize) -> usize {
        ((self.share() * count as f64) as usize).min(count.saturating_sub(1))
    }

    /// From `-limit` to `limit`, in single precision like the original.
    pub fn within(&mut self, limit: f32) -> f32 {
        let share = (f64::from(self.integer()) * (1.0 / f64::from(RANGE))) as f32;
        share * (limit - -limit) + -limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_sequences_are_reproduced() {
        let first = |seed| {
            let mut random = Random::new(seed);
            [random.integer(), random.integer(), random.integer()]
        };
        assert_eq!(first(0), [1_559_595_546, 1_755_192_844, 1_649_316_166]);
        assert_eq!(first(42), [1_434_747_710, 302_596_119, 269_548_474]);
        assert_eq!(first(1)[0], 534_011_718);
        assert_eq!(first(-42), first(42));
    }

    #[test]
    fn every_seed_stays_in_range() {
        for seed in [i32::MIN, i32::MAX, -1, 161_803_398, 161_803_399] {
            let mut random = Random::new(seed);
            for _ in 0..1000 {
                assert!((0..i32::MAX).contains(&random.integer()));
                assert!(random.within(0.2).abs() <= 0.2);
            }
        }
    }
}
