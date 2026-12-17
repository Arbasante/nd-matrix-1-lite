//! The one or two pianos of a channel, each with its own settings, for the PIANO tab.
//!
//! The settings of the first piano are in the strip of the channel, those of a second one in the
//! preset that brought it. Balance and switch exist for layered presets only.

use super::{send, Slots};
use crate::loader::CHANNELS;
use crate::strip::Strip;
use nord_core::engine::RackEdit;
use nord_gui::audio::AudioHandle;

impl Slots {
    /// Pianos the channel plays.
    pub fn parts(&self, channel: usize) -> usize {
        let loaded = self.slots[channel].loaded.as_ref();
        loaded.map_or(0, |c| c.parts())
    }

    /// Settings of piano `part`.
    pub fn voicing(&self, channel: usize, part: usize) -> Strip {
        let slot = &self.slots[channel];
        let second = slot.loaded.as_ref().and_then(|c| c.second());
        match second.filter(|_| part > 0) {
            Some(p) => p.voicing,
            None => slot.strip,
        }
    }

    /// Changes piano `part` alone.
    pub fn set_voicing(&mut self, channel: usize, part: usize, v: Strip, audio: &AudioHandle) {
        if part == 0 {
            let strip = self.slots[channel].strip.voiced_as(&v);
            self.set_strip(channel, strip, audio);
            return;
        }
        let ready = self.rack.ready();
        let loaded = self.slots[channel].loaded.as_mut();
        let Some(second) = loaded.and_then(|c| c.layered_mut(1)) else {
            return;
        };
        let old = std::mem::replace(&mut second.voicing, v);
        if ready {
            send(channel + CHANNELS, v.changes(&old), audio);
        }
    }

    /// Fader place (`0..=1`) and switch of piano `part` of a layered preset.
    pub fn balance(&self, channel: usize, part: usize) -> Option<(f32, bool)> {
        let p = self.slots[channel].loaded.as_ref()?.layered(part)?;
        // The way back through the level law (`layer_gain`).
        Some((p.trim.max(0.0).sqrt().min(1.0), !p.off))
    }

    pub fn set_balance(
        &mut self,
        channel: usize,
        part: usize,
        (at, on): (f32, bool),
        audio: &AudioHandle,
    ) {
        let ready = self.rack.ready();
        let Some(choice) = self.slots[channel].loaded.as_mut() else {
            return;
        };
        let Some(p) = choice.layered_mut(part) else {
            return;
        };
        (p.trim, p.off) = (at * at, !on);
        let trim = RackEdit::Trim(choice.trim(part));
        if ready {
            send(channel + part * CHANNELS, [trim], audio);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npno_file::NpnoLocation;
    use crate::preset::{Choice, Preset, PresetPart};
    use nord_core::render_opts::FirmwareOptions;

    fn piano(octave: i8) -> PresetPart {
        PresetPart {
            hash: 1,
            piano: None,
            trim: 0.25,
            off: false,
            voicing: Strip {
                octave,
                ..Strip::default()
            },
        }
    }

    #[test]
    fn each_piano_of_a_layered_preset_has_settings_of_its_own() {
        let (audio, _rx) = AudioHandle::new();
        let mut s = Slots::new(FirmwareOptions::default());
        assert_eq!((s.parts(2), s.balance(2, 0)), (0, None));
        let location = NpnoLocation {
            path: "x".into(),
            offset: 0,
            len: 1,
        };
        s.slots[2].loaded = Some(Choice {
            title: "Both".into(),
            location,
            preset: Some(Preset {
                parts: vec![piano(0), piano(1)],
                of_program: false,
                effects: Default::default(),
            }),
        });
        assert_eq!((s.parts(2), s.voicing(2, 1).octave), (2, 1));
        assert_eq!(s.balance(2, 1), Some((0.5, true)));
        let low = Strip {
            octave: -2,
            level: 0.1,
            ..Strip::default()
        };
        s.set_voicing(2, 1, low, &audio);
        assert_eq!((s.voicing(2, 0).octave, s.voicing(2, 1).octave), (0, -2));
        s.set_voicing(2, 0, low, &audio);
        let first = s.voicing(2, 0);
        assert_eq!((first.octave, first.level), (-2, Strip::default().level));
        s.set_balance(2, 1, (1.0, false), &audio);
        assert_eq!(s.balance(2, 1), Some((1.0, false)));
        let choice = s.slots[2].loaded.as_ref().expect("a preset");
        assert_eq!((choice.trim(0), choice.trim(1)), (0.25, 0.0));
        // A single piano has the channel fader and nothing to balance.
        s.slots[2].loaded.as_mut().expect("loaded").preset = None;
        assert_eq!((s.parts(2), s.balance(2, 0)), (1, None));
    }
}
