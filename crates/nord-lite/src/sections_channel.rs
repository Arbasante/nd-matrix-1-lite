//! The synth on a LIVE channel (D324): one channel at a time holds it, and the strip of that channel
//! is the synth's fader, mute, solo and pan. The SYNTH tab edits that synth.

use super::Sections;
use crate::loader::CHANNELS;
use crate::patches::PatchKind;
use crate::slots::Slots;
use crate::synth::SynthState;
use nord_core::engine::RACK_LEVEL;
use nord_gui::audio::AudioHandle;

/// Synth volume of a channel fader at `level`: the fader's home, [`RACK_LEVEL`], is the synth's
/// own fader at the top. ASSUMED: keeps a synth as loud as it was in its own column (D324).
pub fn volume_of(level: f32) -> f32 {
    let level = if level.is_finite() { level } else { 0.0 };
    level.max(0.0) / RACK_LEVEL
}

impl Sections {
    /// The synth has something to play: a preset, a program, a sample, or a blank one switched on.
    pub fn synth_present(&self) -> bool {
        let s = &self.synth.state;
        s.on || s.patch.is_some()
    }

    /// The synth plays `state`, a sound with its edits from a bank (D325); its samples load as
    /// [`Sections::poll`] finds them missing.
    pub fn set_synth(&mut self, state: SynthState, audio: &AudioHandle) {
        if self
            .coming
            .as_ref()
            .is_some_and(|c| c.kind != PatchKind::Organ)
        {
            self.loader.cancel();
            self.coming = None;
            // What was asked for is no longer on its way.
            self.asked = Default::default();
        }
        self.synth.state = state;
        self.synth.refresh();
        self.synth.resend(audio);
        self.sync(audio);
    }

    /// The channel the piano of a program goes to: the one of its synth, else `hand`, which then
    /// holds the synth too (D324).
    pub fn program_channel(&mut self, hand: usize) -> usize {
        let channel = self.synth_at.unwrap_or(hand).min(CHANNELS - 1);
        self.synth_to(channel);
        channel
    }

    /// The synth goes to `channel` and leaves the one it was on.
    pub fn synth_to(&mut self, channel: usize) {
        self.synth_at = Some(channel.min(CHANNELS - 1));
    }

    /// Per frame: a synth without a channel gets the first empty one (else `hand`), and the strip
    /// of its channel drives it. Without a sound the synth holds no channel.
    pub fn follow_channel(&mut self, slots: &mut Slots, hand: usize, audio: &AudioHandle) {
        // A synth or program on its way keeps the channel it was chosen for.
        let coming = self
            .coming
            .as_ref()
            .is_some_and(|c| c.kind != PatchKind::Organ);
        if !self.synth_present() && !coming {
            self.synth_at = None;
        } else if self.synth_at.is_none() {
            let free = (0..CHANNELS).find(|i| slots.slots[*i].current().is_none());
            self.synth_at = Some(free.unwrap_or(hand.min(CHANNELS - 1)));
        }
        let Some(at) = self.synth_at else {
            self.synth_mute = false;
            self.seen_solo = self.synth.solo;
            return;
        };
        let mut strip = slots.slots[at].strip;
        // The solo of the SYNTH tab and the S of the channel are one switch.
        if self.synth.solo != self.seen_solo {
            strip.solo = self.synth.solo;
            slots.set_strip(at, strip, audio);
        }
        (self.synth.solo, self.seen_solo) = (strip.solo, strip.solo);
        self.synth_mute = strip.muted();
        let volume = volume_of(strip.level);
        if volume != self.synth.state.volume {
            let before = self.synth.state.clone();
            self.synth.state.volume = volume;
            self.synth.send_changes(&before, audio);
        }
        self.synth.set_channel_pan(strip.pan, audio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::Saved;
    use crate::strip::Strip;
    use nord_core::render_opts::FirmwareOptions;

    fn with_synth() -> Sections {
        let mut s = Sections::new(&Saved::default());
        s.synth.state.on = true;
        s
    }

    #[test]
    fn a_synth_takes_the_first_empty_channel_and_none_without_a_sound() {
        let audio = AudioHandle::new().0;
        let mut slots = Slots::new(FirmwareOptions::default());
        let mut s = Sections::new(&Saved::default());
        s.follow_channel(&mut slots, 3, &audio);
        assert_eq!(s.synth_at, None);
        s.synth.state.on = true;
        s.follow_channel(&mut slots, 3, &audio);
        assert_eq!(s.synth_at, Some(0), "every channel is empty");
        s.synth_to(5);
        s.follow_channel(&mut slots, 3, &audio);
        assert_eq!(s.synth_at, Some(5), "it moved");
        s.synth.state.on = false;
        s.follow_channel(&mut slots, 3, &audio);
        assert_eq!(s.synth_at, None);
        assert_eq!(
            s.save(&test_effects(&audio), crate::tabs::Tab::Synth)
                .synth_at,
            None
        );
    }

    #[test]
    fn the_strip_of_its_channel_is_the_fader_mute_solo_and_pan_of_the_synth() {
        let audio = AudioHandle::new().0;
        let mut slots = Slots::new(FirmwareOptions::default());
        let mut s = with_synth();
        s.synth_to(2);
        let strip = Strip {
            level: RACK_LEVEL * 0.5,
            pan: -0.4,
            mute: true,
            ..Strip::default()
        };
        slots.set_strip(2, strip, &audio);
        s.follow_channel(&mut slots, 0, &audio);
        assert!((s.synth.state.volume - 0.5).abs() < 1e-6);
        assert_eq!(s.synth.channel_pan, -0.4);
        assert!(s.routing().on[4..].iter().all(|on| !on), "muted");
        // The solo of the SYNTH tab lands on the channel.
        s.synth.solo = true;
        s.follow_channel(&mut slots, 0, &audio);
        assert!(slots.slots[2].strip.solo && s.synth.solo);
        // And the S of the channel switches it off again.
        let mut strip = slots.slots[2].strip;
        (strip.solo, strip.mute) = (false, false);
        slots.set_strip(2, strip, &audio);
        s.follow_channel(&mut slots, 0, &audio);
        assert!(!s.synth.solo);
        assert!(s.routing().on[4], "layer A plays again");
        assert_eq!(volume_of(RACK_LEVEL), 1.0);
        assert_eq!(volume_of(f32::NAN), 0.0);
    }

    #[test]
    fn the_piano_of_a_program_goes_to_the_channel_of_its_synth_or_the_one_in_the_hand() {
        let mut s = Sections::new(&Saved::default());
        assert_eq!(s.program_channel(4), 4);
        assert_eq!(s.synth_at, Some(4));
        s.synth_to(6);
        assert_eq!(s.program_channel(1), 6);
        assert_eq!(s.program_channel(99), 6);
    }

    fn test_effects(audio: &AudioHandle) -> crate::effects::Effects {
        let chains = Saved::default().chains(Default::default());
        crate::effects::Effects::new(chains, crate::plate::effect_controls(), audio)
    }
}
