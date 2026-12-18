//! High-fidelity playback of `.npno` pianos (D312). Opt-in; the default engine is unchanged.
//!
//! What the default engine does as the hardware DSP does it, this one does as the recordings allow:
//!
//! | | default | here |
//! |---|---|---|
//! | Reading between samples | 6 points, 256 phases, rounded to 13 bits | 24 points, no rounding ([`kernel`]) |
//! | Tone against velocity | jumps between the recorded strengths | moves through them ([`phase`]) |
//! | Damper pedal | half of the open-strings recording in every note | follows the pedal ([`voice`]) |
//! | A note | two voices | one voice, so twice the notes |
//! | Timbre filters | on the mono sum | on each side |
//! | Held keys | 12 fixed resonators, hardly audible | their strings ring with the other notes ([`strings`]) |
//! | Key up | one damper for all keys | by pitch, none on the top keys ([`damper`]) |
//!
//! Levels, touch curves, loops, pedals, voice stealing and the key-up sample are shared with the
//! default engine. Evidence: `docs/research/npno-hifi-engine.md`.

mod damper;
pub mod kernel;
pub mod phase;
mod read;
mod render;
mod strings;
mod voice;
pub mod voices;

#[cfg(test)]
mod tests;

use super::{PianoLayer, MAX_PIANO_VOICES};
use crate::render_pool::MAX_CHUNK;

/// Most strokes of one voice: two strengths, each with the dampers down and up.
const MAX_PARTS: usize = 4;
/// Time the strings take to follow the pedal. ASSUMED: dampers leave or reach the strings within
/// a few hundredths of a second.
const LIFT_S: f32 = 0.040;

/// One stroke a voice reads.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Part {
    stroke: u32,
    /// Gain with the dampers on the strings and with the dampers lifted.
    down: f32,
    up: f32,
    /// Fall inside the sustain loop.
    env: f32,
    pos: f64,
    /// Read position of the second string of UNISON.
    twin: f64,
}

/// The strokes of one voice, stored inline.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Parts {
    items: [Part; MAX_PARTS],
    len: u8,
    /// Time constant of the released note; 0 for the one of the engine.
    release_s: f32,
    /// The note has a recording with the dampers lifted.
    open: bool,
}

impl Parts {
    fn push(&mut self, stroke: u32, down: f32, up: f32) {
        if let Some(slot) = self.items.get_mut(usize::from(self.len)) {
            *slot = Part {
                stroke,
                down,
                up,
                env: 1.0,
                ..Part::default()
            };
            self.len += 1;
        }
    }

    /// A voice that plays one stroke at its own level.
    pub(super) fn single(stroke: usize) -> Self {
        let mut parts = Self::default();
        parts.push(stroke as u32, 1.0, 1.0);
        parts
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn iter_mut(&mut self) -> std::slice::IterMut<'_, Part> {
        self.items[..usize::from(self.len)].iter_mut()
    }
}

/// State of the engine that is not in a voice.
#[derive(Debug, Clone)]
pub(super) struct Hifi {
    on: bool,
    /// How far the dampers are lifted, `0..=1`, and its smoothing.
    lift: f32,
    lift_k: f32,
    /// `lift` at each frame of the block.
    lifts: [f32; MAX_CHUNK],
    /// Output of each voice in the block and the frames it wrote (0: silent), added up in voice
    /// order (`voices.rs`).
    voice_out: [[[f32; 2]; MAX_CHUNK]; MAX_PIANO_VOICES],
    voice_len: [usize; MAX_PIANO_VOICES],
    /// What the voices of the block share; `ahead` once they were rendered by the caller.
    block: voices::Block,
    ahead: bool,
    /// Some string of a held key rings in this block.
    strings_on: bool,
    /// Reading weights of the voice being rendered here.
    weights: read::Weights,
    /// Strings of the held keys, the notes of each of those keys, and all notes, as
    /// far as they drive strings.
    strings: strings::Strings,
    own: [[f32; MAX_CHUNK]; strings::STRINGS],
    all: [f32; MAX_CHUNK],
}

impl PianoLayer {
    /// Makes room for the high-fidelity engine and switches it on. Allocates, so not for the audio
    /// thread; from then on [`Self::set_hifi`] switches.
    pub fn prepare_hifi(&mut self) {
        kernel::Kernel::shared();
        self.hifi = Some(Box::new(Hifi {
            on: true,
            lift: 0.0,
            lift_k: 1.0 - (-1.0 / (LIFT_S * self.sample_rate)).exp(),
            lifts: [0.0; MAX_CHUNK],
            voice_out: [[[0.0; 2]; MAX_CHUNK]; MAX_PIANO_VOICES],
            voice_len: [0; MAX_PIANO_VOICES],
            block: voices::Block::default(),
            ahead: false,
            strings_on: false,
            weights: read::Weights::new(),
            strings: Default::default(),
            own: [[0.0; MAX_CHUNK]; strings::STRINGS],
            all: [0.0; MAX_CHUNK],
        }));
    }

    /// Switches between the high-fidelity and the default engine; nothing happens on a layer that
    /// is not prepared. Sounding notes fade out, their voices belong to the other engine.
    pub fn set_hifi(&mut self, on: bool) {
        let Some(h) = self.hifi.as_mut().filter(|h| h.on != on) else {
            return;
        };
        h.on = on;
        self.fade_voices();
    }

    /// `true` while the high-fidelity engine plays.
    #[inline]
    pub fn hifi_on(&self) -> bool {
        self.hifi.as_ref().is_some_and(|h| h.on)
    }

    /// Renders `out.len()` frames: the same bits as that many [`Self::render_frame`] calls.
    pub fn render_block(&mut self, out: &mut [[f32; 2]]) {
        if self.hifi_on() {
            out.chunks_mut(MAX_CHUNK).for_each(|c| self.render_hifi(c));
        } else {
            for frame in out {
                *frame = self.render_frame();
            }
        }
    }
}

#[cfg(test)]
mod inline {
    use super::*;

    #[test]
    fn a_voice_takes_four_strokes_and_no_more() {
        let mut parts = Parts::default();
        assert!(parts.is_empty());
        (0..6).for_each(|i| parts.push(i, 1.0, 0.0));
        let strokes: Vec<u32> = parts.iter_mut().map(|p| p.stroke).collect();
        assert_eq!(strokes, [0, 1, 2, 3]);
        assert_eq!(Parts::single(7).items[0].up, 1.0);
    }
}
