//! Organ, synth and keyboard split beside the piano channels (D314): loading presets, programs and
//! samples into them, and telling the engine which layers play where.

use crate::catalog::PianoItem;
use crate::effects::focus::{self, Chains};
use crate::effects::Effects;
use crate::organ::{Organ, OrganState};
use crate::patch_loader::{Arrived, Content, PatchLoader, Place};
use crate::patches::{neighbour, PatchItem, PatchKind};
use crate::preset_fx::chain_of;
use crate::programs::{self, apply_scene};
use crate::sources::Sources;
use crate::split::{joined, Split};
use crate::synth::{Synth, SynthState, ALL_ZONES, LAYERS};
use crate::tempo::Tempo;
use nord_core::cbin::{nord_name_hash_matches, ProgramDecoded, SectionPreset};
use nord_core::engine::zone_leds_for;
use nord_core::synth::{SynthOscMode, SynthSampleSound};
use nord_gui::audio::{
    AudioCommand, AudioHandle, OrganEdit, PianoEdit, ProgramEdit, SplitCfg, SynthEdit,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Layers of the engine in mix order: Organ A, B, Piano A, B, Synth A, B, C.
const ENGINE_LAYERS: usize = 7;
const PIANO: usize = 2;
const FIRST_SYNTH: usize = 4;

/// What is saved besides the piano channels and their effects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub organ: OrganState,
    pub synth: SynthState,
    pub split: Split,
    pub tempo: Tempo,
    /// Effects of the organ and of the synth layers.
    pub organ_effects: nord_gui::panel::ui_state::fx::ChainUi,
    pub synth_effects: [nord_gui::panel::ui_state::fx::ChainUi; LAYERS],
    pub tab: crate::tabs::Tab,
    pub pedals: PianoPedals,
    /// The LIVE channel that holds the synth (D324).
    pub synth_at: Option<usize>,
}

/// What all pianos follow (SUSTPED and PSTICK of the PIANO tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PianoPedals {
    pub sustain: bool,
    pub stick: bool,
}

impl Default for PianoPedals {
    /// As a new engine has them.
    fn default() -> Self {
        Self {
            sustain: true,
            stick: false,
        }
    }
}

impl Saved {
    /// Every effects chain, with `piano` for the piano channels.
    pub fn chains(&self, piano: nord_gui::panel::ui_state::fx::ChainUi) -> Chains {
        let [a, b, c] = self.synth_effects.clone();
        [self.organ_effects.clone(), piano, a, b, c]
    }
}

/// Which layers play, where, and the tempo, as the engine was told last.
#[derive(Clone, PartialEq)]
struct Routing {
    on: [bool; ENGINE_LAYERS],
    zones: [u8; ENGINE_LAYERS],
    split: SplitCfg,
    bpm: f32,
    pedals: PianoPedals,
}

/// A piano preset of a program for a channel, or silence for it.
pub enum ProgramPiano {
    Play(Box<PianoItem>),
    Off,
}

pub struct Sections {
    pub organ: Organ,
    pub synth: Synth,
    pub split: Split,
    pub tempo: Tempo,
    pub pedals: PianoPedals,
    /// A piano channel is soloed: the organ and the synth keep still.
    pub piano_solo: bool,
    /// The LIVE channel that holds the synth, whose strip drives it (D324).
    pub synth_at: Option<usize>,
    /// The channel of the synth is muted.
    synth_mute: bool,
    /// Solo of the synth as the channel strip saw it last.
    seen_solo: bool,
    loader: PatchLoader,
    /// The sample each synth layer has in the engine.
    samples: [Option<(PatchItem, Arc<SynthSampleSound>)>; LAYERS],
    /// The sample each layer waits for.
    asked: [Option<PatchItem>; LAYERS],
    /// The preset or program that is being read, for ▲▼ in quick succession.
    coming: Option<PatchItem>,
    sent: Option<Routing>,
    pub error: Option<String>,
}

