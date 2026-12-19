//! Eight piano channels in the place of Piano A (D308), for a front panel that works like a mixer.
//!
//! An engine without a rack (the full application and the plugin) is unchanged. With one
//! ([`Stage4Engine::install_piano_rack`]) every note, pedal and pitch stick message of layer Piano
//! A goes to the channels. The channels whose FX send is on take the layer's way through its FX
//! rack and fader; the others join behind the rack and keep their dry sound. A channel without a
//! sound costs nothing. Rendering allocates and locks nothing.

mod channel;
pub mod governor;
mod shed;

use super::Stage4Engine;
use crate::fx::peak_guard::PeakGuard;
use crate::piano::downstream::layer_gain;
use crate::piano::hifi::voices::VoiceGroup;
use crate::piano::{NpnoSound, PianoLayer, PianoTimbre, VelocityTouch};
use crate::render_pool::{RenderPool, MAX_CHUNK};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub(super) use channel::Buses;
use channel::{Channel, Rates};

pub const RACK_CHANNELS: usize = 8;

/// Pianos a channel can play together (D313). The second piano of channel `i` has the address
/// `i + RACK_CHANNELS` in [`PianoRack::edit`] and [`PianoRack::replace_sound`].
pub const RACK_PARTS: usize = 2;
/// Voices one pool item renders. ASSUMED: 8, so the 64 voices of one piano make 8 items, enough to
/// keep every render thread busy, while an item stays long against handing it out. `piano-hifi` of
/// `nord_core::bench` with 1 and 4 threads compares.
const VOICES_PER_ITEM: usize = 8;
/// Items of one voice pass; past it the calling thread renders the rest at once. ASSUMED: the pool
/// counts at most 255; 8 channels x 2 pianos x 8 groups = 128 fit.
const MAX_VOICE_ITEMS: usize = RACK_CHANNELS * RACK_PARTS * 8;

/// Level of a new channel. ASSUMED: the start level of Piano A in the full application.
pub const RACK_LEVEL: f32 = 0.90;

/// Time constant of a fader, pan or mute move. ASSUMED: short enough to feel immediate, long
/// enough not to click.
const MOVE_S: f32 = 0.005;

/// Fall of the channel meter. ASSUMED: about 20 dB in 0.5 s, a usual peak meter.
const METER_FALL_S: f32 = 0.22;

/// Peak of each channel after its fader, as `f32` bits; written by the audio thread.
pub type RackMeters = Arc<[AtomicU32; RACK_CHANNELS]>;

/// A change of one channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RackEdit {
    /// Fader `0..=1`, played through the layer level law.
    Level(f32),
    /// `-1` left, `0` centre, `1` right.
    Pan(f32),
    Mute(bool),
    Solo(bool),
    /// The channel goes through the layer effects; off, it passes them by.
    Fx(bool),
    Touch(VelocityTouch),
    Timbre(PianoTimbre),
    Unison(u8),
    DynComp(u8),
    Octave(i8),
    StringRes(bool),
    PedalNoise(bool),
    SoftRelease(bool),
    /// Time constant in seconds of released notes; 0 = the piano's own release.
    Release(f32),
    /// High-fidelity piano engine (D312); only a rack made with [`PianoRack::with_hifi`] has it.
    Hifi(bool),
    /// Gain of one piano of the channel in front of the fader.
    Trim(f32),
}

/// Eight pianos with level, pan, mute and solo. Make and drop it outside the audio callback.
#[derive(Debug, Clone)]
pub struct PianoRack {
    channels: Vec<Channel>,
    /// Sum of the channels through and past the effects, for one pass of the pool.
    mix: Box<[[f32; 2]]>,
    dry: Box<[[f32; 2]]>,
    rates: Rates,
    sample_rate: f32,
    meters: RackMeters,
    /// Peak guard for the master bus; after the installation the one that was there before.
    guard: Option<Box<PeakGuard>>,
    /// Most voices kept (`shed.rs`); `None`, the default, keeps them all.
    voice_cap: Option<usize>,
}

impl PianoRack {
    /// A rack whose channels start with the settings of `template` and no sound.
    pub fn new(template: &PianoLayer) -> Self {
        let buffer = || vec![[0.0f32; 2]; MAX_CHUNK].into_boxed_slice();
        let fs = template.sample_rate;
        let mut rack = Self {
            channels: (0..RACK_CHANNELS).map(|_| Channel::new(template)).collect(),
            mix: buffer(),
            dry: buffer(),
            rates: Rates {
                gain: 1.0 - (-1.0 / (MOVE_S * fs)).exp(),
                meter: (-1.0 / (METER_FALL_S * fs)).exp(),
            },
            sample_rate: fs,
            meters: Arc::new(std::array::from_fn(|_| AtomicU32::new(0))),
            guard: None,
            voice_cap: None,
        };
        rack.update_targets();
        rack
    }

