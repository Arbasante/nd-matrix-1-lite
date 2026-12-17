//! Strokes of one key that were recorded in phase, and the mix of two of them for a velocity.
//!
//! A root has 6 to 20 strokes per layer, from loud to soft. The firmware plays the one whose range
//! the velocity falls in, so the tone jumps where two ranges meet. In the grands and uprights
//! neighbours are the same waveform with more or less treble (correlation 0.96 to 1.00 from the
//! first sample, `docs/research/npno-hifi-engine.md`), so they can be mixed without one cancelling
//! the other: the tone then follows the velocity without steps. Strokes that are not in phase
//! (Wurlitzer, DX7, Clavinet) keep the firmware's choice.

use crate::piano::npno_level::NpnoLevel;
use crate::piano::LoadedPianoStroke;

/// Frames compared at the start and from half a second on (0.1 s at 35 kHz).
const WINDOW: usize = 3_500;
const LATER: usize = 17_500;
/// Least correlation at the start and later. ASSUMED: at 0.9 an equal mix loses 0.2 dB, at 0.7
/// later in the decay 0.7 dB; below that the partials begin to cancel audibly.
const MIN_START: f64 = 0.9;
const MIN_LATER: f64 = 0.7;
/// Below this share a neighbour is left out. ASSUMED: -34 dB under the main stroke.
const MIN_SHARE: f32 = 0.02;

fn correlation(a: &LoadedPianoStroke, b: &LoadedPianoStroke, from: usize) -> Option<f64> {
    let end = a.pcm.len().min(b.pcm.len()).min(from + WINDOW);
    if end < from + WINDOW / 4 {
        return None;
    }
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for i in from..end {
        let (x, y) = (f64::from(a.pcm.get(i)), f64::from(b.pcm.get(i)));
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    Some(ab / (aa * bb).sqrt().max(1e-30))
}

fn matches(a: &LoadedPianoStroke, b: &LoadedPianoStroke) -> bool {
    let same_kind = a.sample_rate == b.sample_rate && a.root_key == b.root_key;
    same_kind
        && correlation(a, b, 0).is_some_and(|c| c >= MIN_START)
        && correlation(a, b, LATER).is_none_or(|c| c >= MIN_LATER)
}

/// For every stroke, whether the next softer one of its list is in phase with it.
pub fn in_phase(model: &NpnoLevel, strokes: &[LoadedPianoStroke]) -> Vec<bool> {
    let mut out = vec![false; strokes.len()];
    for list in model.lists() {
        for pair in list.windows(2) {
            let [a, b] = [pair[0], pair[1]].map(|s| usize::from(s.index));
            if let (Some(x), Some(y)) = (strokes.get(a), strokes.get(b)) {
                out[a] = matches(x, y);
            }
        }
    }
    out
}

/// Strokes `(index in the list, share)` for velocity position `at`, the main one first.
///
/// `thresholds` are the first positions of the strokes, ascending. Each stroke sounds alone in the
/// middle of its range; from there to the middle of the next one the two change places in a
/// straight line. The firmware's choice is always the larger part.
pub fn mix(thresholds: &[u8], at: f32, joined: impl Fn(usize) -> bool) -> [(usize, f32); 2] {
    let n = thresholds.len();
    let first = |i: usize| f32::from(thresholds[i]);
    let own = (0..n).rev().find(|&i| first(i) <= at).unwrap_or(0);
    let middle = |i: usize| {
        if i + 1 < n {
            0.5 * (first(i) + first(i + 1))
        } else if i > 0 {
            first(i) + 0.5 * (first(i) - first(i - 1))
        } else {
            first(i)
        }
    };
    let alone = [(own, 1.0), (own, 0.0)];
    if n == 0 {
        return alone;
    }
    let m = middle(own);
    // The neighbour on the side of the position, and the edge between the two.
    let (other, edge, upper) = if at < m && own > 0 {
        (own - 1, first(own), own - 1)
    } else if at > m && own + 1 < n {
        (own + 1, first(own + 1), own)
    } else {
        return alone;
    };
    if !joined(upper) {
        return alone;
    }
    let share = 0.5 * ((at - m) / (edge - m)).clamp(0.0, 1.0);
    if share < MIN_SHARE {
        return alone;
    }
    [(own, 1.0 - share), (other, share)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::npno_level::test_image;
    use crate::piano::NpnoSound;

    fn stroke(pcm: Vec<f32>) -> LoadedPianoStroke {
        NpnoSound::new_synthetic("s", 60, &pcm, 35_000.0)
            .strokes
            .remove(0)
    }

    fn tone(bright: f32, shift: f32) -> LoadedPianoStroke {
        stroke(
            (0..25_000)
                .map(|n| {
                    let x = n as f32 * 0.05 + shift;
                    0.5 * x.sin() + bright * (3.0 * x).sin()
                })
                .collect(),
        )
    }

    #[test]
    fn strokes_in_phase_are_found_and_others_are_not() {
        let strokes = [tone(0.1, 0.0), tone(0.05, 0.0), tone(0.05, 2.0)];
        let image = test_image(60, &[(0, 0, 0), (0, 0, 30), (0, 0, 60)], 0);
        let model = NpnoLevel::parse(&image).expect("model");
        assert_eq!(in_phase(&model, &strokes), [true, false, false]);
        // Too short to judge the start: not joined.
        assert!(!matches(&stroke(vec![0.1; 50]), &stroke(vec![0.1; 50])));
    }

    #[test]
    fn the_mix_moves_without_steps_and_keeps_the_firmwares_choice_in_front() {
        let t = [0u8, 20, 50, 60, 120];
        let mut last: Option<[f32; 5]> = None;
        for at in 0..=2490 {
            let at = at as f32 / 10.0;
            let parts = mix(&t, at, |_| true);
            let own = t.iter().rposition(|&x| f32::from(x) <= at).unwrap_or(0);
            assert_eq!(parts[0].0, own);
            assert!(parts[0].1 >= 0.5 && (parts[0].1 + parts[1].1 - 1.0).abs() < 1e-6);
            let mut now = [0.0; 5];
            for (i, share) in parts {
                now[i] += share;
            }
            if let Some(last) = last {
                for (a, b) in now.iter().zip(last) {
                    assert!((a - b).abs() < 0.03, "step at {at}");
                }
            }
            last = Some(now);
        }
        assert_eq!(mix(&t, 35.0, |_| true)[0], (1, 1.0), "alone in the middle");
    }

    #[test]
    fn strokes_out_of_phase_are_never_mixed() {
        for at in 0..130 {
            let parts = mix(&[0, 20, 50], at as f32, |_| false);
            assert_eq!((parts[0].1, parts[1].1), (1.0, 0.0));
        }
        assert_eq!(mix(&[], 5.0, |_| true)[0], (0, 1.0));
    }
}