impl Sections {
    pub fn new(saved: &Saved) -> Self {
        Self {
            organ: Organ::new(saved.organ.clone()),
            synth: Synth::new(saved.synth.clone()),
            split: saved.split.clone(),
            tempo: Tempo::new(saved.tempo.bpm),
            pedals: saved.pedals,
            piano_solo: false,
            synth_at: saved.synth_at,
            synth_mute: false,
            seen_solo: false,
            loader: PatchLoader::default(),
            samples: Default::default(),
            asked: Default::default(),
            coming: None,
            sent: None,
            error: None,
        }
    }

    /// Writes the sections into the settings.
    pub fn save(&self, effects: &Effects, tab: crate::tabs::Tab) -> Saved {
        let [organ, _, a, b, c] = effects.chains.clone();
        Saved {
            organ: self.organ.state.clone(),
            synth: self.synth.state.clone(),
            split: self.split.clone(),
            tempo: Tempo::new(self.tempo.bpm),
            organ_effects: organ,
            synth_effects: [a, b, c],
            tab,
            pedals: self.pedals,
            synth_at: self.synth_at,
        }
    }

    /// Sends everything to an engine in its start state.
    pub fn resend(&mut self, effects: &Effects, audio: &AudioHandle) {
        self.sent = None;
        self.organ.resend(audio);
        self.synth.resend(audio);
        // The presets set the effects of their sections too; those in the bay are the newer ones.
        for n in (0..focus::CHAINS).filter(|n| *n != focus::PIANO) {
            effects.resend_one(n, audio);
        }
        for (i, sample) in self.samples.iter().enumerate() {
            if let Some((_, sound)) = sample {
                send_sample(i, sound, audio);
            }
        }
        self.sync(audio);
    }

    pub fn busy(&self) -> bool {
        self.loader.busy()
    }

    /// Loads `item` into its section; a sample goes to the synth layer in the hand.
    pub fn request(&mut self, item: PatchItem) {
        self.error = None;
        if item.kind == PatchKind::Sample {
            let layer = self.synth.state.focus;
            let s = &mut self.synth.state;
            // A synth made of one sample takes the name of its next one (D321).
            if layer == 0
                && s.patch
                    .as_ref()
                    .is_some_and(|p| p.kind == PatchKind::Sample)
            {
                s.patch = Some(item.clone());
            }
            self.choose_sample(layer, item);
            return;
        }
        self.coming = Some(item.clone());
        self.loader.request(Place::Section, item);
    }

    /// Layer `i` of the synth plays the sample `item` from now on.
    fn choose_sample(&mut self, i: usize, item: PatchItem) {
        self.synth.state.more[i].sample = Some(item);
        self.synth.sample_mode(i);
    }

    /// The preset or program `kind` has now, or is about to get.
    pub fn current(&self, kind: PatchKind) -> Option<&PatchItem> {
        let coming = self.coming.as_ref().filter(|c| c.kind == kind);
        coming.or(match kind {
            PatchKind::Organ => self.organ.state.patch.as_ref(),
            PatchKind::Synth => self.synth.state.patch.as_ref(),
            PatchKind::Sample => self.synth.state.more[self.synth.state.focus]
                .sample
                .as_ref(),
            PatchKind::Program => None,
        })
    }

    /// The sound before or after the one `kind` has, in its bank. After a program its neighbours
    /// are programs.
    pub fn step(&mut self, kind: PatchKind, forward: bool, sources: &Sources) {
        let now = self.current(kind).cloned();
        let kind = now.as_ref().map_or(kind, |n| n.kind);
        if let Some(next) = neighbour(&sources.patches, kind, now.as_ref(), forward) {
            self.request(next.clone());
        }
    }

