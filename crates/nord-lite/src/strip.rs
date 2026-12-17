//! Settings of one channel strip, as shown on the mixer and saved in `lite.json`.

use nord_core::engine::{RackEdit, RACK_LEVEL};
use nord_core::piano::{PianoTimbre, VelocityTouch};
use serde::{Deserialize, Serialize};

/// What a channel does besides the piano it plays. The default equals a new engine channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    pub level: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// The channel goes through the layer effects.
    pub fx: bool,
    pub touch: VelocityTouch,
    pub timbre: PianoTimbre,
    pub unison: u8,
    pub dyn_comp: u8,
    pub octave: i8,
    pub string_res: bool,
    pub pedal_noise: bool,
    pub soft_release: bool,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            level: RACK_LEVEL,
            pan: 0.0,
            mute: false,
            solo: false,
            fx: true,
            touch: VelocityTouch::Medium,
            timbre: PianoTimbre::Off,
            unison: 0,
            dyn_comp: 0,
            octave: 0,
            string_res: true,
            pedal_noise: true,
            soft_release: false,
        }
    }
}

/// A fader at or below this level mutes its channel, so a sound kept ready with its volume down
/// starts no notes and costs no processor. ASSUMED: the user's choice (15 % of the fader).
pub const FADER_MUTE: f32 = 0.15;

impl Strip {
    /// `true` when the channel is silent: its mute is on or its fader is at [`FADER_MUTE`] or below.
    pub fn muted(&self) -> bool {
        self.mute || self.level <= FADER_MUTE
    }

    /// This channel with the touch, timbre, octave and so on of `piano`.
    pub fn voiced_as(&self, piano: &Self) -> Self {
        Self {
            level: self.level,
            pan: self.pan,
            mute: self.mute,
            solo: self.solo,
            fx: self.fx,
            ..*piano
        }
    }

    /// Every setting as an engine command.
    pub fn edits(&self) -> [RackEdit; 13] {
        [
            RackEdit::Level(self.level),
            RackEdit::Pan(self.pan),
            RackEdit::Mute(self.muted()),
            RackEdit::Solo(self.solo),
            RackEdit::Fx(self.fx),
            RackEdit::Touch(self.touch),
            RackEdit::Timbre(self.timbre),
            RackEdit::Unison(self.unison),
            RackEdit::DynComp(self.dyn_comp),
            RackEdit::Octave(self.octave),
            RackEdit::StringRes(self.string_res),
            RackEdit::PedalNoise(self.pedal_noise),
            RackEdit::SoftRelease(self.soft_release),
        ]
    }

    /// The commands that turn `old` into `self`.
    pub fn changes(self, old: &Self) -> impl Iterator<Item = RackEdit> {
        let pairs = self.edits().into_iter().zip(old.edits());
        pairs.filter(|(new, old)| new != old).map(|(new, _)| new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_core::engine::PianoRack;
    use nord_core::piano::PianoLayer;

    #[test]
    fn the_default_is_a_new_engine_channel() {
        let rack = PianoRack::new(&PianoLayer::new(48_000.0));
        let mut edited = rack.clone();
        for edit in Strip::default().edits() {
            edited.edit(3, edit);
        }
        assert_eq!(format!("{rack:?}"), format!("{edited:?}"));
    }

    #[test]
    fn only_changed_settings_become_commands() {
        let old = Strip::default();
        assert_eq!(old.changes(&old).count(), 0);
        let new = Strip {
            pan: -0.5,
            octave: 1,
            ..old
        };
        let got: Vec<RackEdit> = new.changes(&old).collect();
        assert_eq!(got, [RackEdit::Pan(-0.5), RackEdit::Octave(1)]);
    }

    #[test]
    fn a_piano_brings_its_sound_and_leaves_the_channel_alone() {
        let channel = Strip {
            pan: 0.3,
            octave: -1,
            ..Strip::default()
        };
        let piano = Strip {
            octave: 1,
            pan: -1.0,
            timbre: PianoTimbre::Soft,
            ..Strip::default()
        };
        let both = channel.voiced_as(&piano);
        assert_eq!((both.pan, both.octave), (0.3, 1));
        assert_eq!(both.timbre, PianoTimbre::Soft);
    }

    #[test]
    fn saved_strips_come_back_and_missing_fields_take_the_default() {
        let s = Strip {
            timbre: PianoTimbre::Dyno1,
            level: 0.5,
            ..Strip::default()
        };
        let text = serde_json::to_string(&s).expect("write");
        assert_eq!(serde_json::from_str::<Strip>(&text).expect("read"), s);
        // A file from before the FX send: the keyboard switch it has is gone.
        let text = r#"{"mute": true, "keys": false}"#;
        let old: Strip = serde_json::from_str(text).expect("read");
        assert!(old.mute && old.fx);
    }

    #[test]
    fn a_fader_at_15_percent_or_below_mutes_the_channel() {
        let at = |level| Strip {
            level,
            ..Strip::default()
        };
        assert!(at(0.15).muted() && at(0.0).muted());
        assert!(!at(0.16).muted() && !Strip::default().muted());
        // Moving the fader across the line mutes the engine channel and brings it back.
        let low = at(0.1);
        let edits: Vec<RackEdit> = low.changes(&Strip::default()).collect();
        assert_eq!(edits, [RackEdit::Level(0.1), RackEdit::Mute(true)]);
        let edits: Vec<RackEdit> = Strip::default().changes(&low).collect();
        assert_eq!(edits, [RackEdit::Level(RACK_LEVEL), RackEdit::Mute(false)]);
    }
}
