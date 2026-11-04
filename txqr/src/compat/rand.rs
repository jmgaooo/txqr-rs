//! PRNGs whose exact value stream decides block composition.
//!
//! [`Mt19937`] is byte-for-byte gofountain's MersenneTwister; [`GoRand`] is the subset of
//! Go's `math/rand` it is wrapped in. The sender and receiver only agree because both
//! consume the same number of draws in the same order, so do not "fix" the sampling.

const N: usize = 624;
const M: usize = 397;

pub(crate) struct Mt19937 {
    state: [u32; N],
    index: usize,
}

impl Mt19937 {
    pub(crate) fn new() -> Self {
        Self {
            state: [0; N],
            index: 0,
        }
    }

    pub(crate) fn seed(&mut self, seed: i64) {
        self.index = 0;
        self.state[0] = ((seed >> 32) ^ seed) as u32;
        for i in 1..N {
            let previous = self.state[i - 1];
            self.state[i] = 1_812_433_253u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(i as u32);
        }
    }

    /// One tempered draw, standard MT19937 output.
    pub(crate) fn next_u32(&mut self) -> u32 {
        if self.index == 0 {
            self.twist();
        }

        let mut y = self.state[self.index];
        self.index = if self.index + 1 >= N {
            0
        } else {
            self.index + 1
        };

        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^ (y >> 18)
    }

    /// gofountain combines two 32-bit draws as `(a << 31) ^ b` — note the 31-bit shift,
    /// not 32. Reproduced as-is: the block composition depends on it.
    pub(crate) fn next_int63(&mut self) -> i64 {
        let a = self.next_u32();
        let b = self.next_u32();
        ((a as i64) << 31) ^ (b as i64)
    }

    fn twist(&mut self) {
        for i in 0..N {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % N] & 0x7FFF_FFFF);
            self.state[i] =
                self.state[(i + M) % N] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_B0DF } else { 0 };
        }
    }
}

pub(crate) struct GoRand {
    source: Mt19937,
}

impl GoRand {
    pub(crate) fn new() -> Self {
        Self {
            source: Mt19937::new(),
        }
    }

    pub(crate) fn seed(&mut self, seed: i64) {
        self.source.seed(seed);
    }

    pub(crate) fn int63(&mut self) -> i64 {
        self.source.next_int63()
    }

    /// Go: `int32(r.Int63() >> 32)`.
    fn int31(&mut self) -> i32 {
        (self.int63() >> 32) as i32
    }

    /// Go 1.11+: rejection sampling against `2^31-1 - 2^31 % n`.
    pub(crate) fn int31n(&mut self, n: i32) -> i32 {
        if n & (n - 1) == 0 {
            return self.int31() & (n - 1);
        }

        let max = i32::MAX - ((1u64 << 31) % n as u64) as i32;
        let mut v = self.int31();
        while v > max {
            v = self.int31();
        }
        v % n
    }

    /// Go: `float64(Int63()) / (1 << 63)`, resampling on the 1.0 round-up.
    pub(crate) fn float64(&mut self) -> f64 {
        loop {
            let value = self.int63() as f64 / 9_223_372_036_854_775_808.0;
            if value != 1.0 {
                return value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mt19937_matches_the_reference_vector() {
        // Standard MT19937 with init_genrand(5489); these are the published first outputs.
        let mut mt = Mt19937::new();
        mt.seed(5489);
        let expected = [
            3_499_211_612u32,
            581_869_302,
            3_890_346_734,
            3_586_334_585,
            545_404_204,
            4_161_255_391,
            3_922_919_429,
            949_333_985,
            2_715_962_298,
            1_323_567_403,
        ];

        for value in expected {
            assert_eq!(value, mt.next_u32());
        }
    }
}