    /// Per-frame step: takes over what was read and asks for samples that are missing. Returns the
    /// pianos of a program.
    pub fn poll(
        &mut self,
        sources: &mut Sources,
        effects: &mut Effects,
        audio: &AudioHandle,
    ) -> Option<ProgramPiano> {
        let mut pianos = None;
        self.synth.set_samples(&sources.patches);
        for (layer, item) in self.synth.take_samples() {
            self.choose_sample(layer, item);
        }
        while let Some(arrived) = self.loader.poll() {
            pianos = self.arrive(arrived, sources, effects, audio).or(pianos);
        }
        self.want_samples(sources, audio);
        self.split_for_zones();
        self.organ.points = self.split.active();
        self.synth.points = self.split.active();
        self.sync(audio);
        let playing = [
            self.organ.state.patch.clone(),
            self.synth.state.patch.clone(),
        ];
        let samples = self.synth.state.more.iter().map(|m| m.sample.clone());
        sources.playing = playing.into_iter().chain(samples).flatten().collect();
        pianos
    }

    /// A part of the keyboard chosen in the organ or synth bay while the split was off turns it on,
    /// and the parts chosen meanwhile go where they were meant (D317).
    fn split_for_zones(&mut self) {
        if !std::mem::take(&mut self.synth.wants_split)
            & !std::mem::take(&mut self.organ.wants_split)
        {
            return;
        }
        if self.split.ensure_on() {
            let active = self.split.active();
            for m in &mut self.synth.state.more {
                m.zone = crate::split::refit(m.zone, active);
            }
            for z in &mut self.organ.state.zones {
                *z = crate::split::refit(*z, active);
            }
            self.synth.refresh();
        }
    }

    fn arrive(
        &mut self,
        arrived: Arrived,
        sources: &Sources,
        effects: &mut Effects,
        audio: &AudioHandle,
    ) -> Option<ProgramPiano> {
        let Arrived {
            place,
            item,
            content,
        } = arrived;
        if place == Place::Section {
            self.coming = None;
        }
        let content = match content {
            Ok(content) => content,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };
        match (content, place) {
            (Content::Section(preset), _) => {
                match *preset {
                    SectionPreset::Organ(p) => self.load_organ(*p, item, effects, audio),
                    SectionPreset::Synth(p) => self.load_synth(*p, item, sources, effects, audio),
                    SectionPreset::Piano(_) => {}
                }
                None
            }
            (Content::Program(p), _) => Some(self.load_program(*p, item, sources, effects, audio)),
            (Content::Sample(sound), Place::Sample(i)) => {
                send_sample(i, &sound, audio);
                self.samples[i] = Some((item, sound));
                self.asked[i] = None;
                None
            }
            (Content::Sample(_), Place::Section) => None,
        }
    }

    fn load_organ(
        &mut self,
        sound: nord_core::cbin::OrganPresetDecoded,
        item: PatchItem,
        effects: &mut Effects,
        audio: &AudioHandle,
    ) {
        let chain = chain_of(&sound.fx);
        self.organ.load(sound, Some(item));
        self.organ.resend(audio);
        effects.set(focus::ORGAN, chain, audio);
    }

    fn load_synth(
        &mut self,
        sound: nord_core::cbin::SynthPresetDecoded,
        item: PatchItem,
        sources: &Sources,
        effects: &mut Effects,
        audio: &AudioHandle,
    ) {
        let chains = [
            chain_of(&sound.fx_a),
            chain_of(&sound.fx_b),
            chain_of(&sound.fx_c),
        ];
        self.synth.load(sound, Some(item));
        self.find_samples(sources);
        self.synth.refresh();
        self.synth.resend(audio);
        for (n, chain) in focus::SYNTH.zip(chains) {
            effects.set(n, chain, audio);
        }
    }

