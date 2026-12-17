//! Level of the key-up (damper) sample against a note that has already decayed (D307).
//!
//! The key-up stroke was recorded right after a strike. Played at the strike level under a note
//! held for seconds it is far louder than what is left of the note: Velvet Grand, note 60, 8 s:
//! the sound rose 27 dB at the key-up. Each note voice therefore follows its own power, and its
//! key-up sample starts lower by the part of the level the note has lost.
//!
//! ASSUMED: the proportional law. The firmware run that gives the key-up record
//! (`docs/research/piano-release-voice.md`) lifts the key after 0.5 s only, so it does not show
//! what the hardware does after a long hold. The opt-in firmware paths keep their record gain.

use super::{PianoLayer, PianoVoice};

/// Averaging time of the follower. ASSUMED: longer than the period of the lowest key (27.5 Hz,
/// 36 ms), short against the decay of any note.
const FOLLOW_S: f32 = 0.060;

/// Power of a voice's signal: now, and the most it ever was. Allocation free.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct LevelFollower {
    power: f32,
    peak: f32,
}

impl LevelFollower {
    /// Smoothing coefficient of [`Self::tick`] at a sample rate.
    pub(super) fn coefficient(sample_rate: f32) -> f32 {
        (1.0 / (FOLLOW_S * sample_rate)).min(1.0)
    }

    #[inline]
    pub(super) fn tick(&mut self, signal: f32, coefficient: f32) {
        self.power += coefficient * (signal * signal - self.power);
        self.peak = self.peak.max(self.power);
    }

    /// Level now, as the RMS of the followed signal.
    pub(super) fn level(&self) -> f32 {
        self.power.sqrt()
    }

    /// Level now against the loudest level, `0..=1`; 1 before any signal.
    pub(super) fn remaining(&self) -> f32 {
        if self.peak > 0.0 {
            (self.power / self.peak).clamp(0.0, 1.0).sqrt()
        } else {
            1.0
        }
    }
}

impl PianoLayer {
    /// `true` when key-up samples follow the decay of their note (the engine's own key-up).
    pub(super) fn key_up_follows_note(&self) -> bool {
        !self.firmware_key_up && !self.firmware_slew
    }
}

impl PianoVoice {
    /// Gain of this note's key-up sample. For a recorded sound it is the note's gain times its level
    /// now; the key-up divides it by the level its tail starts at (`recorded.rs`).
    pub(super) fn key_up_gain(&self, follow: bool, recorded: bool) -> f32 {
        if recorded {
            self.gain * self.follower.level()
        } else if follow {
            self.gain * self.follower.remaining()
        } else {
            self.gain
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::NpnoSound;
    use super::*;
    use std::sync::Arc;

    /// A note that falls 60 dB in 3 s, with a key-up sample at its strike level.
    fn key_up_piano() -> PianoLayer {
        let sfz = "<group> lokey=c4 hikey=b4 pitch_keycenter=60
<region> sample=n.wav
<region> sample=r.wav trigger=release
";
        let wav = |decay_per_s: f32| {
            let mut wav = super::super::tests::build_test_wav_i16(48_000, 261.63, 192_000);
            for (n, s) in wav[44..].chunks_mut(2).enumerate() {
                let x = f32::from(i16::from_le_bytes([s[0], s[1]]));
                let y = x * (-decay_per_s * n as f32 / 48_000.0).exp();
                s.copy_from_slice(&(y as i16).to_le_bytes());
            }
            wav
        };
        let sound = NpnoSound::from_sfz_str("Key Up", sfz, |name| {
            Ok(wav(if name == "n.wav" { 2.3 } else { 8.0 }))
        });
        let mut piano = PianoLayer::new(48_000.0);
        piano.string_resonance_enabled = false;
        // A piano with a damper key-up sample, not a recorded instrument (`recorded.rs`).
        let sound = NpnoSound {
            recorded: false,
            ..sound.expect("SFZ parses")
        };
        piano.set_sound(Some(Arc::new(sound)));
        piano
    }

    /// The fixture's note and key-up sample are the same sine: in phase they add to 1 + 0.30.
    const COHERENT: f32 = 1.3;

    fn rms(piano: &mut PianoLayer, frames: usize) -> f32 {
        let sum: f32 = (0..frames).map(|_| piano.render_frame()[0].powi(2)).sum();
        (sum / frames as f32).sqrt()
    }

    /// Level of the 100 ms after the key-up against the 50 ms before it, worst 20 ms window.
    fn rise_at_key_up(piano: &mut PianoLayer, hold: usize, lift: impl Fn(&mut PianoLayer)) -> f32 {
        for _ in 0..hold - 2400 {
            piano.render_frame();
        }
        let before = rms(piano, 2400);
        lift(piano);
        let after = (0..5).map(|_| rms(piano, 960)).fold(0.0, f32::max);
        after / before
    }

    #[test]
    fn a_long_held_note_does_not_swell_at_the_key_up() {
        let mut piano = key_up_piano();
        piano.note_on(60, 100);
        let rise = rise_at_key_up(&mut piano, 144_000, |p| p.note_off(60));
        assert!(rise < COHERENT, "key-up is {rise} times the decayed note");
    }

    #[test]
    fn a_pedal_held_note_does_not_swell_at_the_pedal_lift() {
        for sostenuto in [false, true] {
            let mut piano = key_up_piano();
            piano.pedal_noise_enabled = false;
            piano.note_on(60, 100);
            let pedal = move |p: &mut PianoLayer, down| {
                if sostenuto {
                    p.set_sostenuto_pedal(down, 100);
                } else {
                    p.set_damper_pedal(down, 100);
                }
            };
            pedal(&mut piano, true);
            piano.note_off(60);
            let rise = rise_at_key_up(&mut piano, 144_000, |p| pedal(p, false));
            assert!(
                rise < COHERENT,
                "sostenuto {sostenuto}: {rise} times the note"
            );
        }
    }

    #[test]
    fn a_short_note_keeps_its_key_up_sample() {
        let mut piano = key_up_piano();
        piano.note_on(60, 100);
        for _ in 0..960 {
            piano.render_frame();
        }
        piano.note_off(60);
        let key_up = piano.voices.iter().find(|v| v.is_release_sample);
        let gain = key_up.expect("key-up voice").gain;
        assert!(gain > 0.95, "gain {gain}");
    }

    #[test]
    fn the_firmware_key_up_keeps_its_record_gain() {
        let mut piano = key_up_piano();
        piano.firmware_key_up = true;
        piano.note_on(60, 100);
        for _ in 0..144_000 {
            piano.render_frame();
        }
        piano.note_off(60);
        let key_up = piano.voices.iter().find(|v| v.is_release_sample);
        assert_eq!(key_up.expect("key-up voice").gain, 1.0);
    }

    #[test]
    fn the_follower_reads_the_lost_level() {
        let k = LevelFollower::coefficient(48_000.0);
        let mut f = LevelFollower::default();
        assert_eq!(f.remaining(), 1.0);
        (0..48_000).for_each(|_| f.tick(0.5, k));
        assert_eq!(f.remaining(), 1.0);
        (0..48_000).for_each(|_| f.tick(0.05, k));
        assert!((f.remaining() - 0.1).abs() < 1e-3, "{}", f.remaining());
    }
}
