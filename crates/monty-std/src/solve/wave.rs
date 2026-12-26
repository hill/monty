//! Fourier transforms, power spectra and filters.

use super::lu::Complex;
use std::f64::consts::PI;

fn turn(angle: f64) -> Complex {
    Complex(angle.cos(), angle.sin())
}

/// The transform, or its inverse without the division by the length.
pub fn fft(x: &mut [Complex], back: bool) {
    let n = x.len();
    if n < 2 {
        return;
    }
    if n.is_power_of_two() {
        return radix(x, back);
    }
    // Bluestein's method makes any length a convolution of a power of two.
    let sign = if back { 1.0 } else { -1.0 };
    let m = (2 * n - 1).next_power_of_two();
    // k squared wraps every 2n, which keeps the angle exact for a long signal.
    let chirp: Vec<Complex> =
        (0..n).map(|k| turn(sign * PI * ((k as u128 * k as u128) % (2 * n as u128)) as f64 / n as f64)).collect();
    let flip = |c: Complex| Complex(c.0, -c.1);
    let mut a = vec![Complex(0.0, 0.0); m];
    let mut b = a.clone();
    for k in 0..n {
        a[k] = x[k] * chirp[k];
        b[k] = flip(chirp[k]);
        b[(m - k) % m] = b[k];
    }
    radix(&mut a, false);
    radix(&mut b, false);
    a.iter_mut().zip(&b).for_each(|(a, b)| *a = *a * *b);
    radix(&mut a, true);
    for k in 0..n {
        x[k] = Complex(a[k].0 / m as f64, a[k].1 / m as f64) * chirp[k];
    }
}

fn radix(x: &mut [Complex], back: bool) {
    let n = x.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            x.swap(i, j);
        }
    }
    let sign = if back { 1.0 } else { -1.0 };
    let turns: Vec<Complex> = (0..n / 2).map(|k| turn(sign * 2.0 * PI * k as f64 / n as f64)).collect();
    let mut half = 1;
    while half < n {
        let stride = n / (2 * half);
        for block in x.chunks_exact_mut(2 * half) {
            let (left, right) = block.split_at_mut(half);
            for k in 0..half {
                let t = right[k] * turns[k * stride];
                right[k] = left[k] - t;
                left[k] = left[k] + t;
            }
        }
        half *= 2;
    }
}

/// Welch's power density: Hann windows that overlap by half, each with its
/// mean taken off. The frequencies are in cycles for each step of `rate`.
pub fn power(x: &[f64], rate: f64, window: usize) -> (Vec<f64>, Vec<f64>) {
    let w = window.min(x.len());
    let hann: Vec<f64> = (0..w).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / w as f64).cos()).collect();
    let weight: f64 = hann.iter().map(|h| h * h).sum();
    let hop = w - w / 2;
    let bins = w / 2 + 1;
    let mut total = vec![0.0; bins];
    let mut count = 0.0;
    let mut from = 0;
    while from + w <= x.len() {
        let part = &x[from..from + w];
        let mean = part.iter().sum::<f64>() / w as f64;
        let mut z: Vec<Complex> = part.iter().zip(&hann).map(|(x, h)| Complex((x - mean) * h, 0.0)).collect();
        fft(&mut z, false);
        for (k, t) in total.iter_mut().enumerate() {
            // A frequency below zero mirrors each one between the ends.
            let twice = if k == 0 || (w.is_multiple_of(2) && k == w / 2) { 1.0 } else { 2.0 };
            *t += twice * (z[k].0.powi(2) + z[k].1.powi(2)) / (rate * weight);
        }
        count += 1.0;
        from += hop;
    }
    total.iter_mut().for_each(|t| *t /= count);
    ((0..bins).map(|k| k as f64 * rate / w as f64).collect(), total)
}

/// One second-order part of a filter, `[b0, b1, b2, a1, a2]`.
type Section = [f64; 5];

/// Butterworth's filter by the bilinear transform. `cut` is a share of half
/// the sampling rate.
fn butterworth(order: usize, cut: f64, high: bool) -> Vec<Section> {
    let w = (PI * cut / 2.0).tan();
    let mut out = Vec::new();
    for k in 0..order / 2 {
        // A pair of poles on the circle of radius w.
        let q = 2.0 * (PI * (2 * k + 1) as f64 / (2 * order) as f64).sin();
        let a0 = 1.0 + q * w + w * w;
        let b = if high { [1.0, -2.0, 1.0] } else { [w * w, 2.0 * w * w, w * w] };
        out.push([b[0] / a0, b[1] / a0, b[2] / a0, 2.0 * (w * w - 1.0) / a0, (1.0 - q * w + w * w) / a0]);
    }
    if order % 2 == 1 {
        let a0 = 1.0 + w;
        let b = if high { [1.0, -1.0] } else { [w, w] };
        out.push([b[0] / a0, b[1] / a0, 0.0, (w - 1.0) / a0, 0.0]);
    }
    out
}

/// Runs the filter forwards then backwards, so nothing moves in time. The
/// ends are padded with the signal turned about each of them.
pub fn filter(x: &[f64], order: usize, cut: f64, high: bool) -> Vec<f64> {
    let sections = butterworth(order, cut, high);
    let n = x.len();
    let pad = (3 * (2 * sections.len() + 1 - order % 2)).min(n - 1);
    let mut y: Vec<f64> = (1..=pad).rev().map(|i| 2.0 * x[0] - x[i]).collect();
    y.extend_from_slice(x);
    y.extend((1..=pad).map(|i| 2.0 * x[n - 1] - x[n - 1 - i]));
    for _ in 0..2 {
        let mut level = y[0];
        for [b0, b1, b2, a1, a2] in &sections {
            // The state that a constant signal of this level leaves behind.
            let gain = (b0 + b1 + b2) / (1.0 + a1 + a2);
            let mut s2 = (b2 - a2 * gain) * level;
            let mut s1 = (b1 - a1 * gain) * level + s2;
            level *= gain;
            for v in &mut y {
                let out = b0 * *v + s1;
                s1 = b1 * *v - a1 * out + s2;
                s2 = b2 * *v - a2 * out;
                *v = out;
            }
        }
        y.reverse();
    }
    y[pad..pad + n].to_vec()
}
