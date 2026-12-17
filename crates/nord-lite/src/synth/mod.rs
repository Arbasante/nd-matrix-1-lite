//! The synth of the Lite app (D314): three layers, kept as the decoded preset the engine plays.
//!
//! The shared panel holds a copy of every value and sends single edits, which after a preset do
//! not reach all of what the preset set (envelope knobs, waves, the place the mod wheel starts
//! from). Here the decoded preset is the one truth: knobs change it (`knobs.rs`), buttons and
//! dials run on the shared state machine [`SynthUi`] and are taken over (`absorb.rs`), and every
//! change sends the whole sound of the layer, the same way a preset is loaded.

mod absorb;
pub mod knobs;
mod lights;
pub mod pan;
mod show;
mod view;

pub use view::source_name;

use crate::patches::{PatchItem, PatchKind};
use nord_core::cbin::{SectionPreset, SynthLayerDecoded, SynthPresetDecoded};
use nord_core::synth::{SampleTimbre, SynthOscMode};
use nord_gui::audio::{AudioCommand, AudioHandle, SynthEdit, SynthGroup, SynthParam, SynthTarget};
use nord_gui::panel::ui_state::{harmonic_partial, inharmonic_semitones, SynthUi};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const LAYERS: usize = 3;
/// Every zone of the keyboard.
pub const ALL_ZONES: u8 = 0b1111;

/// What a synth layer needs besides its decoded sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerExtras {
    /// The brighter timbre of the samples.
    pub bright: bool,
    /// Sample playback: natural, no dynamics, fast attack.
    pub dynamics: u8,
    /// Keys of this layer are not held by KB HOLD.
    pub hold_exclude: bool,
    /// Keyboard zones it plays on (bit `u` = zone `u + 1`).
    pub zone: u8,
    pub pattern_preset: u8,
    /// The sample its oscillator plays in Sample mode.
    pub sample: Option<PatchItem>,
}

impl Default for LayerExtras {
    fn default() -> Self {
        Self {
            bright: false,
            dynamics: 0,
            hold_exclude: false,
            zone: ALL_ZONES,
            pattern_preset: 0,
            sample: None,
        }
    }
}

/// Everything about the synth that is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SynthState {
    /// The section is on; its layers have switches of their own in `sound`.
    pub on: bool,
    pub focus: usize,
    /// Fader of the LIVE mixer, in front of the faders of the layers.
    pub volume: f32,
    /// GAIN knob of the LIVE mixer, `-1..=1` for -12 to +12 dB after every fader (D318).
    pub gain: f32,
    pub sound: SynthPresetDecoded,
    pub more: [LayerExtras; LAYERS],
    pub hold: bool,
    /// The layers follow the sustain pedal and the pitch stick.
    pub sustain: bool,
    pub stick: bool,
    pub stick_range: u8,
    /// The preset or program it came from.
    pub patch: Option<PatchItem>,
}

impl Default for SynthState {
    fn default() -> Self {
        Self {
            on: false,
            focus: 0,
            volume: 1.0,
            gain: 0.0,
            sound: SynthPresetDecoded::default(),
            more: Default::default(),
            hold: false,
            sustain: true,
            stick: true,
            stick_range: nord_core::engine::PSTICK_DEFAULT_RANGE,
            patch: None,
        }
    }
}

impl SynthState {
    pub fn layer(&self, i: usize) -> &SynthLayerDecoded {
        match i {
            0 => &self.sound.layer_a,
            1 => &self.sound.layer_b,
            _ => &self.sound.layer_c,
        }
    }

    pub fn layer_mut(&mut self, i: usize) -> &mut SynthLayerDecoded {
        match i {
            0 => &mut self.sound.layer_a,
            1 => &mut self.sound.layer_b,
            _ => &mut self.sound.layer_c,
        }
    }

    /// Whether layer `i` sounds.
    pub fn plays(&self, i: usize) -> bool {
        self.on && self.layer(i).enabled
    }

    /// Level the engine gets for layer `i`.
    fn loudness(&self, i: usize) -> f32 {
        self.layer(i).level * self.volume
    }

    /// Layer `i` as the engine is to play it.
    fn engine_sound(&self, i: usize) -> SynthLayerDecoded {
        let mut dec = self.layer(i).clone();
        if dec.osc_mode == SynthOscMode::Sample && self.more[i].dynamics == 1 {
            dec.amp_velocity = 0;
        }
        dec
    }

