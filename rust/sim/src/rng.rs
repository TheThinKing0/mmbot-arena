//! Deterministic random numbers (`xoshiro256**` seeded by `SplitMix64`).

#[derive(Clone, Copy, Debug)]
pub struct Rng {
    s: [u64; 4],
    /// Every die shows the opposite face (`keyed_dice`).
    mirror: bool,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut z = seed;
        let mut next_sm = || {
            z = z.wrapping_add(0x9e3779b97f4a7c15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
            x ^ (x >> 31)
        };
        let s = [next_sm(), next_sm(), next_sm(), next_sm()];
        Self { s, mirror: false }
    }

    pub fn mirrored(self, mirror: bool) -> Self {
        Self { mirror, ..self }
    }

    #[inline(always)]
    pub fn next_u64(&mut self) -> u64 {
        let result = (self.s[1].wrapping_mul(5)).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    #[inline(always)]
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    #[inline(always)]
    pub fn gen_range(&mut self, upper: usize) -> usize {
        debug_assert!(upper > 0);
        // Lemire's multiplication reduction for small ranges
        (((self.next_u32() as u64) * (upper as u64)) >> 32) as usize
    }

    #[inline(always)]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / (1u64 << 24) as f32)
    }

    #[inline(always)]
    pub fn d6(&mut self) -> u8 {
        let face = (self.gen_range(6) + 1) as u8;
        if self.mirror { 7 - face } else { face }
    }

    #[inline(always)]
    pub fn roll_2d6(&mut self) -> u8 {
        self.d6() + self.d6()
    }
}
