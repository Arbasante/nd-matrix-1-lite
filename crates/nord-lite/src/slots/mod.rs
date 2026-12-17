//! The eight piano channels: what each plays or waits for, its settings, and the commands that
//! bring both into the engine.

mod parts;

use crate::catalog::PianoItem;
use crate::loader::{Loaded, PianoLoader, CHANNELS};
use crate::npno_file::NpnoLocation;
use crate::preset::Choice;
use crate::rack::RackLink;
use crate::release;
use crate::settings::SavedChannel;
use crate::strip::Strip;
use nord_core::engine::{RackEdit, RACK_PARTS};
use nord_core::piano::{NpnoSound, PianoCategory};
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::{AudioCommand, AudioHandle};
use nord_gui::panel::ui_state::fx::ChainUi;
use nord_gui::panel::Stage4PanelState;
use std::sync::Arc;

/// Engine layer index of Piano A (0, 1 organ; 2, 3 piano; 4 to 6 synth), whose place the channels
/// take.
const PIANO_A: usize = 2;

/// One channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slot {
    pub strip: Strip,
    /// Piano or preset the channel plays. The settings of a second piano in it are the ones in
    /// force; those of the first are in `strip`.
    pub loaded: Option<Choice>,
    pub loading: Option<Choice>,
    /// Piano settings `strip` takes over when `loading` is there.
    voicing: Option<Strip>,
    /// The effects of `loading` go to the effects bay too.
    effects: bool,
    /// A preset switched FX on; a plain piano after it switches it off again.
    was_dry: bool,
    /// Name and type of the pianos that play, for the PIANO tab.
    pub pianos: [Option<(String, Option<PianoCategory>)>; RACK_PARTS],
    /// Why the last load failed.
    pub error: Option<String>,
}

impl Slot {
    /// The piano the channel plays or is about to play.
    pub fn current(&self) -> Option<&Choice> {
        self.loading.as_ref().or(self.loaded.as_ref())
    }

    /// `true` when the channel plays or is about to play the piano or preset at `key`.
    pub fn holds(&self, key: &NpnoLocation) -> bool {
        self.current().is_some_and(|c| c.location == *key)
    }
}

pub struct Slots {
    pub slots: [Slot; CHANNELS],
    pub loader: PianoLoader,
    pub rack: RackLink,
    /// Place of the RELEASE knob, `0..=1`, for all channels.
    pub release: f32,
    /// The pianos play as on the hardware instead of in high fidelity (D312).
    pub classic: bool,
    /// A preset leaves the effects bay as it is.
    pub keep_effects: bool,
    /// Pianos of a preset that wait for the other one.
    arrived: [[Option<Arc<NpnoSound>>; RACK_PARTS]; CHANNELS],
    firmware: FirmwareOptions,
}

impl Slots {
    pub fn new(firmware: FirmwareOptions) -> Self {
        Self {
            slots: Default::default(),
            loader: PianoLoader::default(),
            rack: RackLink::new(firmware),
            release: 0.0,
            classic: false,
            keep_effects: false,
            arrived: Default::default(),
            firmware,
        }
    }

    /// Starts loading `item` into `channel`; it keeps playing what it has until then.
    /// A preset brings its own piano settings, and takes them along when a plain piano follows it.
    pub fn request(&mut self, channel: usize, item: &PianoItem) {
        let choice = item.choice();
        let slot = &self.slots[channel];
        let was_preset = slot.loaded.as_ref().is_some_and(|c| c.preset.is_some());
        let voicing = match &choice.preset {
            Some(p) => p.parts.first().map(|part| part.voicing),
            None => was_preset.then(Strip::default),
        };
        if self.load(channel, choice) {
            let slot = &mut self.slots[channel];
            (slot.voicing, slot.effects) = (voicing, item.preset.is_some());
        }
    }

    /// `false` when a piano of the preset is not there; the channel then keeps what it has.
    fn load(&mut self, channel: usize, choice: Choice) -> bool {
        let slot = &mut self.slots[channel];
        let Some(pianos) = choice.pianos() else {
            let title = &choice.title;
            slot.error = Some(format!("{title}: add the bank with the pianos it plays"));
            return false;
        };
        slot.loading = Some(choice);
        slot.error = None;
        (slot.voicing, slot.effects) = (None, false);
        self.arrived[channel] = Default::default();
        self.loader.request_all(channel, pianos);
        true
    }

