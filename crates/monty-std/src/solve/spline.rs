//! Curves through points.

use super::lu::Lu;
use crate::stats::fail;
use monty_vm::Result;

/// A cubic between each pair of points, with `slopes` at the points. A line
/// is the cubic whose slopes at both ends are its own, so `straight` marks a
/// curve whose slope jumps at a point.
pub struct Spline {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    slopes: Vec<f64>,
    straight: bool,
}

pub fn through(x: &[f64], y: &[f64], shape: &str) -> Result<Spline> {
    let n = x.len();
    if n != y.len() {
        return fail(format!("there are {n} points along and {} up", y.len()));
    }
    if n < 2 {
        return fail("a curve needs at least 2 points");
    }
    if let Some(i) = (1..n).find(|i| x[*i] <= x[i - 1]) {
        return fail(format!("the points have to go up along x, and {} at {i} does not come after {}", x[i], x[i - 1]));
    }
    let h: Vec<f64> = (1..n).map(|i| x[i] - x[i - 1]).collect();
    let d: Vec<f64> = (1..n).map(|i| (y[i] - y[i - 1]) / h[i - 1]).collect();
    let slopes = match shape {
        "straight" => vec![],
        "monotone" => monotone(&h, &d),
        _ if n == 2 => vec![d[0]; 2],
        "natural" => smooth(&h, &d, true),
        // Two pieces have no knot to spare, so three points take one parabola.
        _ if n == 3 => {
            let bend = (d[1] - d[0]) / (h[0] + h[1]);
            vec![d[0] - bend * h[0], d[0] + bend * h[0], d[1] + bend * h[1]]
        }
        _ => smooth(&h, &d, false),
    };
    Ok(Spline { x: x.to_vec(), y: y.to_vec(), slopes, straight: shape == "straight" })
}

/// A continuous second slope. The ends have none, or the first two pieces are
/// one cubic and so are the last two.
fn smooth(h: &[f64], d: &[f64], natural: bool) -> Vec<f64> {
    let n = h.len() + 1;
    let mut rows = vec![[0.0; 3]; n];
    let mut b = vec![0.0; n];
    for i in 1..n - 1 {
        rows[i] = [h[i], 2.0 * (h[i - 1] + h[i]), h[i - 1]];
        b[i] = 3.0 * (h[i] * d[i - 1] + h[i - 1] * d[i]);
    }
    if natural {
        rows[0] = [0.0, 2.0, 1.0];
        b[0] = 3.0 * d[0];
        rows[n - 1] = [1.0, 2.0, 0.0];
        b[n - 1] = 3.0 * d[n - 2];
    } else {
        let (p, q) = (h[0], h[1]);
        rows[0] = [0.0, q, p + q];
        b[0] = ((p + 2.0 * (p + q)) * q * d[0] + p * p * d[1]) / (p + q);
        let (p, q) = (h[n - 2], h[n - 3]);
        rows[n - 1] = [p + q, q, 0.0];
        b[n - 1] = ((p + 2.0 * (p + q)) * q * d[n - 2] + p * p * d[n - 3]) / (p + q);
    }
    if n <= 4 {
        // Too few rows for the sweep to be safe without pivoting.
        let at = |i: usize, j: usize| if j + 1 >= i && j <= i + 1 { rows[i][j + 1 - i] } else { 0.0 };
        if let Some(lu) = Lu::new(n, at) {
            lu.solve(&mut b);
        }
        return b;
    }
    for i in 1..n {
        let m = rows[i][0] / rows[i - 1][1];
        rows[i][1] -= m * rows[i - 1][2];
        b[i] -= m * b[i - 1];
    }
    b[n - 1] /= rows[n - 1][1];
    for i in (0..n - 1).rev() {
        b[i] = (b[i] - rows[i][2] * b[i + 1]) / rows[i][1];
    }
    b
}

/// Fritsch and Butland's slopes, which never overshoot the points.
fn monotone(h: &[f64], d: &[f64]) -> Vec<f64> {
    let n = h.len() + 1;
    if n == 2 {
        return vec![d[0]; 2];
    }
    let end = |h0: f64, h1: f64, d0: f64, d1: f64| {
        let s = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
        if s * d0 <= 0.0 {
            0.0
        } else if d0 * d1 <= 0.0 && s.abs() > 3.0 * d0.abs() {
            3.0 * d0
        } else {
            s
        }
    };
    let mut out = vec![end(h[0], h[1], d[0], d[1])];
    for i in 1..n - 1 {
        out.push(if d[i - 1] * d[i] <= 0.0 {
            0.0
        } else {
            let (p, q) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
            (p + q) / (p / d[i - 1] + q / d[i])
        });
    }
    out.push(end(h[n - 2], h[n - 3], d[n - 2], d[n - 3]));
    out
}

impl Spline {
    fn piece(&self, x: f64) -> Result<usize> {
        let (low, high) = (self.x[0], self.x[self.x.len() - 1]);
        if !(x >= low && x <= high) {
            return fail(format!("{x} is outside the points, which run from {low} to {high}"));
        }
        Ok((self.x.partition_point(|p| *p <= x).max(1) - 1).min(self.x.len() - 2))
    }

    /// The cubic on a piece, in the distance from its left end.
    fn cubic(&self, i: usize) -> [f64; 4] {
        let h = self.x[i + 1] - self.x[i];
        let d = (self.y[i + 1] - self.y[i]) / h;
        if self.straight {
            return [self.y[i], d, 0.0, 0.0];
        }
        let (p, q) = (self.slopes[i], self.slopes[i + 1]);
        [self.y[i], p, (3.0 * d - 2.0 * p - q) / h, (p + q - 2.0 * d) / (h * h)]
    }

    pub fn at(&self, x: f64) -> Result<f64> {
        let i = self.piece(x)?;
        let ([a, b, c, d], u) = (self.cubic(i), x - self.x[i]);
        Ok(a + u * (b + u * (c + u * d)))
    }

    pub fn slope(&self, x: f64) -> Result<f64> {
        let i = self.piece(x)?;
        let ([_, b, c, d], u) = (self.cubic(i), x - self.x[i]);
        Ok(b + u * (2.0 * c + 3.0 * u * d))
    }

    pub fn area(&self, from: f64, to: f64) -> Result<f64> {
        let part = |i: usize, u: f64| {
            let [a, b, c, d] = self.cubic(i);
            u * (a + u * (b / 2.0 + u * (c / 3.0 + u * d / 4.0)))
        };
        let (i, j) = (self.piece(from)?, self.piece(to)?);
        let whole = |a: usize, b: usize| (a..b).map(|k| part(k, self.x[k + 1] - self.x[k])).sum::<f64>();
        let between = if i <= j { whole(i, j) } else { -whole(j, i) };
        Ok(between + part(j, to - self.x[j]) - part(i, from - self.x[i]))
    }
}
