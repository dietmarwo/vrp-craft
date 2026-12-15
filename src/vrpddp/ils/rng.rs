//! PyVRP's Xorshift128 and Fisher–Yates order, from RandomNumberGenerator.

pub(super) struct Rng([u32; 4]);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Preserve the native API's full seed range and PyVRP's u32 stream.
        let seed = seed as u32 ^ (seed >> 32) as u32;
        Self([seed, 123_456_789, 362_436_069, 521_288_629])
    }

    fn next(&mut self) -> u32 {
        let [s, b, c, mut t] = self.0;
        t ^= t << 11;
        t ^= t >> 8;
        let next = t ^ s ^ (s >> 19);
        self.0 = [next, s, b, c];
        next
    }

    pub fn index(&mut self, upper: usize) -> usize {
        self.next() as usize % upper
    }

    pub fn shuffle<T>(&mut self, values: &mut [T]) {
        for index in (1..values.len()).rev() {
            values.swap(index, self.index(index + 1));
        }
    }
}
