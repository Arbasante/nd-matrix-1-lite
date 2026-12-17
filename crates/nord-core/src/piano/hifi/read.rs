//! Reads one stroke of a voice into the voice's sum.

use super::kernel::{mac, Bank, BEFORE, TAPS};
use super::Part;
use crate::piano::pcm::{PianoPcm, Tap};
use crate::piano::{sample_loop, tail_fade, LoadedPianoStroke};

/// What the strokes of a voice have in common for one block.
pub(super) struct Run<'a> {
    pub bank: &'a Bank,
    /// Stroke samples per output sample, and the same for the second string of UNISON.
    pub step: f64,
    pub twin: Option<f64>,
    /// How far the dampers are lifted at each frame.
    pub lift: &'a [f32],
    pub sample_rate: f32,
}

/// The two sides of a stroke in one storage form.
struct Sides<'a, T> {
    left: &'a [T],
    right: Option<&'a [T]>,
    /// Length of the loop, if the stroke has one.
    repeat: Option<usize>,
}

impl<T: Tap> Sides<'_, T> {
    /// Sample `i`: silence before the stroke (VERIFIED: the hardware voice starts from a zero
    /// history, `docs/research/smp-voice.md` s6), the loop again or silence after it.
    fn sample(&self, pcm: &[T], i: isize) -> f32 {
        let Ok(mut i) = usize::try_from(i) else {
            return 0.0;
        };
        if let Some(len) = self.repeat.filter(|_| i >= pcm.len()) {
            i = i.saturating_sub(len);
        }
        pcm.get(i).map_or(0.0, |x| x.unit())
    }

    #[inline(always)]
    fn side(&self, pcm: &[T], at: isize, w: &[f32; TAPS]) -> f32 {
        let inner = usize::try_from(at)
            .ok()
            .and_then(|at| pcm.get(at..at + TAPS))
            .and_then(|s| <&[T; TAPS]>::try_from(s).ok());
        match inner {
            Some(s) => mac(s, w),
            None => mac(
                &std::array::from_fn(|t| self.sample(pcm, at + t as isize)),
                w,
            ),
        }
    }

    /// Both sides at `pos`.
    #[inline(always)]
    fn at(&self, pos: f64, bank: &Bank) -> [f32; 2] {
        let n = pos as usize;
        let w = bank.weights((pos - n as f64) as f32);
        let at = n as isize + 1 - BEFORE as isize;
        let l = self.side(self.left, at, &w);
        [l, self.right.map_or(l, |r| self.side(r, at, &w))]
    }
}

fn run<T: Tap>(
    part: &mut Part,
    stroke: &LoadedPianoStroke,
    (left, right): (&[T], Option<&[T]>),
    run: &Run,
    sum: &mut [[f32; 2]],
) -> bool {
    let looped = stroke.loop_start.zip(stroke.loop_end);
    let looped = looped.filter(|(a, b)| a < b && *b <= left.len());
    let sides = Sides {
        left,
        right,
        repeat: looped.map(|(a, b)| b - a),
    };
    let fall = sample_loop::frame_factor(sample_loop::rate_x(stroke.loop_decay), run.sample_rate);
    for (out, lift) in sum.iter_mut().zip(run.lift) {
        if part.pos >= left.len() as f64 {
            return false;
        }
        let mut gain = (part.down + (part.up - part.down) * lift) * part.env;
        // A silent stroke only keeps its place.
        if gain != 0.0 {
            if looped.is_none() {
                gain *= tail_fade::tail_gain(part.pos, left.len(), stroke.sample_rate);
            }
            let [mut l, mut r] = sides.at(part.pos, run.bank);
            if run.twin.is_some() && part.twin < left.len() as f64 {
                let [dl, dr] = sides.at(part.twin, run.bank);
                (l, r) = (0.75 * l + 0.25 * dl, 0.25 * r + 0.75 * dr);
            }
            out[0] += l * gain;
            out[1] += r * gain;
        }
        part.pos += run.step;
        if let Some(step) = run.twin {
            part.twin += step;
        }
        if let Some((start, end)) = looped {
            part.pos = sample_loop::wrap(part.pos, start, end);
            part.twin = sample_loop::wrap(part.twin, start, end);
            if sample_loop::in_loop(part.pos, start) {
                part.env *= fall;
            }
        }
    }
    true
}

