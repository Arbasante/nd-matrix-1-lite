//! Which piano voice a note-on recycles when the pool is full, and how the recycled voice ends.
//!
//! Spec: `docs/specs/piano-engine.md` section 8. A held sample voice keeps `env = 1.0` (the decay
//! is in the sample), so the envelope alone ranks every held note equal. The first slot then won
//! every time: each new note cut the note struck just before it.

use super::{PianoLayer, PianoVoice};

impl PianoLayer {
    /// Puts `voice` in a free slot, or in the slot of [`Self::allocate_voice_slot`] when none is
    /// free; the voice that loses its slot fades out (`StealFade`). Allocation free.
    pub(super) fn start_voice(&mut self, mut voice: PianoVoice) {
        if self.hifi_on() && voice.parts.is_empty() {
            // A key without a recording stays silent: that engine has no synthetic piano.
            let Some(stroke) = voice.stroke_idx else {
                return;
            };
            voice.parts = super::hifi::Parts::single(stroke);
        }
        let slot = self.allocate_voice_slot();
        let old = &self.voices[slot];
        if old.active {
            self.steal_fade.push(old.last_out);
        }
        self.voice_serial += 1;
        self.voices[slot] = PianoVoice {
            serial: self.voice_serial,
            shed: false,
            loud: f32::INFINITY,
            ..voice
        };
    }

    /// Ends every voice within a few milliseconds, for a change of sound without a click.
    pub(crate) fn fade_voices(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            self.steal_fade.push(v.last_out);
            v.active = false;
        }
    }

    /// `true` when the layer has no sound and nothing of the last one fades.
    pub(crate) fn is_idle(&self) -> bool {
        self.sound.is_none() && !self.steal_fade.is_active()
    }

    /// The first free slot, else the voice to recycle: lowest score (released voices first), then
    /// a voice only the pedal holds before one under a finger, then the oldest note.
    /// ASSUMED: the two tie breaks; the firmware's choice with every voice busy is not decoded.
    pub(super) fn allocate_voice_slot(&self) -> usize {
        if let Some(free) = self.voices.iter().position(|v| !v.active) {
            return free;
        }
        let rank = |v: &PianoVoice| (steal_score(v), !v.sustained, v.serial);
        let mut best = 0;
        for i in 1..self.voices.len() {
            if rank(&self.voices[i]) < rank(&self.voices[best]) {
                best = i;
            }
        }
        best
    }
}

/// Envelope level of a sounding voice, weighted so that released notes go before held ones.
fn steal_score(v: &PianoVoice) -> f32 {
    let base = if v.slew.is_active() {
        v.env * v.slew.steal_level()
    } else {
        v.env
    };
    let score = if v.releasing { base * 0.1 } else { base };
    if v.is_release_sample {
        score * 0.05
    } else {
        score
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NpnoSound, MAX_PIANO_VOICES};
    use super::*;
    use std::sync::Arc;

    /// A layer whose pool is full of held notes 20, 21, ... on a looped (endless) stroke.
    fn full_layer() -> PianoLayer {
        let pcm: Vec<f32> = (0..4800)
            .map(|n| (n as f32 * 0.02618).sin() * 0.2)
            .collect();
        let mut snd = NpnoSound::new_synthetic("loop", 60, &pcm, 48_000.0);
        snd.strokes[0].loop_start = Some(0);
        snd.strokes[0].loop_end = Some(4800);
        let mut piano = PianoLayer::new(48_000.0);
        piano.set_sound(Some(Arc::new(snd)));
        for note in 0..MAX_PIANO_VOICES as u8 {
            piano.note_on(20 + note, 90);
            piano.render_frame();
        }
        assert_eq!(piano.active_voice_count(), MAX_PIANO_VOICES);
        piano
    }

    fn sounds(piano: &PianoLayer, note: u8) -> bool {
        piano.voices.iter().any(|v| v.active && v.note == note)
    }

    #[test]
    fn a_full_pool_recycles_the_oldest_notes_and_keeps_the_newest() {
        let mut piano = full_layer();
        for note in 100..104 {
            piano.note_on(note, 90);
        }
        for note in 100..104 {
            assert!(sounds(&piano, note), "new note {note} was cut");
        }
        for note in 20..24 {
            assert!(!sounds(&piano, note), "oldest note {note} should go first");
        }
        assert!(sounds(&piano, 24));
    }

    #[test]
    fn a_pedal_held_note_goes_before_an_older_note_under_a_finger() {
        let mut piano = full_layer();
        piano.set_damper_pedal(true, 64);
        piano.note_off(40);
        piano.note_on(100, 90);
        assert!(!sounds(&piano, 40));
        assert!(sounds(&piano, 20) && sounds(&piano, 100));
    }

    /// The frame after a steal must not jump by the level of the voice that went away.
    #[test]
    fn stealing_a_sounding_voice_does_not_step_the_output() {
        let mut piano = full_layer();
        piano.string_resonance_enabled = false;
        // Only the voice to be stolen is audible, caught near its peak.
        for v in piano.voices.iter_mut().filter(|v| v.note != 20) {
            v.amp = 0.0;
        }
        let mut prev = piano.render_frame()[0];
        for _ in 0..4800 {
            let now = piano.render_frame()[0];
            let at_peak = now.abs() > 0.05 && now.abs() < prev.abs();
            prev = now;
            if at_peak {
                break;
            }
        }
        assert!(prev.abs() > 0.05, "{prev}");
        piano.note_on(100, 1);
        assert!(!sounds(&piano, 20));
        for _ in 0..2400 {
            let now = piano.render_frame()[0];
            assert!((now - prev).abs() < 0.2 * 0.05, "step {prev} to {now}");
            prev = now;
        }
        assert!(!piano.steal_fade.is_active());
    }
}
