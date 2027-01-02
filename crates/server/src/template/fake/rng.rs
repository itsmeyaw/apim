//! The random numbers of Templates: our own `SplitMix64`, so that a seed gives the same values on
//! every platform and in every release.
//!
//! A Mock Server has one seed. Each rendering that needs a random value takes the next generator
//! from it, so requests answered at the same time cannot mix up each other's values.

use std::sync::atomic::{AtomicU64, Ordering};

const GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;

fn mix(state: u64) -> u64 {
    let state = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let state = (state ^ (state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    state ^ (state >> 31)
}

/// Where the generators of one Mock Server come from.
pub(crate) struct Seeds(AtomicU64);

impl Seeds {
    /// Without a seed, one that differs at each start.
    pub(crate) fn new(seed: Option<u64>) -> Self {
        Self(AtomicU64::new(seed.unwrap_or_else(|| fastrand::u64(..))))
    }

    pub(crate) fn next_rng(&self) -> Rng {
        let state = self.0.fetch_add(GAMMA, Ordering::Relaxed);
        let start = mix(state.wrapping_add(GAMMA));
        Rng {
            start,
            state: start,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Rng {
    start: u64,
    state: u64,
}

impl Rng {
    /// As it was before its first value.
    pub(crate) fn restarted(&self) -> Self {
        Self {
            start: self.start,
            state: self.start,
        }
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GAMMA);
        mix(self.state)
    }

    /// From 0 up to, not including, 1.
    pub(crate) fn f64(&mut self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "53 bits fit exactly")]
        let bits = (self.next() >> 11) as f64;
        bits * (1.0 / 9_007_199_254_740_992.0)
    }

    /// An index into `length` items; 0 if there are none.
    pub(crate) fn below(&mut self, length: usize) -> usize {
        let scaled = (u128::from(self.next()) * length as u128) >> 64;
        #[expect(clippy::cast_possible_truncation, reason = "below a `usize`")]
        let index = scaled as usize;
        index
    }

    pub(crate) fn chance(&mut self, probability: f64) -> bool {
        self.f64() < probability
    }

    pub(crate) fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let other = self.below(index + 1);
            items.swap(index, other);
        }
    }
}
