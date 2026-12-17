//! The organ of the Lite app (D314): two layers and the rotary speaker, kept as the decoded preset
//! the engine plays plus what a preset does not hold.
//!
//! Every control changes [`OrganState`]; what differs goes to the engine as single edits
//! ([`OrganState::edits`]). A preset is sent as a whole first, which also sets its effects and
//! what the modulation wheel moves.

mod buttons;
pub mod rotary;
mod view;

use crate::patches::PatchItem;
use crate::synth::ALL_ZONES;
use nord_core::cbin::{OrganPresetDecoded, SectionPreset};
use nord_core::organ::{OrganModel, RotarySpeed};
use nord_gui::audio::{AudioCommand, AudioHandle, OrganEdit};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const LAYERS: usize = 2;

/// The models as printed, left column down, then right column down; the last one is the B3 with
/// its bass drawbars. VERIFIED: the light matrix of the plate picture, checked by
/// `buttons::tests::the_model_button_walks_the_printed_list`.
pub const MODELS: [(OrganModel, bool, &str); 6] = [
    (OrganModel::Farfisa, false, "Farfisa"),
    (OrganModel::Vox, false, "Vox"),
    (OrganModel::B3, false, "B3"),
    (OrganModel::Pipe1, false, "Pipe 1"),
    (OrganModel::Pipe2, false, "Pipe 2"),
    (OrganModel::B3, true, "B3 bass"),
];

/// Everything about the organ that is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrganState {
    /// The section is on; its layers have switches of their own in `sound`.
    pub on: bool,
    pub focus: usize,
    /// Fader of the LIVE mixer, in front of the faders of both layers.
    pub volume: f32,
    pub sound: OrganPresetDecoded,
    /// The drawbars play as they stand (DRAWBAR LIVE) instead of as the preset has them.
    pub live: bool,
    pub live_bars: [u8; 9],
    /// Percussion on every note instead of only the first of a chord.
    pub poly: bool,
    /// Per layer: follows the sustain pedal, follows the pitch stick, keyboard zones.
    pub sustain: [bool; LAYERS],
    pub stick: [bool; LAYERS],
    pub zones: [u8; LAYERS],
    /// The slow side of the speed button is the brake.
    pub stop: bool,
    pub close_mic: bool,
    /// Wide distance of the two microphones.
    pub wide: bool,
    /// The preset or program it came from.
    pub patch: Option<PatchItem>,
}

impl Default for OrganState {
    fn default() -> Self {
        Self {
            on: false,
            focus: 0,
            volume: 1.0,
            sound: OrganPresetDecoded::default(),
            live: false,
            live_bars: [8, 8, 8, 0, 0, 0, 0, 0, 0],
            poly: false,
            sustain: [true; LAYERS],
            stick: [false; LAYERS],
            zones: [ALL_ZONES; LAYERS],
            stop: false,
            close_mic: false,
            wide: true,
            patch: None,
        }
    }
}

/// The part of the decoded preset that layer `i` has of its own.
pub struct LayerMut<'a> {
    pub on: &'a mut bool,
    pub level: &'a mut f32,
    pub octave: &'a mut i8,
    pub bars: &'a mut [u8; 9],
    pub vibrato: &'a mut bool,
    /// On, soft, fast, third.
    pub percussion: [&'a mut bool; 4],
}