    /// Part of the piano or preset `channel` waits for that is there, `0..=1`.
    pub fn progress(&self, channel: usize) -> Option<f32> {
        let pianos = self.slots[channel].loading.as_ref()?.parts();
        let percent = self.loader.progress(channel, pianos)?;
        Some(percent as f32 / 100.0)
    }

    /// Takes the piano off `channel`.
    pub fn clear(&mut self, channel: usize, audio: &AudioHandle) {
        let strip = self.slots[channel].strip;
        self.slots[channel] = Slot {
            strip,
            ..Slot::default()
        };
        self.loader.cancel(channel);
        self.arrived[channel] = Default::default();
        for channel in (channel..CHANNELS * RACK_PARTS).step_by(CHANNELS) {
            let sound = None;
            audio.send_command(AudioCommand::LoadRackSound { channel, sound });
        }
    }

    /// Takes the pianos off every channel and lets them leave memory (Clear library). The strips
    /// keep their settings.
    pub fn forget_all(&mut self, audio: &AudioHandle) {
        for channel in 0..CHANNELS {
            self.clear(channel, audio);
        }
        self.loader.forget_all();
    }

    /// Something is loaded on a channel or on its way.
    pub fn holds_sounds(&self) -> bool {
        self.slots.iter().any(|s| s.current().is_some())
    }

    /// Gives `channel` and its first piano the settings `strip` and tells the engine what changed.
    /// A second piano keeps its own, see `parts.rs`.
    pub fn set_strip(&mut self, channel: usize, strip: Strip, audio: &AudioHandle) {
        let old = std::mem::replace(&mut self.slots[channel].strip, strip);
        // Before the rack is there the settings wait: it is set up with them when it arrives.
        if self.rack.ready() {
            send(channel, strip.changes(&old), audio);
        }
    }

    /// Turns the RELEASE knob to `at`.
    pub fn set_release(&mut self, at: f32, audio: &AudioHandle) {
        if at == self.release {
            return;
        }
        self.release = at;
        self.edit_all(RackEdit::Release(release::seconds(at)), audio);
    }

    /// Chooses the piano engine of all channels.
    pub fn set_classic(&mut self, classic: bool, audio: &AudioHandle) {
        if classic != self.classic {
            self.classic = classic;
            self.edit_all(RackEdit::Hifi(!classic), audio);
        }
    }

    /// Sends `edit` to every channel; before the rack is there it waits like the strips.
    fn edit_all(&self, edit: RackEdit, audio: &AudioHandle) {
        if self.rack.ready() {
            for channel in 0..CHANNELS {
                audio.send_command(AudioCommand::PianoRack { channel, edit });
            }
        }
    }

    /// Sets everything up again for a new engine (the sample rate changed). The pianos come from
    /// the memory of the loader.
    pub fn restart(&mut self) {
        self.rack = RackLink::new(self.firmware);
        for channel in 0..CHANNELS {
            let slot = &mut self.slots[channel];
            // What was loading starts again from the first piano.
            let (voicing, effects) = (slot.voicing, slot.effects);
            if let Some(choice) = slot.loading.take().or_else(|| slot.loaded.take()) {
                self.load(channel, choice);
                (self.slots[channel].voicing, self.slots[channel].effects) = (voicing, effects);
            }
        }
    }

    /// Per-frame step: installs the channels once, then hands finished pianos to the engine. Returns
    /// the effects of a preset that started to play.
    pub fn poll(&mut self, audio: &AudioHandle) -> Option<ChainUi> {
        if let Some(mut rack) = self.rack.poll(audio) {
            for (i, slot) in self.slots.iter().enumerate() {
                for edit in slot.strip.edits() {
                    rack.edit(i, edit);
                }
                rack.edit(i, RackEdit::Release(release::seconds(self.release)));
                rack.edit(i, RackEdit::Hifi(!self.classic));
            }
            audio.send_command(AudioCommand::InstallPianoRack(rack));
        }
        if !self.rack.ready() {
            return None;
        }
        let mut effects = None;
        for loaded in self.loader.poll() {
            effects = self.arrive(loaded, audio).or(effects);
        }
        effects
    }

