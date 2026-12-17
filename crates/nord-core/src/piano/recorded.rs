//! How a recorded instrument (an SFZ, for example a VST sampled in a DAW) plays: its velocity
//! layers at the level they were recorded at, and its key-up regions as the recorded tail of the
//! note, started at the level the note has when the key goes up and left to fade as recorded.

use super::{LoadedPianoStroke, NpnoSound, PianoLayer};

/// Time over which the start of a tail is measured, as the note's level follower averages
/// (`key_up_level::FOLLOW_S`). ASSUMED: the same window, so both levels compare.
const START_S: f32 = 0.060;

/// Most a tail is lifted to meet the note (12 dB). ASSUMED: a recorded tail starts where its note
/// was when the key went up; more than this would be a tail that starts in silence, lifted into noise.
pub(super) const MAX_TAIL_GAIN: f32 = 4.0;

impl NpnoSound {
    /// Top velocity of the layer that `velocity` plays at `note`: the velocity it was recorded at
    /// (the sampling script records each layer at its top). `None` when no zone holds the key.
    pub(super) fn layer_top(&self, note: u8, velocity: u8) -> Option<u8> {
        let vel = velocity.clamp(1, 127);
        let zone = self.zones.iter().find(|z| {
            !z.trigger_release
                && !z.damper_down
                && (z.key_low..=z.key_high).contains(&note)
                && (z.vel_low..=z.vel_high).contains(&vel)
        })?;
        Some(zone.vel_high)
    }
}

/// Level of the first [`START_S`] of `stroke` in the units of the note's level follower:
/// `|left| + |right|` (twice the sample for a mono stroke), as an RMS.
pub(super) fn start_level(stroke: &LoadedPianoStroke) -> f32 {
    let n = ((START_S * stroke.sample_rate) as usize).min(stroke.pcm.len());
    if n == 0 {
        return 0.0;
    }
    let side = |i: usize| match &stroke.pcm_right {
        Some(r) if i < r.len() => r.get(i).abs(),
        Some(_) => 0.0,
        None => stroke.pcm.get(i).abs(),
    };
    let sum: f32 = (0..n)
        .map(|i| (stroke.pcm.get(i).abs() + side(i)).powi(2))
        .sum();
    (sum / n as f32).sqrt()
}

impl PianoLayer {
    /// `true` when the sound is [`NpnoSound::recorded`].
    pub(super) fn is_recorded(&self) -> bool {
        self.sound.as_ref().is_some_and(|s| s.recorded)
    }

    /// `false` for a recorded sound: it brings its own body (a Rhodes or a pad sampled from a VST is
    /// no grand), so the piano's string resonance, pedal noise and damper model stay out of it.
    pub(super) fn has_piano_body(&self) -> bool {
        !self.is_recorded()
    }

