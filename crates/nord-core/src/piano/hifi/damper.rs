//! How fast a key lets its strings go: slowly in the bass, at once in the treble, and not at all on
//! the top keys of an acoustic piano, which have no dampers (D313).
//!
//! The files tell which keys those are: the 15 grands and uprights of the factory bank have key-up
//! strokes up to a root between 87 and 91 and none above it, while the tine pianos have them to the
//! top (`docs/research/npno-hifi-engine.md`).

use crate::piano::{NpnoSound, PianoCategory};

/// Fall of a released note on a key without a damper: the recording dies away by itself.
/// ASSUMED: long against those notes, which fall 20 dB in 0.4 s at most.
const NO_DAMPER_S: f32 = 3.0;
/// Time constants of the dampers at two keys, straight in between on a log scale, and at the top.
/// EMPIRICAL: the key-up strokes of White Grand XL 6.3, Velvet Grand Med 6.1 and Black Upright Med
/// 6.1 fall 20 dB (2.3 time constants) in 0.45 s at note 21, 0.16 s around 48, 0.11 s at 88.
const BASS: (f32, f32) = (21.0, 0.195);
const MIDDLE: (f32, f32) = (48.0, 0.070);
const TOP: (f32, f32) = (88.0, 0.048);

pub(super) fn is_acoustic(category: PianoCategory) -> bool {
    matches!(category, PianoCategory::Grand | PianoCategory::Upright)
}

fn on_the_line(x: f32, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) -> f32 {
    let share = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
    y0 * (y1 / y0).powf(share)
}

/// Time constant of a released `note` of `sound`, `None` for the one every other sound has.
pub(super) fn release_s(sound: &NpnoSound, category: PianoCategory, note: u8) -> Option<f32> {
    let mut key_ups = sound.zones.iter().filter(|z| z.trigger_release);
    if sound.recorded || !is_acoustic(category) || key_ups.clone().next().is_none() {
        return None;
    }
    if !key_ups.any(|z| (z.key_low..=z.key_high).contains(&note)) {
        return Some(NO_DAMPER_S);
    }
    let x = f32::from(note);
    Some(if x < MIDDLE.0 {
        on_the_line(x, BASS, MIDDLE)
    } else {
        on_the_line(x, MIDDLE, TOP)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::PianoSampleZone;

    #[test]
    fn the_bass_lets_go_slowly_and_the_top_not_at_all() {
        let mut s = NpnoSound::new_synthetic("s", 60, &[0.0], 35_000.0);
        let of = |s: &NpnoSound, note| release_s(s, PianoCategory::Grand, note);
        assert_eq!(of(&s, 60), None, "no key-up strokes: nothing is known");
        s.zones.push(PianoSampleZone {
            key_low: 21,
            key_high: 88,
            vel_low: 1,
            vel_high: 127,
            root_key: 60,
            tune_cents: 0,
            trigger_release: true,
            damper_down: false,
            stroke_idx: 0,
        });
        let times = [21, 36, 48, 60, 88].map(|n| of(&s, n).expect("a damper"));
        assert!(times.windows(2).all(|w| w[0] > w[1]), "{times:?}");
        assert!((times[0] - BASS.1).abs() < 1e-6 && (times[4] - TOP.1).abs() < 1e-6);
        assert_eq!(of(&s, 89), Some(NO_DAMPER_S));
        assert_eq!(release_s(&s, PianoCategory::Electric, 89), None);
    }
}