    /// Looks the samples of the preset up in the library, by the hash of their names.
    fn find_samples(&mut self, sources: &Sources) {
        for i in 0..LAYERS {
            let dec = self.synth.state.layer(i);
            let (id, heard) = (dec.sample_id, dec.osc_mode == SynthOscMode::Sample);
            let mut samples = sources
                .patches
                .iter()
                .filter(|p| p.kind == PatchKind::Sample);
            let hit = samples
                .find(|p| nord_name_hash_matches(&p.stem, id))
                .cloned();
            if hit.is_none() && heard && dec.enabled {
                let letter = ["A", "B", "C"][i];
                self.error = Some(format!(
                    "Layer {letter} plays a sample that is not in the library: add its bank"
                ));
            }
            self.synth.state.more[i].sample = hit;
        }
    }

    /// Everything of a program: both sections, the split, the tempo, and the pianos for the caller.
    fn load_program(
        &mut self,
        p: ProgramDecoded,
        item: PatchItem,
        sources: &Sources,
        effects: &mut Effects,
        audio: &AudioHandle,
    ) -> ProgramPiano {
        let mut p = p;
        apply_scene(&mut p);
        let mask = p.global.scene_1_mask;
        let plays = |n: usize| mask & (1 << n) != 0;
        self.split = Split::of_program(&p.global);
        let points = self.split.active();
        let zones = p.global.kb_zone.map(|code| zone_leds_for(code, points));
        self.split.piano = zones[PIANO]
            | if plays(PIANO + 1) {
                zones[PIANO + 1]
            } else {
                0
            };
        self.tempo = Tempo::new(p.global.tempo_bpm);
        let mut piano = programs::piano(&p, &item);

        self.load_organ(p.organ, item.clone(), effects, audio);
        let organ = &mut self.organ.state;
        organ.on = plays(0) || plays(1);
        (organ.zones[0], organ.zones[1]) = (zones[0], zones[1]);
        self.load_synth(p.synth, item.clone(), sources, effects, audio);
        let synth = &mut self.synth.state;
        synth.on = (0..LAYERS).any(|i| plays(FIRST_SYNTH + i));
        for i in 0..LAYERS {
            synth.more[i].zone = zones[FIRST_SYNTH + i];
        }
        synth.sustain = p.global.synth_sustain.contains(&true);
        self.synth.refresh();
        (self.organ.solo, self.synth.solo) = (false, false);

        if !plays(PIANO) && !plays(PIANO + 1) {
            return ProgramPiano::Off;
        }
        if let Some(preset) = &mut piano.preset {
            let pianos = sources.items.iter().filter(|i| i.preset.is_none());
            preset.resolve(pianos.map(|i| (i.stem.as_str(), &i.location)));
        }
        ProgramPiano::Play(Box::new(piano))
    }

    /// Loads the samples of the layers that play one and do not have it.
    fn want_samples(&mut self, sources: &Sources, audio: &AudioHandle) {
        for i in 0..LAYERS {
            let dec = self.synth.state.layer(i);
            if dec.osc_mode != SynthOscMode::Sample {
                continue;
            }
            if self.synth.state.more[i].sample.is_none() && dec.sample_id == 0 {
                // Switched to samples by hand: the first one of the library, to hear something.
                let first = neighbour(&sources.patches, PatchKind::Sample, None, true);
                self.synth.state.more[i].sample = first.cloned();
                self.synth.refresh();
            }
            let Some(want) = self.synth.state.more[i].sample.clone() else {
                // The sound of another preset is not to be heard here.
                if self.samples[i].take().is_some() {
                    let (layer_idx, sound) = (i, None);
                    audio.send_command(AudioCommand::LoadSynthSample { layer_idx, sound });
                }
                continue;
            };
            let have = self.samples.iter().flatten().find(|s| s.0 == want).cloned();
            match have {
                Some(_) if self.samples[i].as_ref().is_some_and(|s| s.0 == want) => {
                    self.asked[i] = None;
                }
                Some(other) => {
                    send_sample(i, &other.1, audio);
                    self.samples[i] = Some(other);
                    self.asked[i] = None;
                }
                // This layer asked already, or another one that will share it. A sample that could
                // not be read stays asked for, so it is not tried again and again.
                None if self.asked.iter().flatten().any(|a| *a == want) => {}
                None => {
                    self.asked[i] = Some(want.clone());
                    self.loader.request(Place::Sample(i), want);
                }
            }
        }
    }