    /// Settings of layer `i` that loading its sound leaves as they are, or sets too roughly.
    fn extras(&self, i: usize) -> Vec<SynthEdit> {
        let (dec, more) = (self.layer(i), &self.more[i]);
        let timbre = if more.bright {
            SampleTimbre::Bright
        } else {
            SampleTimbre::Off
        };
        let mut params = vec![
            SynthParam::LfoClockSync(dec.lfo_mst_clk),
            SynthParam::LfoDivision(show::clock_step(show::lfo_raw(dec))),
            SynthParam::SampleTimbre(timbre),
            SynthParam::KbHoldExclude(more.hold_exclude),
            SynthParam::GateEnv(dec.arp.gate_env()),
            // Unison, glide, vibrato, pitch and drive on samples and on every wave.
            SynthParam::AllControls(true),
        ];
        if dec.osc_mode == SynthOscMode::Fm {
            let ratio = if dec.osc_type == 2 {
                2f32.powf(f32::from(inharmonic_semitones(dec.osc_wave)) / 12.0)
            } else {
                harmonic_partial(dec.osc_wave)
            };
            params.push(SynthParam::FmRatio(ratio));
        }
        let target = SynthTarget::Layer(i as u8);
        let params = params.into_iter().map(|p| SynthEdit::Param(target, p));
        params.collect()
    }

    /// Settings all layers share.
    fn shared(&self) -> [SynthEdit; 4] {
        [
            SynthEdit::Param(SynthTarget::All, SynthParam::KbHold(self.hold)),
            SynthEdit::Sustped(self.sustain),
            SynthEdit::Pstick(self.stick),
            SynthEdit::PstickRange(self.stick_range),
        ]
    }
}

/// Command for the fader of layer `i`.
fn level(i: usize, at: f32) -> AudioCommand {
    match i {
        0 => AudioCommand::SetSynthLevel(at),
        1 => AudioCommand::SetSynthBLevel(at),
        _ => AudioCommand::SetSynthCLevel(at),
    }
}

/// Most of the GAIN knob, in dB. ASSUMED: room for a quiet preset (D318).
pub const GAIN_DB: f32 = 12.0;

