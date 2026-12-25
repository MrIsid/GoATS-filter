//! Minecraft's two random generators and the seed derivations built on them.

pub const MASK48: u64 = (1 << 48) - 1;
const MULT: u64 = 0x5DEECE66D;

/// java.util.Random.
#[derive(Clone, Copy, Debug)]
pub struct JavaRng(u64);

impl JavaRng {
    /// Equivalent of Java's setSeed(seed).
    pub fn new(seed: i64) -> Self {
        JavaRng((seed as u64 ^ MULT) & MASK48)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = self.0.wrapping_mul(MULT).wrapping_add(0xB) & MASK48;
        ((self.0 as i64) >> (48 - bits)) as i32
    }

    pub fn next_int(&mut self, n: i32) -> i32 {
        let m = n - 1;
        if m & n == 0 {
            let x = (n as u64).wrapping_mul(self.next(31) as u64);
            return ((x as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % n;
            if bits.wrapping_sub(val).wrapping_add(m) >= 0 {
                return val;
            }
        }
    }

    pub fn next_long(&mut self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    pub fn skip(&mut self, calls: i32) {
        for _ in 0..calls {
            self.next(31);
        }
    }
}

/// Xoroshiro128++ as seeded by Minecraft 1.18+.
#[derive(Clone, Copy, Debug)]
pub struct Xoroshiro {
    lo: u64,
    hi: u64,
}

impl Xoroshiro {
    pub fn new(seed: i64) -> Self {
        const XL: u64 = 0x9e3779b97f4a7c15;
        const XH: u64 = 0x6a09e667f3bcc909;
        const A: u64 = 0xbf58476d1ce4e5b9;
        const B: u64 = 0x94d049bb133111eb;
        let mut l = seed as u64 ^ XH;
        let mut h = l.wrapping_add(XL);
        l = (l ^ (l >> 30)).wrapping_mul(A);
        h = (h ^ (h >> 30)).wrapping_mul(A);
        l = (l ^ (l >> 27)).wrapping_mul(B);
        h = (h ^ (h >> 27)).wrapping_mul(B);
        Xoroshiro {
            lo: l ^ (l >> 31),
            hi: h ^ (h >> 31),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let l = self.lo;
        let mut h = self.hi;
        let n = l.wrapping_add(h).rotate_left(17).wrapping_add(l);
        h ^= l;
        self.lo = l.rotate_left(49) ^ h ^ (h << 21);
        self.hi = h.rotate_left(28);
        n
    }

    /// nextLong() of Minecraft's XoroshiroRandomSource: two 32-bit halves.
    pub fn next_long(&mut self) -> i64 {
        let a = (self.next_u64() >> 32) as i32;
        let b = (self.next_u64() >> 32) as i32;
        ((a as i64) << 32).wrapping_add(b as i64)
    }

    pub fn skip(&mut self, calls: i32) {
        for _ in 0..calls {
            self.next_u64();
        }
    }
}

/// The pair of multipliers Minecraft derives from the world seed, before "| 1".
fn legacy_multipliers(seed: i64) -> (i64, i64) {
    let mut rng = JavaRng::new(seed);
    (rng.next_long(), rng.next_long())
}

/// setLargeFeatureSeed: the per-chunk random used by carvers and structure starts.
pub fn carver_rng(seed: i64, chunk_x: i32, chunk_z: i32) -> JavaRng {
    let (a, b) = legacy_multipliers(seed);
    JavaRng::new((chunk_x as i64).wrapping_mul(a) ^ (chunk_z as i64).wrapping_mul(b) ^ seed)
}

/// Pre-1.18 setDecorationSeed + setFeatureSeed, with salt = 10000 * step + index.
pub fn legacy_feature_rng(seed: i64, block_x: i32, block_z: i32, salt: i64) -> JavaRng {
    let (a, b) = legacy_multipliers(seed);
    let population = (block_x as i64)
        .wrapping_mul(a | 1)
        .wrapping_add((block_z as i64).wrapping_mul(b | 1))
        ^ seed;
    JavaRng::new(population.wrapping_add(salt))
}

/// 1.18+ setDecorationSeed + setFeatureSeed. Depends on all 64 bits of the world seed.
pub fn xoroshiro_feature_rng(seed: i64, block_x: i32, block_z: i32, salt: i64) -> Xoroshiro {
    let mut rng = Xoroshiro::new(seed);
    let a = rng.next_long() | 1;
    let b = rng.next_long() | 1;
    let population = (block_x as i64)
        .wrapping_mul(a)
        .wrapping_add((block_z as i64).wrapping_mul(b))
        ^ seed;
    Xoroshiro::new(population.wrapping_add(salt))
}

/// Picks an entry from [weight, ...] rows the way the original GoATS tables are walked.
pub fn pick_weighted<const W: usize>(mut value: i32, table: &[[i32; W]]) -> usize {
    let mut id = 0;
    while value > 0 {
        value -= table[id][0];
        if value >= 0 {
            id += 1;
        }
    }
    id
}

/// Shuffle as done by java.util.Collections.shuffle.
pub fn shuffle(rng: &mut JavaRng, items: &mut [i32]) {
    for i in (2..=items.len()).rev() {
        let chosen = rng.next_int(i as i32) as usize;
        items.swap(i - 1, chosen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches_known_values() {
        // new java.util.Random(42): nextInt() = -1170105035, then nextInt(100) = 63.
        let mut rng = JavaRng::new(42);
        assert_eq!(rng.next(32), -1170105035);
        assert_eq!(rng.next_int(100), 63);
    }
}