    /// One piano is there or failed; the channel changes over when it was the last one it needs.
    fn arrive(&mut self, loaded: Loaded, audio: &AudioHandle) -> Option<ChainUi> {
        let Loaded {
            channel,
            part,
            sound,
            ..
        } = loaded;
        let slot = &mut self.slots[channel];
        let parts = slot.loading.as_ref()?.parts();
        match sound {
            Ok(sound) => self.arrived[channel][part] = Some(sound),
            Err(e) => {
                let failed = slot.loading.take()?;
                slot.error = Some(format!("{}: {e}", failed.title));
                self.arrived[channel] = Default::default();
                self.loader.cancel(channel);
                return None;
            }
        }
        if self.arrived[channel].iter().flatten().count() < parts {
            return None;
        }
        let choice = slot.loading.take()?;
        let (voicing, effects) = (slot.voicing.take(), std::mem::take(&mut slot.effects));
        let strip = slot.strip;
        if let Some(v) = voicing {
            let mut strip = strip.voiced_as(&v);
            let wet = choice.preset.is_some() && effects && !self.keep_effects;
            let slot = &mut self.slots[channel];
            if wet {
                slot.was_dry |= !strip.fx;
                strip.fx = true;
            } else if choice.preset.is_none() && std::mem::take(&mut slot.was_dry) {
                strip.fx = false;
            }
            self.set_strip(channel, strip, audio);
        }
        if let Some(second) = choice.second() {
            send(channel + CHANNELS, second.voicing.edits(), audio);
        }
        let sounds = std::mem::take(&mut self.arrived[channel]);
        let named = |s: &Option<Arc<NpnoSound>>| s.as_ref().map(|s| (s.name.clone(), s.category));
        self.slots[channel].pianos = std::array::from_fn(|i| named(&sounds[i]));
        for (part, sound) in sounds.into_iter().enumerate() {
            let channel = channel + part * CHANNELS;
            send(channel, [RackEdit::Trim(choice.trim(part))], audio);
            audio.send_command(AudioCommand::LoadRackSound { channel, sound });
        }
        let chain = choice.preset.as_ref().map(|p| p.effects.clone());
        self.slots[channel].loaded = Some(choice);
        chain.filter(|_| effects && !self.keep_effects)
    }
    /// The channels as they are written to the settings file.
    pub fn save(&self) -> Vec<SavedChannel> {
        let saved = |s: &Slot| SavedChannel {
            // What is loading comes back with its settings.
            strip: s.voicing.map_or(s.strip, |v| s.strip.voiced_as(&v)),
            piano: s.current().cloned(),
        };
        self.slots.iter().map(saved).collect()
    }

    /// Gives `channel` the strip and the piano of a bank (D325): a piano it already plays stays,
    /// another one loads, none leaves it empty.
    pub fn put(&mut self, channel: usize, saved: SavedChannel, audio: &AudioHandle) {
        self.set_strip(channel, saved.strip, audio);
        if self.slots[channel].current() == saved.piano.as_ref() {
            return;
        }
        match saved.piano {
            Some(piano) => {
                self.load(channel, piano);
            }
            None => self.clear(channel, audio),
        }
    }

    /// Brings saved channels back; the pianos load in the background, the first channel first.
    pub fn restore(&mut self, saved: Vec<SavedChannel>, with_pianos: bool) {
        for (i, c) in saved.into_iter().enumerate().take(CHANNELS).rev() {
            self.slots[i].strip = c.strip;
            if let (true, Some(p)) = (with_pianos, c.piano) {
                self.load(i, p);
            }
        }
    }
}

/// Sends `edits` to a channel, or to the second piano of one.
fn send(channel: usize, edits: impl IntoIterator<Item = RackEdit>, audio: &AudioHandle) {
    for edit in edits {
        audio.send_command(AudioCommand::PianoRack { channel, edit });
    }
}

/// Start state: only the place of the piano channels plays and the effects follow it. The organ and
/// synth engines stay in place, switched off.
pub fn start_state(panel: &mut Stage4PanelState, audio: &AudioHandle) {
    for layer in [0, 1, 3, 4, 5, 6] {
        audio.send_command(AudioCommand::SetLayerActive(layer, false));
    }
    audio.send_command(AudioCommand::SetLayerActive(PIANO_A, true));
    panel.organ_a_active = false;
    panel.organ_b_active = false;
    panel.synth_a_active = false;
    panel.synth_b_active = false;
    panel.synth_c_active = false;
    panel.piano_a_active = true;
    panel.piano_b_active = false;
    panel.fx_focus = 1;
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod empty {
    use super::*;

    #[test]
    fn empty_channels_play_load_and_save_nothing() {
        let s = Slots::new(FirmwareOptions::default());
        assert!(s.slots.iter().all(|s| s.current().is_none()));
        assert!(s.progress(0).is_none());
        assert!(s.save().iter().all(|c| c.piano.is_none()));
    }
}
