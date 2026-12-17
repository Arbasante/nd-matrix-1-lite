//! Band-limited reading of a stroke between its samples.
//!
//! `.npno` material is stored at 35 kHz and every note is read at another speed than the sound
//! card runs. The hardware reads it with 6 points, one of 256 phases and a rounded result
//! (`q31_kernel`). This kernel takes 24 points, interpolates between the phases and does not round.
//!
//! ```text
//! h(d) = c sinc(c d) kaiser(d / 12, beta)      |d| < 12 samples, per phase normalised to sum 1
//! ```
//!
//! `c` is 1 while the output can hold the whole band of the stroke. A stroke read faster than the
//! output runs (notes far above their root) takes the next of nine lower cutoffs, so its treble
//! does not fold back.

use crate::piano::pcm::Tap;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// Points read per output sample.
pub const TAPS: usize = 24;
/// Points before the read position, the one at it included.
pub const BEFORE: usize = TAPS / 2;
/// Stored phases. ASSUMED: straight lines between 256 phases leave an error under -85 dB
/// (`tests::a_tone_comes_out_clean`).
const PHASES: usize = 256;
/// Kaiser window shape. ASSUMED: a design choice, about 80 dB of image rejection beyond 21.5 kHz
/// at a flat band to 13 kHz; the recordings hold -60 dB and less above 14 kHz
/// (`docs/research/npno-hifi-engine.md`).
const BETA: f64 = 8.0;
/// Cutoffs: full band, then four per octave down to a quarter of it.
const BANKS: usize = 9;

/// `[phase][tap]`; one phase more than used, to interpolate towards.
type Rows = [[f32; TAPS]; PHASES + 1];

#[derive(Debug, Clone)]
pub struct Bank {
    rows: Box<Rows>,
}

#[derive(Debug)]
pub struct Kernel {
    banks: [Bank; BANKS],
}

/// Modified Bessel function of order 0 (power series).
fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..60 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

impl Bank {
    fn new(cutoff: f64) -> Self {
        let half = BEFORE as f64;
        let rows = (0..=PHASES)
            .map(|p| {
                let h: [f64; TAPS] = std::array::from_fn(|t| {
                    let d = t as f64 - (half - 1.0) - p as f64 / PHASES as f64;
                    let x = (d / half).abs().min(1.0);
                    sinc(cutoff * d) * bessel_i0(BETA * (1.0 - x * x).sqrt())
                });
                let sum: f64 = h.iter().sum();
                h.map(|v| (v / sum) as f32)
            })
            .collect::<Vec<_>>();
        Self {
            rows: rows.try_into().expect("one row per phase"),
        }
    }

    /// Weights of the points for a read position `frac` past a sample.
    #[inline(always)]
    pub fn weights(&self, frac: f32) -> [f32; TAPS] {
        let x = frac * PHASES as f32;
        let p = (x as usize).min(PHASES - 1);
        let f = x - p as f32;
        let (a, b) = (&self.rows[p], &self.rows[p + 1]);
        std::array::from_fn(|t| a[t] + f * (b[t] - a[t]))
    }
}

/// `sum_t pcm[t] w[t]` in PCM units. Eight running sums: the compiler turns them into vector
/// registers, and the order of the additions is fixed, so every machine gives the same bits.
#[inline(always)]
pub fn mac<T: Tap>(pcm: &[T; TAPS], w: &[f32; TAPS]) -> f32 {
    const LANES: usize = 8;
    let mut acc = [0.0f32; LANES];
    for at in (0..TAPS).step_by(LANES) {
        for (k, a) in acc.iter_mut().enumerate() {
            *a += pcm[at + k].raw() * w[at + k];
        }
    }
    let [a, b, c, d, e, f, g, h] = acc;
    (((a + e) + (b + f)) + ((c + g) + (d + h))) * T::UNIT
}

impl Kernel {
    fn new() -> Self {
        Self {
            banks: std::array::from_fn(|k| Bank::new((-(k as f64) / 4.0).exp2())),
        }
    }

    /// Process-wide tables (about 220 KB), built on first use, never inside the audio callback.
    pub fn shared() -> &'static Self {
        static KERNEL: OnceLock<Kernel> = OnceLock::new();
        KERNEL.get_or_init(Self::new)
    }

    /// The widest bank that does not fold at `step` stroke samples per output sample.
    pub fn bank(&self, step: f64) -> &Bank {
        let k = if step > 1.0 {
            (step.log2() * 4.0).ceil() as usize
        } else {
            0
        };
        &self.banks[k.min(BANKS - 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tone of `f` cycles per stroke sample.
    fn tone(f: f64) -> Vec<f32> {
        (0..4096)
            .map(|n| (n as f64 * f * 2.0 * PI).sin() as f32)
            .collect()
    }

    fn read(pcm: &[f32], pos: f64, bank: &Bank) -> f32 {
        let n = pos as usize;
        let w = bank.weights((pos - n as f64) as f32);
        let at = n + 1 - BEFORE;
        mac(pcm[at..at + TAPS].try_into().expect("taps"), &w)
    }

    /// Level in dB of the difference to the exact tone, and of the output itself.
    fn errors(f: f64, step: f64) -> (f64, f64) {
        let pcm = tone(f);
        let bank = Kernel::shared().bank(step);
        let (mut e, mut s, mut n) = (0.0, 0.0, 0.0);
        let mut pos = 100.0;
        while pos < 3900.0 {
            let y = f64::from(read(&pcm, pos, bank));
            e += (y - (pos * f * 2.0 * PI).sin()).powi(2);
            s += y * y;
            n += 0.5;
            pos += step;
        }
        (10.0 * (e / n).log10(), 10.0 * (s / n).log10())
    }

    #[test]
    fn a_tone_comes_out_clean() {
        // 35 kHz material on a 48 kHz sound card: 350 Hz, 3.5 kHz, 10.5 kHz, 13 kHz.
        for (f, max) in [(0.01, -85.0), (0.1, -85.0), (0.3, -75.0), (0.371, -50.0)] {
            let (error, _) = errors(f, 35.0 / 48.0);
            assert!(error < max, "{f} cycles per sample: {error:.1} dB");
        }
    }

    #[test]
    fn treble_above_the_output_band_does_not_fold_back() {
        // Read at double speed the output holds 0.25 cycles per sample; 0.45 would fold.
        let (_, folded) = errors(0.45, 2.0);
        let (_, kept) = errors(0.1, 2.0);
        assert!(folded < -60.0, "{folded:.1} dB");
        assert!(kept > -0.5, "{kept:.1} dB");
        assert!(std::ptr::eq(
            Kernel::shared().bank(99.0),
            &Kernel::shared().banks[BANKS - 1]
        ));
    }

    #[test]
    fn integers_and_floats_give_the_same_bits_and_a_constant_stays() {
        let ints: [i16; TAPS] = std::array::from_fn(|t| (t as i16 * 731) % 4000 - 2000);
        let floats = ints.map(|y| f32::from(y) / 8192.0);
        for k in 0..50 {
            let w = Kernel::shared().bank(0.7).weights(k as f32 / 50.0);
            assert_eq!(mac(&ints, &w), mac(&floats, &w));
            assert!((mac(&[1.0f32; TAPS], &w) - 1.0).abs() < 1e-6);
        }
    }
}