    /// Amplitude of a key of a recorded sound: 1 at the velocity its layer was recorded at, and
    /// below it as the touch curve falls from there (with the dynamic compression), so a soft layer
    /// is not made softer a second time. `None` for other sounds.
    pub(super) fn recorded_amp(&self, note: u8, velocity: u8) -> Option<f32> {
        let sound = self.sound.as_ref().filter(|s| s.recorded)?;
        let top = sound.layer_top(note, velocity)?;
        let amp = |v: u8| {
            let a = self.touch_fallback_amp(v);
            match self.dyn_comp {
                1 => a.powf(0.82),
                2 => a.powf(0.68),
                3 => a.powf(0.55),
                _ => a,
            }
        };
        Some((amp(velocity.min(top)) / amp(top).max(1e-6)).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::wav::tests::wav;
    use std::sync::Arc;

    const FS: f32 = 48_000.0;

    /// Two layers of a held tone, soft (0.1) recorded at 40 and loud (0.6) at 127, each with a
    /// recorded tail after frame 24000 that starts at half its level and fades with a 1 s time
    /// constant until the file ends at 1.5 s.
    fn recorded() -> NpnoSound {
        let take = |a: f64| {
            let frames: Vec<Vec<f64>> = (0..72_000)
                .map(|n| {
                    let env = if n < 24_000 {
                        1.0
                    } else {
                        0.5 * (-(f64::from(n - 24_000)) / 48_000.0).exp()
                    };
                    let v = a * env * (f64::from(n) * 0.05).sin();
                    vec![v, v]
                })
                .collect();
            wav(3, 32, &frames, false)
        };
        let (soft, loud) = (take(0.1), take(0.6));
        let sfz = "<region> sample=soft.wav lovel=1 hivel=40\n\
                   <region> sample=loud.wav lovel=41 hivel=127\n\
                   <region> sample=soft.wav lovel=1 hivel=40 trigger=release offset=24000\n\
                   <region> sample=loud.wav lovel=41 hivel=127 trigger=release offset=24000";
        NpnoSound::from_sfz_str("Rec", sfz, |name| {
            Ok(if name.starts_with("soft") {
                soft.clone()
            } else {
                loud.clone()
            })
        })
        .expect("SFZ")
    }

    fn piano(hifi: bool) -> PianoLayer {
        // String resonance and pedal noise stay on, as on a LIVE channel: they must not touch it.
        let mut p = PianoLayer::new(FS);
        p.set_hifi(hifi);
        p.set_sound(Some(Arc::new(recorded())));
        p
    }

    fn rms(p: &mut PianoLayer, seconds: f32) -> f32 {
        let n = (seconds * FS) as usize;
        let sum: f32 = (0..n).map(|_| p.render_frame()[0].powi(2)).sum();
        (sum / n as f32).sqrt()
    }

    #[test]
    fn a_layer_plays_at_its_recorded_level_at_its_velocity() {
        for hifi in [false, true] {
            let level = |velocity: u8| {
                let mut p = piano(hifi);
                p.note_on(60, velocity);
                rms(&mut p, 0.2)
            };
            let (soft, loud) = (level(40), level(127));
            let ratio = soft / loud;
            // Recorded 0.1 against 0.6: the soft layer is not lowered again.
            assert!((ratio - 1.0 / 6.0).abs() < 0.02, "hifi {hifi}: {ratio}");
            // Below its recorded velocity a layer gets softer, never louder.
            let under = level(20) / soft;
            assert!((0.2..1.0).contains(&under), "hifi {hifi}: {under}");
        }
    }

    #[test]
    fn the_key_up_plays_the_recorded_tail_from_the_level_of_the_note() {
        for hifi in [false, true] {
            let mut p = piano(hifi);
            p.note_on(60, 127);
            let held = rms(&mut p, 0.25);
            p.note_off(60);
            // Once the note itself has gone (80 ms fall), the tail sounds at about the level the
            // note had: its file level is half of the held part, it starts back at the held level.
            rms(&mut p, 0.25);
            let tail = rms(&mut p, 0.05);
            assert!(
                (0.55..1.1).contains(&(tail / held)),
                "hifi {hifi}: held {held} tail {tail}"
            );
            // It fades as recorded (1 s), not in the 1.15 s fall of a piano's key-up sample on top.
            rms(&mut p, 0.45);
            let later = rms(&mut p, 0.05);
            let fade = later / tail;
            assert!((0.55..0.7).contains(&fade), "hifi {hifi}: {fade}");
            rms(&mut p, 1.0);
            assert!(rms(&mut p, 0.05) < held * 1e-3, "hifi {hifi}: it ends");
        }
    }

    #[test]
    fn the_pedal_adds_no_piano_body_to_a_recorded_sound() {
        for hifi in [false, true] {
            let play = |body: bool| {
                let mut p = piano(hifi);
                p.string_resonance_enabled = body;
                p.pedal_noise_enabled = body;
                p.set_damper_pedal(true, 127);
                p.note_on(60, 100);
                p.note_on(64, 90);
                let out: Vec<[f32; 2]> = (0..9_600).map(|_| p.render_frame()).collect();
                p.set_damper_pedal(false, 127);
                out.into_iter()
                    .chain((0..9_600).map(|_| p.render_frame()))
                    .flat_map(|f| f.map(f32::to_bits))
                    .collect::<Vec<_>>()
            };
            assert_eq!(play(true), play(false), "hifi {hifi}");
        }
    }

    #[test]
    fn the_start_level_is_in_the_follower_units() {
        let s = recorded();
        let main = start_level(&s.strokes[0]);
        // A sine of 0.1 on both sides: |l| + |r| = 0.2 |sin|, RMS 0.2 / sqrt 2.
        assert!((main - 0.2 / 2f32.sqrt()).abs() < 0.01, "{main}");
        assert_eq!(s.layer_top(60, 30), Some(40));
        assert_eq!(s.layer_top(60, 90), Some(127));
    }
}
