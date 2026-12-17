//! Note-on of the high-fidelity engine: which strokes a note plays, and how loud each is.
//!
//! The firmware starts two voices for grands, uprights and most electric pianos. For grands and
//! uprights the first is the same strike recorded with the dampers lifted (record kind 1); the two
//! are aligned to the sample (correlation 0.97 to 0.99 at lag 0), and the voice records the
//! firmware writes mute the first one (`docs/research/smp-slew.md` s6). They are made to be faded
//! into each other, so here the pedal does that: dampers down plays the plain strike, dampers up
//! the one with the open strings. ASSUMED: that the pedal drives the fade; the hardware message for
//! it is not decoded. For electric pianos the first voice is a softer strike up to 5 ms out of step
//! with the main one, which colours the sum like a comb; only the main one is played.
//!
//! The main stroke gets the level the two voices have together, the one the default engine was
//! compared to recordings with.

use super::{damper, phase, Parts};
use crate::piano::npno_level::{NpnoLevel, VoiceLevel};
use crate::piano::touch_curve::TouchCurve;
use crate::piano::{PianoLayer, PianoVoice};

/// Most strokes of a list that are looked at. ASSUMED: the longest list of the 38 factory sounds
/// has 21.
const MAX_LIST: usize = 64;
/// Record kinds: struck with the dampers on, and with the dampers lifted.
const DAMPED: u8 = 0;
const OPEN: u8 = 1;

/// Strokes `(record, gain against the main voice)` of one layer for a velocity.
fn strokes(
    model: &NpnoLevel,
    in_phase: &[bool],
    (note, velocity, touch): (u8, u8, TouchCurve),
    layer: u8,
    main: f32,
) -> [(u16, f32); 2] {
    let mut thresholds = [0u8; MAX_LIST];
    let mut n = 0;
    for (slot, s) in thresholds.iter_mut().zip(model.strokes_of(note, layer)) {
        *slot = s.threshold;
        n += 1;
    }
    let stroke = |i: usize| model.strokes_of(note, layer).nth(i);
    let joined = |i: usize| {
        let at = stroke(i).map(|s| usize::from(s.index));
        at.and_then(|i| in_phase.get(i)).is_some_and(|x| *x)
    };
    let at = f32::from(touch.velocity_position(velocity));
    phase::mix(&thresholds[..n], at, joined).map(|(i, share)| {
        stroke(i).map_or((0, 0.0), |s| {
            let level = model.level(note, velocity, s, touch).amplitude_q23 as f32;
            (s.index, share * level / main)
        })
    })
}

impl PianoLayer {
    /// Starts one voice for the firmware voice list `voices` of a note; `false` for an empty list.
    pub(in crate::piano) fn start_hifi_voice(
        &mut self,
        note: u8,
        velocity: u8,
        effective_note: u8,
        gain: f32,
        voices: &[VoiceLevel],
    ) -> bool {
        let Some(sound) = self.sound.clone() else {
            return false;
        };
        let (Some(model), Some(main)) = (sound.firmware_level.as_ref(), voices.last()) else {
            return false;
        };
        let Some(stroke) = sound.strokes.get(usize::from(main.record)) else {
            return false;
        };
        let main_q23 = main.amplitude_q23.max(1) as f32;
        let together: f32 = voices.iter().map(|v| v.amplitude_q23 as f32).sum();
        let both = together / main_q23;

        let key = (effective_note, velocity.clamp(1, 127), self.touch_curve());
        let of = |layer| strokes(model, &sound.in_phase, key, layer, main_q23);
        let open = model.has_damper_stroke(effective_note);
        let release_s = damper::release_s(&sound, self.category, effective_note);
        let mut parts = Parts {
            release_s: release_s.unwrap_or(0.0),
            open,
            ..Parts::default()
        };
        for (record, level) in of(DAMPED).into_iter().filter(|s| s.1 > 0.0) {
            let level = level * both;
            parts.push(u32::from(record), level, if open { 0.0 } else { level });
        }
        if open {
            for (record, level) in of(OPEN).into_iter().filter(|s| s.1 > 0.0) {
                parts.push(u32::from(record), 0.0, level * both);
            }
        }

        let cents = f32::from(sound.tuning_cents[usize::from(effective_note.min(127))])
            + self.master_tune_cents;
        let semitones = f64::from(effective_note) - f64::from(stroke.root_key);
        let step = ((semitones + f64::from(cents) / 100.0) / 12.0).exp2()
            * f64::from(stroke.sample_rate)
            / f64::from(self.sample_rate);
        let level = (main_q23 / 8_388_608.0).min(1.0);
        let amp = match self.dyn_comp {
            1 => level.powf(0.82),
            2 => level.powf(0.68),
            3 => level.powf(0.55),
            _ => level,
        };
        self.start_voice(PianoVoice {
            active: true,
            note,
            last_velocity: velocity,
            amp: (amp * self.una_corda_scale()).clamp(0.0, 1.0),
            env: 1.0,
            gain: gain.clamp(0.0, 1.0),
            stroke_idx: Some(usize::from(main.record)),
            sample_step: step,
            parts,
            ..PianoVoice::default()
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::npno_level::test_image;

    #[test]
    fn the_strokes_carry_their_own_level_law() {
        // Two strengths whose recordings differ by 60 steps (6 dB) of level offset.
        let image = test_image(60, &[(0, 60, 0), (0, 0, 80)], 0);
        let model = NpnoLevel::parse(&image).expect("model");
        let touch = TouchCurve::Medium;
        let velocity = (1..=127)
            .min_by_key(|v| touch.velocity_position(*v).abs_diff(80))
            .expect("velocity");
        let main = model.voices(60, velocity);
        let main = main.last().expect("voice").amplitude_q23 as f32;
        let parts = strokes(&model, &[true, false], (60, velocity, touch), 0, main);
        assert!(parts.iter().all(|p| p.1 > 0.0), "{parts:?}");
        let alone = strokes(&model, &[false, false], (60, velocity, touch), 0, main);
        assert_eq!((alone[0].1, alone[1].1), (1.0, 0.0));
        let sum: f32 = parts.iter().map(|p| p.1).sum();
        assert!(sum > 0.7 && sum < 1.6, "{sum}");
    }
}