/// Adds `stroke` to `sum`, one entry per frame of `r.lift`; `false` once it has ended.
pub(super) fn add(
    part: &mut Part,
    stroke: &LoadedPianoStroke,
    r: &Run,
    sum: &mut [[f32; 2]],
) -> bool {
    match (&stroke.pcm, &stroke.pcm_right) {
        (PianoPcm::Int16(a), Some(PianoPcm::Int16(b))) => run(part, stroke, (a, Some(b)), r, sum),
        (PianoPcm::Int16(a), _) => run(part, stroke, (a, None), r, sum),
        (PianoPcm::Float(a), Some(PianoPcm::Float(b))) => run(part, stroke, (a, Some(b)), r, sum),
        (PianoPcm::Float(a), _) => run(part, stroke, (a, None), r, sum),
    }
}

#[cfg(test)]
mod tests {
    use super::super::kernel::Kernel;
    use super::*;
    use crate::piano::NpnoSound;

    fn read(stroke: &LoadedPianoStroke, frames: usize, step: f64) -> (Vec<f32>, bool) {
        let mut part = Part {
            down: 1.0,
            env: 1.0,
            ..Part::default()
        };
        let mut sum = vec![[0.0; 2]; frames];
        let r = Run {
            bank: Kernel::shared().bank(step),
            step,
            twin: None,
            lift: &vec![0.0; frames],
            sample_rate: 48_000.0,
        };
        let alive = add(&mut part, stroke, &r, &mut sum);
        (sum.iter().map(|f| f[0]).collect(), alive)
    }

    #[test]
    fn a_loop_has_no_seam_and_a_stroke_without_one_ends() {
        // 100 samples per period; the loop holds five periods.
        let pcm: Vec<f32> = (0..1000)
            .map(|n| (n as f32 * std::f32::consts::TAU / 100.0).sin() * 0.5)
            .collect();
        let mut s = NpnoSound::new_synthetic("t", 60, &pcm, 35_000.0)
            .strokes
            .remove(0);
        assert!(!read(&s, 2000, 0.75).1, "ended");
        (s.loop_start, s.loop_end) = (Some(500), Some(1000));
        let (out, alive) = read(&s, 8000, 0.75);
        assert!(alive);
        for (n, y) in out.iter().enumerate().skip(40) {
            let want = (n as f32 * 0.75 * std::f32::consts::TAU / 100.0).sin() * 0.5;
            assert!((y - want).abs() < 1e-3, "frame {n}: {y} for {want}");
        }
    }

    #[test]
    fn a_muted_stroke_keeps_its_place() {
        let pcm: Vec<f32> = (0..3000).map(|n| n as f32 / 3000.0).collect();
        let s = NpnoSound::new_synthetic("t", 60, &pcm, 35_000.0)
            .strokes
            .remove(0);
        let mut part = Part {
            up: 1.0,
            env: 1.0,
            ..Part::default()
        };
        let mut sum = [[0.0; 2]; 64];
        let r = |lift: &'static [f32]| Run {
            bank: Kernel::shared().bank(0.5),
            step: 0.5,
            twin: None,
            lift,
            sample_rate: 48_000.0,
        };
        assert!(add(&mut part, &s, &r(&[0.0; 64]), &mut sum));
        assert_eq!((sum[63][0], part.pos), (0.0, 32.0));
        assert!(add(&mut part, &s, &r(&[1.0; 64]), &mut sum));
        assert!((sum[0][0] - 32.0 / 3000.0).abs() < 1e-4);
    }
}
