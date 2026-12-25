//! The Mersenne Twister, seeded and read the way CPython's `random` module
//! does it, so a seeded program gives the same numbers on both.

const N: usize = 624;
const M: usize = 397;

pub struct Rng {
    state: [u32; N],
    at: usize,
    /// `gauss` makes two values at a time and keeps the second.
    spare: Option<f64>,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let key = if seed >> 32 == 0 { vec![seed as u32] } else { vec![seed as u32, (seed >> 32) as u32] };
        let mut s = [0u32; N];
        s[0] = 19650218;
        for i in 1..N {
            s[i] = 1812433253u32.wrapping_mul(s[i - 1] ^ (s[i - 1] >> 30)).wrapping_add(i as u32);
        }
        let (mut i, mut j) = (1, 0);
        for _ in 0..N.max(key.len()) {
            s[i] = (s[i] ^ (s[i - 1] ^ (s[i - 1] >> 30)).wrapping_mul(1664525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j = (j + 1) % key.len();
            if i >= N {
                s[0] = s[N - 1];
                i = 1;
            }
        }
        for _ in 0..N - 1 {
            s[i] = (s[i] ^ (s[i - 1] ^ (s[i - 1] >> 30)).wrapping_mul(1566083941)).wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                s[0] = s[N - 1];
                i = 1;
            }
        }
        s[0] = 0x8000_0000;
        Rng { state: s, at: N, spare: None }
    }

    fn word(&mut self) -> u32 {
        if self.at >= N {
            for i in 0..N {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % N] & 0x7fff_ffff);
                let odd = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[i] = self.state[(i + M) % N] ^ (y >> 1) ^ odd;
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// In [0, 1), with 53 random bits.
    pub fn random(&mut self) -> f64 {
        let (a, b) = (self.word() >> 5, self.word() >> 6);
        (a as f64 * 67108864.0 + b as f64) / 9007199254740992.0
    }

    pub fn gauss(&mut self, mu: f64, sigma: f64) -> f64 {
        let z = match self.spare.take() {
            Some(z) => z,
            None => {
                let angle = self.random() * std::f64::consts::TAU;
                let radius = (-2.0 * (1.0 - self.random()).ln()).sqrt();
                self.spare = Some(angle.sin() * radius);
                angle.cos() * radius
            }
        };
        mu + z * sigma
    }

    pub fn normal(&mut self, mu: f64, sigma: f64) -> f64 {
        let magic = 4.0 * (-0.5f64).exp() / 2f64.sqrt();
        loop {
            let u = self.random();
            let v = 1.0 - self.random();
            let z = magic * (u - 0.5) / v;
            if z * z / 4.0 <= -v.ln() {
                return mu + z * sigma;
            }
        }
    }

    /// A whole number below `n`, which is at least 1.
    pub fn below(&mut self, n: usize) -> usize {
        let bits = usize::BITS - n.leading_zeros();
        loop {
            let r = if bits <= 32 {
                (self.word() >> (32 - bits)) as usize
            } else {
                let low = self.word() as u64;
                let high = (self.word() >> (64 - bits)) as u64;
                (high << 32 | low) as usize
            };
            if r < n {
                return r;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The constants are what CPython 3.14's `random.Random(seed)` gives.
    #[test]
    fn matches_cpython() {
        assert_eq!(Rng::new(7).random(), RANDOM);
        let mut r = Rng::new(7);
        assert_eq!([r.gauss(0.0, 1.0), r.gauss(0.0, 1.0)], GAUSS);
        assert_eq!(Rng::new(7).below(6), BELOW);
        assert_eq!(Rng::new(7).normal(0.0, 1.0), NORMAL);
        assert_eq!(Rng::new(0xdead_beef_1234_5678).random(), BIG);
    }

    const RANDOM: f64 = 0.32383276483316237;
    const GAUSS: [f64; 2] = [-0.2558802884476004, 0.511431512516514];
    const BELOW: usize = 2;
    const NORMAL: f64 = -0.35590824951057143;
    const BIG: f64 = 0.3374006766856258;
}