    /// The rack with the high-fidelity piano engine on every channel, and the peak guard that its
    /// full level needs on the master bus.
    pub fn with_hifi(mut self) -> Self {
        self.layers_mut().for_each(PianoLayer::prepare_hifi);
        self.guard = Some(Box::new(PeakGuard::new(self.sample_rate)));
        self
    }

    /// The meters, for the thread that draws them.
    pub fn meters(&self) -> RackMeters {
        Arc::clone(&self.meters)
    }

    /// `true` when channel `i` reaches the mix: not muted, and soloed if any channel is.
    fn audible(&self, i: usize) -> bool {
        let solo = self.channels.iter().any(|c| c.solo);
        let c = &self.channels[i];
        !c.mute && (c.solo || !solo)
    }

    fn update_targets(&mut self) {
        for i in 0..self.channels.len() {
            let on = self.audible(i);
            let c = &mut self.channels[i];
            let g = if on { layer_gain(c.level, true) } else { 0.0 };
            // Balance: the centre leaves both sides at full level.
            c.target = [g * (1.0 - c.pan).min(1.0), g * (1.0 + c.pan).min(1.0)];
        }
    }

    /// Changes channel `i`, or the second piano of one (see [`RACK_PARTS`]), which has no fader,
    /// pan or buttons of its own; out of range does nothing. `Release` and `Hifi` of a channel
    /// reach both its pianos.
    pub fn edit(&mut self, i: usize, edit: RackEdit) {
        let part = i / RACK_CHANNELS;
        let Some(c) = self.channels.get_mut(i % RACK_CHANNELS) else {
            return;
        };
        if part >= RACK_PARTS {
            return;
        }
        match edit {
            RackEdit::Release(s) => c.layers.iter_mut().for_each(|l| l.set_release_tail(s)),
            RackEdit::Hifi(on) => c.layers.iter_mut().for_each(|l| l.set_hifi(on)),
            RackEdit::Trim(g) => c.trim[part] = g.clamp(0.0, 4.0),
            edit if part == 0 => c.edit(edit),
            edit => channel::edit_piano(&mut c.layers[part], edit),
        }
        self.update_targets();
    }

    /// Puts `sound` on channel `i`, or on the second piano of one, and returns the one it replaces,
    /// for the caller to free. Sounding notes fade out within a few milliseconds.
    pub fn replace_sound(
        &mut self,
        i: usize,
        sound: Option<Arc<NpnoSound>>,
    ) -> Option<Arc<NpnoSound>> {
        let part = i / RACK_CHANNELS;
        let channel = self.channels.get_mut(i % RACK_CHANNELS);
        let Some(layer) = channel.and_then(|c| c.layers.get_mut(part)) else {
            return sound;
        };
        if let Some(kind) = sound.as_ref().and_then(|s| s.category) {
            layer.category = kind;
        }
        layer.fade_voices();
        layer.replace_sound(sound)
    }

    /// Starts `note` on every channel that has a sound and is heard. A silenced channel starts
    /// none, so it costs no voices.
    pub(super) fn note_on(&mut self, note: u8, velocity: u8, gain: f32) {
        for i in 0..self.channels.len() {
            let on = self.audible(i);
            let c = &mut self.channels[i];
            for layer in c.layers.iter_mut().filter(|l| on && l.sound.is_some()) {
                layer.note_on_with_gain(note, velocity, gain);
            }
        }
    }

    pub(super) fn note_off(&mut self, note: u8) {
        self.layers_mut().for_each(|l| l.note_off(note));
    }

    /// The pianos of every channel, for settings they share.
    pub fn layers_mut(&mut self) -> impl Iterator<Item = &mut PianoLayer> {
        self.channels.iter_mut().flat_map(|c| &mut c.layers)
    }

    /// Number of voices sounding on all channels.
    pub fn active_voice_count(&self) -> usize {
        let layers = self.channels.iter().flat_map(|c| &c.layers);
        layers.map(PianoLayer::active_voice_count).sum()
    }

    /// Mix of one frame.
    pub(super) fn render_frame(&mut self) -> Buses {
        self.keep_to_cap();
        let rates = self.rates;
        let zero = Buses::default();
        self.channels
            .iter_mut()
            .fold(zero, |acc, c| acc + c.render_frame(rates))
    }

