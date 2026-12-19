//! The voice limit under load: which voice of a layer fades out first, and how it fades.
//!
//! Measurements: `docs/research/linux-release-profile.md`, "Voice limit under load". When the audio
//! thread runs short of time, the rack ([`crate::engine::PianoRack::set_voice_cap`]) asks its
//! layers for their quietest voices and fades them out. Notes already released go first, then notes
//! only a pedal holds, and notes under a finger last; within each, the softest of the last block. A
//! layer of the high-fidelity engine lets its voice fall over [`SHED_S`]; the other engines hand it
//! to the steal fade at once. Without a cap nothing here runs, and every voice renders as before,
//! bit for bit.

use super::{PianoLayer, PianoVoice};
use std::cmp::Ordering;

/// Time constant of a voice faded out by the limit, in seconds. ASSUMED: 4 ms falls by 80 dB
/// (the engine's silence) in 37 ms: short enough to free the time quickly, long enough to be no
/// click, the same order as the 3 ms steal fade (`steal_fade.rs`).
pub(crate) const SHED_S: f32 = 0.004;

/// Order in which voices fade out: smaller first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShedRank {
    /// 0 released, 1 held by a pedal only, 2 under a finger.
    tier: u8,
    /// Loudest output of the last block (`f32::INFINITY` before its first block).
    loud: f32,
}

impl ShedRank {
    fn of(v: &PianoVoice) -> Self {
        let tier = if v.releasing || v.is_release_sample {
            0
        } else if v.sustained || v.sostenuto_held {
            1
        } else {
            2
        };
        Self { tier, loud: v.loud }
    }

    /// Total order: tier, then loudness.
    pub fn cmp(&self, other: &Self) -> Ordering {
        self.tier
            .cmp(&other.tier)
            .then(self.loud.total_cmp(&other.loud))
    }
}

impl PianoLayer {
    /// Voices that sound and are not fading out for the limit.
    pub(crate) fn kept_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active && !v.shed).count()
    }

    /// The voice to fade out first and its rank; `None` when no voice is kept. Ties go to the
    /// oldest note.
    pub(crate) fn quietest_voice(&self) -> Option<(usize, ShedRank)> {
        let kept = self.voices.iter().enumerate();
        let kept = kept.filter(|(_, v)| v.active && !v.shed);
        kept.map(|(k, v)| (k, ShedRank::of(v), v.serial))
            .min_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)))
            .map(|(k, rank, _)| (k, rank))
    }

    /// Fades out voice `k` (see the module docs). Allocation free.
    pub(crate) fn shed_voice(&mut self, k: usize) {
        let hifi = self.hifi_on();
        let Some(v) = self.voices.get_mut(k).filter(|v| v.active) else {
            return;
        };
        if hifi {
            v.shed = true;
        } else {
            self.steal_fade.push(v.last_out);
            v.active = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(serial: u64, loud: f32) -> PianoVoice {
        PianoVoice {
            active: true,
            serial,
            loud,
            ..PianoVoice::default()
        }
    }

    #[test]
    fn released_go_before_pedalled_and_pedalled_before_held() {
        let mut layer = PianoLayer::new(48_000.0);
        layer.voices[0] = voice(1, 0.01);
        layer.voices[1] = PianoVoice {
            sustained: true,
            ..voice(2, 0.5)
        };
        layer.voices[2] = PianoVoice {
            releasing: true,
            ..voice(3, 0.9)
        };
        assert_eq!(layer.quietest_voice().map(|q| q.0), Some(2));
        layer.shed_voice(2);
        assert_eq!(layer.quietest_voice().map(|q| q.0), Some(1));
        layer.shed_voice(1);
        assert_eq!(layer.quietest_voice().map(|q| q.0), Some(0));
    }

    #[test]
    fn the_softest_goes_first_and_a_new_note_last() {
        let mut layer = PianoLayer::new(48_000.0);
        layer.voices[0] = voice(1, f32::INFINITY);
        layer.voices[1] = voice(2, 0.3);
        layer.voices[2] = voice(3, 0.1);
        layer.voices[3] = voice(4, 0.1);
        assert_eq!(
            layer.quietest_voice().map(|q| q.0),
            Some(2),
            "older of two ties"
        );
        assert_eq!(layer.kept_voice_count(), 4);
    }

    #[test]
    fn a_shed_voice_is_no_longer_kept_and_ends_without_the_hifi_engine_at_once() {
        let mut layer = PianoLayer::new(48_000.0);
        layer.voices[5] = PianoVoice {
            last_out: [0.2, 0.2],
            ..voice(1, 0.4)
        };
        layer.shed_voice(5);
        assert!(
            !layer.voices[5].active,
            "the default engine hands it to the steal fade"
        );
        assert!(layer.steal_fade.is_active());
        assert_eq!(layer.kept_voice_count(), 0);
        assert_eq!(layer.quietest_voice(), None);
        layer.shed_voice(5);
        layer.shed_voice(MAX + 1);
    }

    const MAX: usize = super::super::MAX_PIANO_VOICES;

    #[test]
    fn a_shed_voice_falls_with_its_own_time() {
        let fs = 48_000.0;
        let v = PianoVoice {
            shed: true,
            sustained: true,
            ..voice(1, 1.0)
        };
        let seconds = -1.0 / (v.fall(2.0, fs).ln() * fs);
        assert!((seconds - SHED_S).abs() < SHED_S * 0.02, "{seconds}");
    }
}