/// Linear gain of the GAIN knob at `at` (`-1..=1`).
pub fn gain_of(at: f32) -> f32 {
    let at = if at.is_finite() {
        at.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    10f32.powf(at * GAIN_DB / 20.0)
}

/// Trim of a synth made of one sample (D321), so it plays as loud as the same sample on a LIVE
/// channel. EMPIRICAL: /// RMS of the first 0.5 s of note 60 at velocity 100, the organ and the other synth layers off: with
/// a trim of 2.55 the synth was a median 2.2 dB above the channel over 56 samples (every tenth of the
/// Stage 4 and Wave 2 factory banks, spread -3.3 to +6.6 dB, each recording has its own attack):
/// 2.55 / 10^(2.2 / 20) = 2.0, +6.0 dB; checked by
/// `samples_of_a_real_bank_play_as_loud_on_the_synth_as_on_a_channel` (D323).
pub const SAMPLE_TRIM: f32 = 2.0;

impl SynthState {
    /// Gain after the layer faders: the GAIN knob, with [`SAMPLE_TRIM`] when the synth is one
    /// sample.
    pub fn boost(&self) -> f32 {
        let one_sample = self
            .patch
            .as_ref()
            .is_some_and(|p| p.kind == PatchKind::Sample);
        gain_of(self.gain) * if one_sample { SAMPLE_TRIM } else { 1.0 }
    }
}

/// Command for the gain after the faders, the same on the three layers `4 + i`.
fn gain(i: usize, state: &SynthState) -> AudioCommand {
    AudioCommand::SetLayerBoost {
        layer: 4 + i,
        gain: state.boost(),
    }
}

/// Command for the stored pan (see [`pan`]) of layer `i`, whose place in the mix follows two
/// organ and two piano layers, moved by `by` (`-1..=1`), the pan of its LIVE channel (D324).
fn pan(i: usize, at: f32, by: f32) -> AudioCommand {
    let by = if by.is_finite() { by } else { 0.0 };
    AudioCommand::SetLayerPan {
        layer: 4 + i,
        pan: (pan::place(at) + by).clamp(-1.0, 1.0),
    }
}

pub struct Synth {
    pub state: SynthState,
    /// Pages, groups and dials of the display. Its layers are a copy of `state`.
    pub ui: SynthUi,
    /// The samples of the library, in the order of the display.
    samples: Vec<PatchItem>,
    /// Only the synth sounds.
    pub solo: bool,
    /// Points of the keyboard split that are in force.
    pub points: [bool; 3],
    /// A part of the keyboard was chosen while the split was off: the sections turn it on.
    pub wants_split: bool,
    /// Pan of the LIVE channel that holds the synth, added to the pans of its layers.
    pub channel_pan: f32,
    view: view::Hands,
}

impl Synth {
    pub fn new(state: SynthState) -> Self {
        let mut s = Self {
            state,
            ui: SynthUi::new(),
            samples: Vec::new(),
            solo: false,
            points: [false; 3],
            wants_split: false,
            channel_pan: 0.0,
            view: view::Hands::default(),
        };
        s.refresh();
        s
    }

    /// Puts the display and lights where `state` is.
    pub fn refresh(&mut self) {
        let s = &self.state;
        for i in 0..LAYERS {
            self.ui.layers[i] = show::shown(s.layer(i), &s.more[i], &self.ui.layers[i]);
        }
        self.ui.focus_layer(s.focus);
        (self.ui.section_on, self.ui.kb_hold) = (s.on, s.hold);
        (self.ui.sustped, self.ui.pstick) = (s.sustain, s.stick);
        self.ui.pstick_range = s.stick_range;
        for i in 0..LAYERS {
            let picked = self.state.more[i].sample.as_ref();
            self.ui.samples.follow(i, picked.map(entry));
        }
        self.ui.reset_pots();
    }

    /// The samples the dials of the display walk through.
    pub fn set_samples(&mut self, patches: &[PatchItem]) {
        let samples = patches
            .iter()
            .filter(|p| p.kind == crate::patches::PatchKind::Sample);
        if samples.clone().eq(&self.samples) {
            return;
        }
        self.samples = samples.cloned().collect();
        let names: Vec<String> = self.samples.iter().map(entry).collect();
        self.ui.samples.set_catalog(&names);
        self.refresh();
    }

    /// Layer `i` plays its sample instead of a wave.
    pub fn sample_mode(&mut self, i: usize) {
        let dec = self.state.layer_mut(i);
        let (kind, category, wave) = (dec.osc_type, dec.osc_category, dec.osc_wave);
        dec.select_wave(true, kind, category, wave);
        self.refresh();
    }

    /// Samples asked for with the dials, with their layers.
    pub fn take_samples(&mut self) -> Vec<(usize, PatchItem)> {
        let asked = self.ui.samples.take_requests();
        let find = |(layer, name): (usize, String)| {
            let hit = self.samples.iter().find(|s| entry(s) == name)?;
            Some((layer, hit.clone()))
        };
        asked.into_iter().filter_map(find).collect()
    }

    /// Runs `press` on the shared state machine and takes over what it changed.
    pub fn operate(&mut self, press: impl FnOnce(&mut SynthUi)) {
        let mut was = self.ui.layers.clone();
        press(&mut self.ui);
        for edit in self.ui.take_edits() {
            if let SynthEdit::SoundInit(i) = edit {
                let i = usize::from(i);
                self.init_sound(i);
                // The display started over as well: nothing of it counts as a change.
                was[i] = self.ui.layers[i].clone();
            }
        }
        for (i, was) in was.iter().enumerate() {
            let now = self.ui.layers[i].clone();
            let mut dec = self.state.layer(i).clone();
            absorb::absorb(&mut dec, &mut self.state.more[i], was, &now);
            *self.state.layer_mut(i) = dec;
        }
        let s = &mut self.state;
        s.focus = self.ui.focus;
        (s.on, s.hold) = (self.ui.section_on, self.ui.kb_hold);
        (s.sustain, s.stick) = (self.ui.sustped, self.ui.pstick);
        s.stick_range = self.ui.pstick_range;
        self.refresh();
    }

    /// SOUND INIT: everything but the wave, the sample and the strip starts over.
    fn init_sound(&mut self, i: usize) {
        let old = self.state.layer(i).clone();
        let mut new = SynthLayerDecoded {
            enabled: old.enabled,
            level: old.level,
            pan: old.pan,
            sample_id: old.sample_id,
            ..Default::default()
        };
        let samples = old.osc_mode == SynthOscMode::Sample;
        new.select_wave(samples, old.osc_type, old.osc_category, old.osc_wave);
        *self.state.layer_mut(i) = new;
    }

    /// Layers an edit of `group` reaches.
    pub fn reach(&self, group: Option<SynthGroup>) -> std::ops::Range<usize> {
        let latch = match group {
            Some(SynthGroup::Filter) => self.ui.group_filter.is_active(),
            Some(SynthGroup::Lfo) => self.ui.group_lfo.is_active(),
            Some(SynthGroup::Arp) => self.ui.group_arp.is_active(),
            None => false,
        };
        if latch {
            0..LAYERS
        } else {
            self.state.focus..self.state.focus + 1
        }
    }

    /// Changes the sound of every layer an edit of `group` reaches.
    pub fn edit(&mut self, group: Option<SynthGroup>, change: impl Fn(&mut SynthLayerDecoded)) {
        for i in self.reach(group) {
            change(self.state.layer_mut(i));
        }
        self.refresh();
    }

    /// Plays a preset. Its samples are the caller's to load.
    pub fn load(&mut self, sound: SynthPresetDecoded, patch: Option<PatchItem>) {
        let s = &mut self.state;
        (s.sound, s.patch, s.on) = (sound, patch, true);
        // A preset stored with every layer off is heard with its first one.
        if (0..LAYERS).all(|i| !s.layer(i).enabled) {
            s.sound.layer_a.enabled = true;
        }
        s.focus = (0..LAYERS).find(|i| s.layer(*i).enabled).unwrap_or(0);
        s.hold = false;
        s.more = Default::default();
        self.refresh();
    }

    /// Sends everything, with the effects and what the wheel moves, to an engine in any state.
    pub fn resend(&self, audio: &AudioHandle) {
        let sound = SectionPreset::Synth(Box::new(self.state.sound.clone()));
        audio.send_command(AudioCommand::SectionSound(Arc::new(sound)));
        for i in 0..LAYERS {
            audio.send_command(level(i, self.state.loudness(i)));
            audio.send_command(gain(i, &self.state));
            self.send_layer(i, audio);
        }
        for edit in self.state.shared() {
            audio.send_command(AudioCommand::Synth(edit));
        }
    }

    fn send_layer(&self, i: usize, audio: &AudioHandle) {
        audio.send_command(pan(i, self.state.layer(i).pan, self.channel_pan));
        let sound = Arc::new(self.state.engine_sound(i));
        audio.send_command(AudioCommand::SynthSound { layer: i, sound });
        for edit in self.state.extras(i) {
            audio.send_command(AudioCommand::Synth(edit));
        }
    }

    /// Moves every layer by the pan `to` of the LIVE channel, when it changed.
    pub fn set_channel_pan(&mut self, to: f32, audio: &AudioHandle) {
        if to == self.channel_pan {
            return;
        }
        self.channel_pan = to;
        for i in 0..LAYERS {
            audio.send_command(pan(i, self.state.layer(i).pan, to));
        }
    }

    /// Tells the engine what differs from `before`. The layer switches go with those of the other
    /// sections, see `sections.rs`.
    pub fn send_changes(&self, before: &SynthState, audio: &AudioHandle) {
        for i in 0..LAYERS {
            let (old, new) = (before.layer(i), self.state.layer(i));
            if before.loudness(i) != self.state.loudness(i) {
                audio.send_command(level(i, self.state.loudness(i)));
            }
            if before.boost() != self.state.boost() {
                audio.send_command(gain(i, &self.state));
            }
            if old.pan != new.pan {
                audio.send_command(pan(i, new.pan, self.channel_pan));
            }
            if before.engine_sound(i) != self.state.engine_sound(i)
                || before.extras(i) != self.state.extras(i)
            {
                let moved = SynthLayerDecoded {
                    level: new.level,
                    enabled: new.enabled,
                    pan: new.pan,
                    ..old.clone()
                };
                // The fader, the pan and the switch are not part of the sound.
                if moved != *new || before.more[i] != self.state.more[i] {
                    self.send_layer(i, audio);
                }
            }
        }
        for (old, new) in before.shared().into_iter().zip(self.state.shared()) {
            if old != new {
                audio.send_command(AudioCommand::Synth(new));
            }
        }
    }
}

/// A sample as the shared sample browser names it.
fn entry(p: &PatchItem) -> String {
    format!("Samp Lib/{}/{}.nsmp4", p.group, p.stem)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn layer_level_follows_the_live_fader_and_off_plays_nothing() {
        let mut s = SynthState {
            volume: 0.5,
            ..Default::default()
        };
        s.layer_mut(2).level = 0.8;
        assert!((s.loudness(2) - 0.4).abs() < 1e-6);
        assert_eq!(s.layer(9).level, 0.8);
        s.on = false;
        assert!((0..LAYERS).all(|i| !s.plays(i)));
    }

    #[test]
    fn the_gain_knob_spans_twelve_db_each_way() {
        assert_eq!(gain_of(0.0), 1.0);
        assert!((gain_of(1.0) - 3.981).abs() < 0.001);
        let most = gain_of(1.0) * SAMPLE_TRIM;
        assert!(
            most <= nord_core::engine::LAYER_BOOST_MAX,
            "the engine lets {most} through"
        );
        assert!((gain_of(-1.0) - 0.251).abs() < 0.001);
        assert_eq!(gain_of(f32::NAN), 1.0);
        assert_eq!(gain_of(5.0), gain_of(1.0));
    }
}