impl OrganState {
    pub fn layer_mut(&mut self, i: usize) -> LayerMut<'_> {
        let s = &mut self.sound;
        if i == 0 {
            LayerMut {
                on: &mut s.layer_a_enabled,
                level: &mut s.layer_a_level,
                octave: &mut s.layer_a_octave,
                bars: &mut s.drawbars_a,
                vibrato: &mut s.vibrato_on,
                percussion: [
                    &mut s.percussion_on,
                    &mut s.percussion_soft,
                    &mut s.percussion_fast,
                    &mut s.percussion_third,
                ],
            }
        } else {
            LayerMut {
                on: &mut s.layer_b_enabled,
                level: &mut s.layer_b_level,
                octave: &mut s.layer_b_octave,
                bars: &mut s.drawbars_b,
                vibrato: &mut s.vibrato_on_b,
                percussion: [
                    &mut s.percussion_on_b,
                    &mut s.percussion_soft_b,
                    &mut s.percussion_fast_b,
                    &mut s.percussion_third_b,
                ],
            }
        }
    }

    pub fn enabled(&self, i: usize) -> bool {
        [self.sound.layer_a_enabled, self.sound.layer_b_enabled][i.min(1)]
    }

    /// Whether layer `i` sounds.
    pub fn plays(&self, i: usize) -> bool {
        self.on && self.enabled(i)
    }

    pub fn level(&self, i: usize) -> f32 {
        [self.sound.layer_a_level, self.sound.layer_b_level][i.min(1)]
    }

    /// Level the engine gets for layer `i`.
    fn loudness(&self, i: usize) -> f32 {
        self.level(i) * self.volume
    }

    pub fn octave(&self, i: usize) -> i8 {
        [self.sound.layer_a_octave, self.sound.layer_b_octave][i.min(1)]
    }

    pub fn vibrato(&self, i: usize) -> bool {
        [self.sound.vibrato_on, self.sound.vibrato_on_b][i.min(1)]
    }

    /// On, soft, fast, third of layer `i`.
    pub fn percussion(&self, i: usize) -> [bool; 4] {
        let s = &self.sound;
        if i == 0 {
            [
                s.percussion_on,
                s.percussion_soft,
                s.percussion_fast,
                s.percussion_third,
            ]
        } else {
            [
                s.percussion_on_b,
                s.percussion_soft_b,
                s.percussion_fast_b,
                s.percussion_third_b,
            ]
        }
    }

    /// The drawbars in the hand: the live ones, or those of the layer being edited.
    pub fn bars(&self) -> &[u8; 9] {
        match (self.live, self.focus) {
            (true, _) => &self.live_bars,
            (false, 0) => &self.sound.drawbars_a,
            (false, _) => &self.sound.drawbars_b,
        }
    }

    pub fn bars_mut(&mut self) -> &mut [u8; 9] {
        match (self.live, self.focus) {
            (true, _) => &mut self.live_bars,
            (false, 0) => &mut self.sound.drawbars_a,
            (false, _) => &mut self.sound.drawbars_b,
        }
    }

    /// Place in [`MODELS`] of the layer being edited.
    pub fn model(&self) -> usize {
        let s = &self.sound;
        let now = if self.focus == 0 {
            (s.model, s.b3_bass_a)
        } else {
            (s.model_b, s.b3_bass_b)
        };
        let hit = MODELS.iter().position(|m| (m.0, m.1) == now);
        hit.unwrap_or(2)
    }

    /// Every setting but the keyboard zones (`sections.rs`) as edits for the engine, always the same ones in the same order. The model
    /// is not among them: its edit sets both layers, which in a preset can differ.
    fn edits(&self) -> Vec<OrganEdit> {
        let s = &self.sound;
        let mut out = Vec::with_capacity(24);
        for i in 0..LAYERS {
            let layer = i as u8;
            let [on, soft, fast, third] = self.percussion(i);
            out.extend([
                OrganEdit::Drawbars {
                    layer,
                    bars: [s.drawbars_a, s.drawbars_b][i],
                },
                OrganEdit::Percussion {
                    layer,
                    on,
                    soft,
                    fast,
                    third,
                },
                OrganEdit::Octave {
                    layer,
                    shift: self.octave(i),
                },
                OrganEdit::Scanner {
                    layer,
                    mode: s.scanner_mode(self.vibrato(i)),
                },
                OrganEdit::Sustped {
                    layer,
                    on: self.sustain[i],
                },
                OrganEdit::Pstick {
                    layer,
                    on: self.stick[i],
                },
            ]);
        }
        out.extend([
            OrganEdit::PercPoly(self.poly),
            OrganEdit::LiveDrawbars(self.live_bars),
            OrganEdit::DrawbarLive(self.live),
            OrganEdit::RotaryOrgan(s.rotary_enabled),
            OrganEdit::CloseMic(self.close_mic),
            OrganEdit::RotaryAngle { wide: self.wide },
            OrganEdit::Rotary {
                fast: s.rotary_speed == RotarySpeed::Fast,
                stop_mode: self.stop,
            },
        ]);
        out
    }
}

/// Command for the fader of layer `i`.
fn level(i: usize, at: f32) -> AudioCommand {
    if i == 0 {
        AudioCommand::SetOrganLevel(at)
    } else {
        AudioCommand::SetOrganBLevel(at)
    }
}

#[derive(Default)]
pub struct Organ {
    pub state: OrganState,
    /// Only the organ sounds.
    pub solo: bool,
    /// Points of the keyboard split that are in force.
    pub points: [bool; 3],
    /// A part of the keyboard was chosen while the split was off: the sections turn it on.
    pub wants_split: bool,
}

impl Organ {
    pub fn new(state: OrganState) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    /// Plays a preset. DRAWBAR LIVE ends: the drawbars of the preset are to be heard.
    pub fn load(&mut self, sound: OrganPresetDecoded, patch: Option<PatchItem>) {
        let s = &mut self.state;
        s.stop = sound.rotary_speed == RotarySpeed::Stop;
        (s.sound, s.patch, s.on, s.live) = (sound, patch, true, false);
        // A preset stored with both layers off is heard with its first one.
        if !s.enabled(0) && !s.enabled(1) {
            s.sound.layer_a_enabled = true;
        }
        s.focus = usize::from(!s.enabled(0));
        s.zones = [ALL_ZONES; LAYERS];
    }

    /// Sends everything, with the effects and what the wheel moves, to an engine in any state.
    pub fn resend(&self, audio: &AudioHandle) {
        let sound = SectionPreset::Organ(Box::new(self.state.sound.clone()));
        audio.send_command(AudioCommand::SectionSound(Arc::new(sound)));
        for i in 0..LAYERS {
            audio.send_command(level(i, self.state.loudness(i)));
        }
        for edit in self.state.edits() {
            audio.send_command(AudioCommand::Organ(edit));
        }
    }

    /// Tells the engine what differs from `before`. The layer switches go with those of the other
    /// sections, see `sections.rs`.
    pub fn send_changes(&self, before: &OrganState, audio: &AudioHandle) {
        let now = &self.state;
        let model = |s: &OrganState| (s.sound.model, s.sound.b3_bass_a);
        if model(before) != model(now) {
            let (model, b3_bass) = model(now);
            audio.send_command(AudioCommand::Organ(OrganEdit::Model { model, b3_bass }));
        }
        for i in 0..LAYERS {
            if before.loudness(i) != now.loudness(i) {
                audio.send_command(level(i, now.loudness(i)));
            }
        }
        for (old, new) in before.edits().into_iter().zip(now.edits()) {
            if old != new {
                audio.send_command(AudioCommand::Organ(new));
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn layer_level_follows_the_live_fader_and_off_plays_nothing() {
        let mut s = OrganState {
            volume: 0.5,
            ..Default::default()
        };
        s.sound.layer_a_level = 0.8;
        assert!((s.loudness(0) - 0.4).abs() < 1e-6);
        assert_eq!(s.level(7), s.level(1));
        s.on = false;
        assert!(!s.plays(0) && !s.plays(1));
    }
}
