//! The voice limit of the rack: at most a cap of voices kept over every channel, the quietest
//! faded out first (`piano/voice_shed.rs`). The audio thread sets the cap from its load
//! ([`super::governor::VoiceGovernor`]); without one nothing changes, bit for bit.

use super::PianoRack;

/// Most voices faded out in one block or frame. ASSUMED: 8, a chord's worth: the cap is reached
/// within a few blocks (3000 voices a second at 128 frames), and the sound thins out smoothly
/// rather than at one stroke.
const MAX_SHEDS: usize = 8;

impl PianoRack {
    /// Sets the most voices the rack keeps; `None` keeps every voice.
    pub fn set_voice_cap(&mut self, cap: Option<usize>) {
        self.voice_cap = cap;
    }

    /// The cap of [`Self::set_voice_cap`].
    pub fn voice_cap(&self) -> Option<usize> {
        self.voice_cap
    }

    /// Voices that sound and are not fading out for the limit, on all channels.
    pub fn kept_voice_count(&self) -> usize {
        let layers = self.channels.iter().flat_map(|c| &c.layers);
        layers.map(|l| l.kept_voice_count()).sum()
    }

    /// Fades out the quietest voices of all channels while more than the cap are kept, at most
    /// [`MAX_SHEDS`] at a time. Allocation free.
    pub(super) fn keep_to_cap(&mut self) {
        let Some(cap) = self.voice_cap else {
            return;
        };
        let mut kept = self.kept_voice_count();
        for _ in 0..MAX_SHEDS {
            if kept <= cap {
                return;
            }
            let layers = self.channels.iter_mut().flat_map(|c| c.layers.iter_mut());
            let quietest = layers
                .filter_map(|l| l.quietest_voice().map(|(k, rank)| (l, k, rank)))
                .min_by(|a, b| a.2.cmp(&b.2));
            let Some((layer, k, _)) = quietest else {
                return;
            };
            layer.shed_voice(k);
            kept -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{engine_with, level, note};
    use super::*;

    fn rack(e: &mut crate::engine::Stage4Engine) -> &mut PianoRack {
        e.piano_rack_mut().expect("rack")
    }

    #[test]
    fn the_cap_thins_the_rack_a_few_at_a_time_and_none_keeps_all() {
        let mut e = engine_with(2, true);
        for n in [48, 52, 55, 60, 64, 67] {
            note(&mut e, n, true);
        }
        level(&mut e, 256);
        let all = rack(&mut e).kept_voice_count();
        assert_eq!(all, 12, "six keys on two channels");
        rack(&mut e).keep_to_cap();
        assert_eq!(rack(&mut e).kept_voice_count(), all, "no cap, no change");
        rack(&mut e).set_voice_cap(Some(all - 3));
        rack(&mut e).keep_to_cap();
        assert_eq!(rack(&mut e).kept_voice_count(), all - 3);
        assert_eq!(rack(&mut e).voice_cap(), Some(all - 3));
        rack(&mut e).set_voice_cap(Some(0));
        rack(&mut e).keep_to_cap();
        assert_eq!(rack(&mut e).kept_voice_count(), all - 3 - MAX_SHEDS);
    }

    #[test]
    fn faded_voices_end_within_tens_of_milliseconds_without_a_step() {
        let mut e = engine_with(1, true);
        for n in [48, 55, 60] {
            note(&mut e, n, true);
        }
        let before = level(&mut e, 480)[0];
        rack(&mut e).set_voice_cap(Some(0));
        let mut last = e.render_frame();
        let mut biggest = 0.0f32;
        for _ in 0..2400 {
            let f = e.render_frame();
            biggest = biggest.max((f[0] - last[0]).abs());
            last = f;
        }
        assert_eq!(rack(&mut e).active_voice_count(), 0, "gone after 50 ms");
        assert!(biggest < 0.1, "no click: largest step {biggest}");
        let after = level(&mut e, 480)[0];
        assert!(
            after < before * 0.05,
            "only the effects' tail stays: {after} of {before}"
        );
    }
}
