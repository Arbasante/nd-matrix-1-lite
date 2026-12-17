//! Release time the player sets: how long a note rings on after its key (or pedal) is lifted
//! (D310). At zero the dampers fall as before and the render is bit-identical.
//!
//! A longer time works like a sustain pedal that lifts by itself: the released note keeps sounding
//! and fades with the chosen time constant. It never shortens the engine's own release.

use super::{PianoLayer, PianoVoice};

/// Engine release time constants in seconds (normal, soft release). ASSUMED: inherited from the
/// envelope in `render_frame`.
const NORMAL_S: f32 = 0.080;
const SOFT_S: f32 = 0.180;
/// Longest time constant. ASSUMED: -60 dB after 7 tau = 69 s, longer than any piano string rings.
const MAX_S: f32 = 10.0;

impl PianoVoice {
    /// Time constant of the release the engine gives this voice by itself.
    fn own_release_s(&self) -> f32 {
        if self.soft_release {
            SOFT_S
        } else {
            NORMAL_S
        }
    }

    /// `true` while the player's release time keeps this released voice ringing.
    #[inline]
    pub(super) fn rings_on(&self, tail_s: f32) -> bool {
        self.releasing && !self.struck_again && tail_s > self.own_release_s()
    }
}

impl PianoLayer {
    /// Sets the time constant of released notes in seconds; 0 leaves the engine's own release.
    /// Notes already fading follow at once.
    pub fn set_release_tail(&mut self, seconds: f32) {
        self.release_tail_s = if seconds.is_finite() {
            seconds.clamp(0.0, MAX_S)
        } else {
            0.0
        };
    }

    /// Share of the key-up sample that is left: it is the sound of a damper stopping the string, so
    /// it goes away as the string is stopped less.
    pub(super) fn key_up_share(&self) -> f32 {
        let own = if self.soft_release { SOFT_S } else { NORMAL_S };
        (own / self.release_tail_s.max(own)).min(1.0)
    }

    /// A new strike takes over from ringing tails of the same key, which would otherwise pile up.
    pub(super) fn end_tails(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.releasing && !v.is_release_sample && v.note == note {
                v.struck_again = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano::MAX_PIANO_VOICES;

    const FS: f32 = 48_000.0;

    fn piano(tail_s: f32) -> PianoLayer {
        let mut p = PianoLayer::new(FS);
        p.string_resonance_enabled = false;
        p.set_release_tail(tail_s);
        p
    }

    fn rms(p: &mut PianoLayer, seconds: f32) -> f32 {
        let n = (seconds * FS) as usize;
        let sum: f32 = (0..n).map(|_| p.render_frame()[0].powi(2)).sum();
        (sum / n as f32).sqrt()
    }

    /// Level 0.5 s after the key-up of a short note, against the same note still held.
    fn left_after_half_a_second(tail_s: f32) -> f32 {
        let level = |lift: bool| {
            let mut p = piano(tail_s);
            p.note_on(60, 100);
            rms(&mut p, 0.25);
            if lift {
                p.note_off(60);
            }
            rms(&mut p, 0.5);
            rms(&mut p, 0.05)
        };
        level(true) / level(false)
    }

    #[test]
    fn the_released_note_fades_with_the_chosen_time() {
        assert!(left_after_half_a_second(0.0) < 0.01);
        for tail_s in [0.3f32, 1.0, 4.0] {
            let (got, want) = (left_after_half_a_second(tail_s), (-0.525 / tail_s).exp());
            assert!((got / want - 1.0).abs() < 0.1, "{tail_s} s: {got}, {want}");
        }
    }
    #[test]
    fn zero_is_bit_identical_and_never_shortens_the_engine_release() {
        let render = |tail_s: Option<f32>| {
            let mut p = PianoLayer::new(FS);
            if let Some(s) = tail_s {
                p.set_release_tail(s);
            }
            p.note_on(60, 100);
            (0..4800).for_each(|_| {
                p.render_frame();
            });
            p.note_off(60);
            let out: Vec<u32> = (0..9600).map(|_| p.render_frame()[0].to_bits()).collect();
            out
        };
        let plain = render(None);
        assert!(plain == render(Some(0.0)) && plain == render(Some(0.05)));
        assert!(plain == render(Some(f32::NAN)));
        assert!(plain != render(Some(1.0)));
    }

    #[test]
    fn turning_the_time_down_ends_a_ringing_note() {
        let mut p = piano(8.0);
        p.note_on(60, 100);
        p.note_off(60);
        let ringing = rms(&mut p, 0.5);
        p.set_release_tail(0.0);
        rms(&mut p, 1.0);
        assert!(ringing > 1e-3);
        assert_eq!(p.active_voice_count(), 0);
    }

    #[test]
    fn repeating_a_key_does_not_pile_up_tails() {
        let mut p = piano(8.0);
        for _ in 0..20 {
            p.note_on(60, 100);
            rms(&mut p, 0.1);
            p.note_off(60);
            rms(&mut p, 0.1);
        }
        let voices = p.active_voice_count();
        assert!(voices < MAX_PIANO_VOICES / 4, "{voices} voices");
    }

    #[test]
    fn the_key_up_sample_leaves_as_the_release_gets_longer() {
        assert_eq!(piano(0.0).key_up_share(), 1.0);
        assert!((piano(0.8).key_up_share() - 0.1).abs() < 1e-6);
        assert!(piano(99.0).key_up_share() < 0.01);
    }
}
