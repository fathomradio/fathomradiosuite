//! In-place radix-2 FFT. Small and dependency-free so the core stays easy to
//! cross-compile to WASM and to a Raspberry Pi.

use std::f32::consts::PI;

/// Forward FFT. `re` and `im` must have the same power-of-two length.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n && n > 0, "fft length");
    bit_reverse(re, im);
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wlen_re, wlen_im) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0;
            let mut w_im = 0.0;
            for k in 0..len / 2 {
                let j = i + k + len / 2;
                let v_re = re[j] * w_re - im[j] * w_im;
                let v_im = re[j] * w_im + im[j] * w_re;
                re[j] = re[i + k] - v_re;
                im[j] = im[i + k] - v_im;
                re[i + k] += v_re;
                im[i + k] += v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

fn bit_reverse(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
}

#[must_use]
pub fn hann(n: usize, i: usize) -> f32 {
    if n <= 1 {
        return 1.0;
    }
    0.5 - 0.5 * (2.0 * PI * i as f32 / (n as f32)).cos()
}

/// Next power of two in `min..=max`, aiming near `target`.
#[must_use]
pub fn pow2_clamp(target: usize, min: usize, max: usize) -> usize {
    let t = target.clamp(min, max).next_power_of_two();
    if t > max {
        max.next_power_of_two().min(max)
    } else if t < min {
        min.next_power_of_two()
    } else {
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_lands_in_one_bin() {
        let n = 1024;
        let k = 40usize;
        let mut re = vec![0.0; n];
        let mut im = vec![0.0; n];
        for i in 0..n {
            re[i] = (2.0 * PI * k as f32 * i as f32 / n as f32).cos();
        }
        fft(&mut re, &mut im);
        let mag = |i: usize| (re[i] * re[i] + im[i] * im[i]).sqrt();
        let peak = mag(k);
        assert!(peak > mag(k + 2) * 20.0, "peak {peak} neighbor {}", mag(k + 2));
        assert!(peak > mag(1) * 20.0);
    }
}
