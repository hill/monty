//! A small dense factorisation, for real matrices and complex ones.

use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Debug)]
pub struct Complex(pub f64, pub f64);

impl Add for Complex {
    type Output = Complex;
    fn add(self, o: Complex) -> Complex {
        Complex(self.0 + o.0, self.1 + o.1)
    }
}
impl Sub for Complex {
    type Output = Complex;
    fn sub(self, o: Complex) -> Complex {
        Complex(self.0 - o.0, self.1 - o.1)
    }
}
impl Mul for Complex {
    type Output = Complex;
    fn mul(self, o: Complex) -> Complex {
        Complex(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
}
impl Div for Complex {
    type Output = Complex;
    fn div(self, o: Complex) -> Complex {
        let d = o.0 * o.0 + o.1 * o.1;
        Complex((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
}

pub trait Field: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> {
    fn size(self) -> f64;
}
impl Field for f64 {
    fn size(self) -> f64 {
        self.abs()
    }
}
impl Field for Complex {
    fn size(self) -> f64 {
        self.0.hypot(self.1)
    }
}

pub struct Lu<F> {
    n: usize,
    a: Vec<F>,
    swaps: Vec<usize>,
}

impl<F: Field> Lu<F> {
    /// None when the matrix is singular or holds what is no number.
    pub fn new(n: usize, at: impl Fn(usize, usize) -> F) -> Option<Lu<F>> {
        let mut a: Vec<F> = (0..n * n).map(|k| at(k / n, k % n)).collect();
        let mut swaps = Vec::with_capacity(n);
        for k in 0..n {
            let best = (k..n).max_by(|i, j| a[i * n + k].size().total_cmp(&a[j * n + k].size()))?;
            let size = a[best * n + k].size();
            if !(size > 0.0 && size.is_finite()) {
                return None;
            }
            swaps.push(best);
            if best != k {
                (0..n).for_each(|j| a.swap(k * n + j, best * n + j));
            }
            let (top, rest) = a.split_at_mut((k + 1) * n);
            let pivot = &top[k * n..];
            for row in rest.chunks_exact_mut(n) {
                let m = row[k] / pivot[k];
                row[k] = m;
                if m.size() != 0.0 {
                    (k + 1..n).for_each(|j| row[j] = row[j] - m * pivot[j]);
                }
            }
        }
        Some(Lu { n, a, swaps })
    }

    pub fn solve(&self, b: &mut [F]) {
        let n = self.n;
        for k in 0..n {
            b.swap(k, self.swaps[k]);
        }
        for i in 0..n {
            for j in 0..i {
                b[i] = b[i] - self.a[i * n + j] * b[j];
            }
        }
        for i in (0..n).rev() {
            for j in i + 1..n {
                b[i] = b[i] - self.a[i * n + j] * b[j];
            }
            b[i] = b[i] / self.a[i * n + i];
        }
    }
}
