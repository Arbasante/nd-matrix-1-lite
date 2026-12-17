//! Which synth voice a note-on recycles when all [`MAX_SYNTH_VOICES`] sound.
//!
//! Spec: `docs/specs/synth-engine.md`. The lowest amplitude envelope used to win, but a voice just
//! struck starts at 0.01: in a chord past the limit every new note took the slot of the one before
//! it. Held voices are therefore ranked by age. The recycled voice fades out (`StealFade`).

use super::*;

impl SynthLayer {
    /// Slot for a new polyphonic voice: the first free one, else the quietest released voice, else
    /// the oldest held one. The voice that loses its slot is handed to the fade.
    /// ASSUMED: no firmware evidence for the rule (bean `ns4-jlyy`, G21).
    pub(super) fn take_voice_slot(&mut self) -> usize {
        if let Some(free) = self.voices.iter().position(|v| !v.active) {
            return free;
        }
        let rank = |v: &SynthVoice| (v.gate, if v.gate { 0.0 } else { v.amp_env }, v.serial);
        let mut best = 0;
        for i in 1..self.voices.len() {
            if rank(&self.voices[i]) < rank(&self.voices[best]) {
                best = i;
            }
        }
        self.steal_fade.push(self.voices[best].last_out);
        best
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::*;
    use super::*;

    fn sounds(s: &SynthLayer, note: u8) -> bool {
        s.voices.iter().any(|v| v.active && v.note == note)
    }

    /// Sixteen held notes 40..56, all past their attack.
    fn full_layer() -> SynthLayer {
        let mut s = SynthLayer::new(48_000.0);
        for i in 0..MAX_SYNTH_VOICES as u8 {
            s.note_on(40 + i, 100);
        }
        render_n(&mut s, 4800);
        assert!(s.voices.iter().all(|v| v.active));
        s
    }

    #[test]
    fn a_chord_past_the_limit_keeps_its_own_notes_and_drops_the_oldest() {
        let mut s = full_layer();
        for note in 80..84 {
            s.note_on(note, 100);
        }
        assert!((80..84).all(|n| sounds(&s, n)), "a new note was cut");
        assert!(
            (40..44).all(|n| !sounds(&s, n)),
            "the oldest notes go first"
        );
    }

    #[test]
    fn a_released_voice_goes_before_any_held_one() {
        let mut s = full_layer();
        s.release_sec = 2.0;
        s.note_off(50);
        render_n(&mut s, 8);
        s.note_on(80, 100);
        assert!(!sounds(&s, 50) && sounds(&s, 40) && sounds(&s, 80));
    }

    /// The stolen voice's last output is carried on by the fade, then the fade ends.
    #[test]
    fn the_stolen_voice_fades_out() {
        let mut s = full_layer();
        while s.voices[0].last_out[0].abs() < 1e-3 {
            s.render_frame();
        }
        let last = s.voices[0].last_out;
        s.note_on(80, 100);
        assert_eq!(s.steal_fade.tick(), last);
        render_n(&mut s, 4800);
        assert!(!s.steal_fade.is_active());
    }
}