    fn routing(&self) -> Routing {
        let (organ, synth) = (&self.organ, &self.synth);
        let solo = organ.solo || synth.solo || self.piano_solo;
        let on = std::array::from_fn(|n| match n {
            0 | 1 => organ.state.plays(n) && (!solo || organ.solo),
            PIANO => !solo || self.piano_solo,
            3 => false,
            _ => {
                let plays = synth.state.plays(n - FIRST_SYNTH) && !self.synth_mute;
                plays && (!solo || synth.solo)
            }
        });
        let points = self.split.active();
        let zones = std::array::from_fn(|n| {
            let zones = match n {
                0 | 1 => organ.state.zones[n],
                2 => self.split.piano,
                3 => ALL_ZONES,
                _ => synth.state.more[n - FIRST_SYNTH].zone,
            };
            joined(zones, points)
        });
        Routing {
            on,
            zones,
            split: self.split.config(),
            bpm: self.tempo.bpm,
            pedals: self.pedals,
        }
    }

    /// Tells the engine which layers play and where, when that changed.
    pub fn sync(&mut self, audio: &AudioHandle) {
        let now = self.routing();
        let old = self.sent.as_ref();
        if old == Some(&now) {
            return;
        }
        if old.is_none_or(|o| o.split != now.split) {
            audio.send_command(AudioCommand::Program(ProgramEdit::Split(now.split)));
        }
        if old.is_none_or(|o| o.bpm != now.bpm) {
            audio.send_command(AudioCommand::Program(ProgramEdit::MasterBpm(now.bpm)));
        }
        if old.is_none_or(|o| o.pedals != now.pedals) {
            let PianoPedals { sustain, stick } = now.pedals;
            for edit in [PianoEdit::Sustped(sustain), PianoEdit::Pstick(stick)] {
                audio.send_command(AudioCommand::Piano(edit));
            }
        }
        for n in 0..ENGINE_LAYERS {
            let leds = now.zones[n];
            if old.is_none_or(|o| o.zones[n] != leds) {
                let layer = n as u8;
                audio.send_command(match n {
                    0 | 1 => AudioCommand::Organ(OrganEdit::Zone { layer, leds }),
                    2 | 3 => AudioCommand::Piano(PianoEdit::Zone {
                        layer: layer - 2,
                        leds,
                    }),
                    _ => AudioCommand::Synth(SynthEdit::Zone {
                        layer: layer - FIRST_SYNTH as u8,
                        leds,
                    }),
                });
            }
            if old.is_none_or(|o| o.on[n] != now.on[n]) {
                audio.send_command(AudioCommand::SetLayerActive(n, now.on[n]));
            }
        }
        self.sent = Some(now);
    }
}

fn send_sample(layer_idx: usize, sound: &Arc<SynthSampleSound>, audio: &AudioHandle) {
    let sound = Some(Arc::clone(sound));
    audio.send_command(AudioCommand::LoadSynthSample { layer_idx, sound });
}

#[path = "sections_channel.rs"]
mod channel;
#[path = "sections_empty.rs"]
mod empty;
#[path = "sections_sample.rs"]
mod sample;

#[cfg(test)]
#[path = "sections_tests.rs"]
pub mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn engine_layers_are_organ_piano_then_synth_and_the_pedal_starts_as_an_engine_has_it() {
        assert_eq!(PIANO + 2, FIRST_SYNTH);
        assert_eq!(FIRST_SYNTH + LAYERS, ENGINE_LAYERS);
        let p = PianoPedals::default();
        assert!(p.sustain && !p.stick);
        assert_eq!(
            Saved::default().chains(Default::default()).len(),
            2 + LAYERS
        );
    }
}