    /// Mix of `n` frames (at most [`MAX_CHUNK`]), the channels spread over `pool`. Same bits as `n`
    /// calls of [`Self::render_frame`]. Returns the share for the effects; [`Self::dry`] has the rest.
    pub(super) fn render_block(&mut self, pool: &mut RenderPool, n: usize) -> &[[f32; 2]] {
        self.keep_to_cap();
        self.render_voices(pool, n);
        struct Task<'a>(&'a mut Channel, Rates, usize);
        let mut channels = self.channels.iter_mut();
        let rates = self.rates;
        let mut tasks: [Task; RACK_CHANNELS] =
            std::array::from_fn(|_| Task(channels.next().expect("eight channels"), rates, n));
        pool.run(&mut tasks, |Task(c, rates, n)| {
            c.render_block(*rates, *n);
        });
        for i in 0..n {
            let zero = Buses::default();
            let sum = self.channels.iter().fold(zero, |acc, c| acc + c.out[i]);
            (self.mix[i], self.dry[i]) = (sum.fx, sum.dry);
        }
        &self.mix[..n]
    }

    /// The voices of every high-fidelity piano that plays, spread over `pool` in groups, ahead of
    /// the channels, which then only add them up (`piano/hifi/voices.rs`). Without this, one piano
    /// with the pedal down was one thread with up to 64 voices on it.
    fn render_voices(&mut self, pool: &mut RenderPool, n: usize) {
        let mut items: [Option<VoiceGroup>; MAX_VOICE_ITEMS] = std::array::from_fn(|_| None);
        let mut count = 0;
        // The channels that render their layers at all (`Channel::render_block`).
        let playing = self.channels.iter_mut().filter(|c| !c.idle());
        for layer in playing.flat_map(|c| c.layers.iter_mut()) {
            let Some(work) = layer.voice_work(n) else {
                continue;
            };
            for mut group in work.groups(VOICES_PER_ITEM) {
                match items.get_mut(count) {
                    Some(slot) => *slot = Some(group),
                    None => group.render(),
                }
                count += 1;
            }
        }
        let count = count.min(MAX_VOICE_ITEMS);
        pool.run(&mut items[..count], |g| {
            if let Some(g) = g {
                g.render();
            }
        });
    }

    /// Frame `i` of the last [`Self::render_block`] past the effects.
    pub(super) fn dry(&self, i: usize) -> [f32; 2] {
        self.dry[i]
    }

    pub(super) fn publish_meters(&self) {
        for (cell, c) in self.meters.iter().zip(&self.channels) {
            cell.store(c.peak.to_bits(), Ordering::Relaxed);
        }
    }
}

impl Stage4Engine {
    /// Puts `rack` in the place of Piano A and returns a rack that was there before. The layer
    /// fader goes to full: the channel faders set the levels.
    pub fn install_piano_rack(&mut self, mut rack: Box<PianoRack>) -> Option<Box<PianoRack>> {
        self.layer_levels[crate::morph::LayerId::PianoA as usize].base = 1.0;
        if let Some(guard) = rack.guard.take() {
            rack.guard = self.master_bus.guard_peaks(guard);
        }
        let old = self.piano_rack.replace(rack);
        self.refresh_pedal_routing();
        old
    }

    pub fn piano_rack_mut(&mut self) -> Option<&mut PianoRack> {
        self.piano_rack.as_deref_mut()
    }

    /// Piano A, Piano B and the pianos of the rack.
    pub(super) fn pianos_mut(&mut self) -> impl Iterator<Item = &mut PianoLayer> {
        let rack = self.piano_rack.as_deref_mut();
        [&mut *self.piano_a, &mut *self.piano_b]
            .into_iter()
            .chain(rack.into_iter().flat_map(PianoRack::layers_mut))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod addresses {
    use super::*;

    #[test]
    fn a_second_piano_has_the_address_of_its_channel_plus_eight() {
        let mut rack = PianoRack::new(&PianoLayer::new(48_000.0));
        rack.edit(2, RackEdit::Octave(1));
        rack.edit(2 + RACK_CHANNELS, RackEdit::Octave(-1));
        rack.edit(2 + RACK_PARTS * RACK_CHANNELS, RackEdit::Octave(2));
        let octaves: Vec<i8> = rack.layers_mut().map(|l| l.octave_shift).collect();
        assert_eq!(octaves[4..6], [1, -1]);
        assert_eq!(octaves.iter().filter(|o| **o != 0).count(), 2);
    }
}
