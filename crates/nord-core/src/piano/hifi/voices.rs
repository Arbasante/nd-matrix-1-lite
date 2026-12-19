//! The voices of the high-fidelity engine one by one, so a pool can render them side by side.
//!
//! Within a block a voice reads its strokes, the damper lift and its own state, and writes only its
//! own state: voices are independent. Each writes its output into a buffer of its own
//! ([`render_voice`]); the layer then adds the buffers in voice order (`render.rs`), the same
//! additions in the same order as adding each voice frame by frame, so the output has the same bits
//! whether the voices ran on one thread or on several (`engine/piano_rack` tests).
//!
//! A piano with the pedal down sounds up to [`MAX_PIANO_VOICES`] voices, and the pool hands out
//! whole layers: without this split, one piano was one thread however many cores there are.

use super::kernel::Kernel;
use super::read::{add, Run, Weights};
use super::Hifi;
use crate::piano::{downstream, key_up_level::LevelFollower, NpnoSound, PianoLayer, PianoVoice};
use crate::render_pool::MAX_CHUNK;

/// Envelope at which a voice ends, as in the default engine (-80 dB).
pub(super) const SILENT: f32 = 1e-4;

/// What the voices of a block share, fixed at its start.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Block {
    /// Frames of the block; 0 before the first.
    pub frames: usize,
    bend: f64,
    /// Pitch ratio of the second string of UNISON.
    unison: Option<f64>,
    follow: f32,
    recorded: bool,
    scale: f32,
    tail_s: f32,
    sample_rate: f32,
}

impl PianoLayer {
    /// The block parameters of the voices, from the layer's settings now.
    pub(super) fn voice_block(&self, frames: usize) -> Block {
        let unison = match self.unison {
            0 => None,
            1 => Some(3.5),
            2 => Some(7.0),
            _ => Some(11.5),
        };
        Block {
            frames,
            bend: self.bend_ratio,
            unison: unison.map(|cents: f64| (cents / 1200.0).exp2()),
            follow: LevelFollower::coefficient(self.sample_rate),
            recorded: self.is_recorded(),
            scale: downstream::receiver_path_sample_scale(),
            tail_s: self.release_tail_s,
            sample_rate: self.sample_rate,
        }
    }

    /// Starts a block of `n` frames whose voices the caller renders, on a pool for instance; the
    /// next [`Self::render_block`] of `n` frames then only adds them up. `None` when the layer
    /// renders its voices itself: the default engine, no sound, or `n` outside `1..=MAX_CHUNK`.
    pub fn voice_work(&mut self, n: usize) -> Option<VoiceWork<'_>> {
        if !self.hifi_on() || self.sound.is_none() || n == 0 || n > MAX_CHUNK {
            return None;
        }
        let mut h = self.hifi.take()?;
        self.begin_hifi_block(&mut h, n);
        h.ahead = true;
        self.hifi = Some(h);
        let h = self.hifi.as_deref_mut()?;
        let Hifi {
            voice_out,
            voice_len,
            block,
            lifts,
            ..
        } = h;
        Some(VoiceWork {
            voices: &mut self.voices,
            out: &mut voice_out[..],
            len: &mut voice_len[..],
            sound: self.sound.as_deref(),
            block,
            lifts: &lifts[..n],
        })
    }
}

/// Renders voice `v` for the block into `buf` (as long as the block): its output frame by frame.
/// Returns the frames written; fewer when the voice fell silent and ended inside the block.
pub(super) fn render_voice(
    v: &mut PianoVoice,
    sound: Option<&NpnoSound>,
    b: &Block,
    lifts: &[f32],
    buf: &mut [[f32; 2]],
    weights: &mut Weights,
) -> usize {
    let step = v.sample_step * b.bend;
    let run = Run {
        bank: Kernel::shared().bank(step),
        step,
        twin: b.unison.filter(|_| !v.is_release_sample).map(|u| step * u),
        lift: lifts,
        sample_rate: b.sample_rate,
    };
    buf.fill([0.0; 2]);
    weights.clear();
    let mut sounding = false;
    for part in v.parts.iter_mut() {
        if let Some(stroke) = sound.and_then(|s| s.strokes.get(part.stroke as usize)) {
            sounding |= add(part, stroke, &run, buf, weights);
        }
    }
    // A recorded tail fades as it was recorded (`recorded.rs`).
    let fall = if b.recorded && v.is_release_sample {
        1.0
    } else {
        v.fall(b.tail_s, b.sample_rate)
    };
    let level = v.amp * v.gain * b.scale;
    let mut frames = buf.len();
    let mut loud = 0.0f32;
    for (i, f) in buf.iter_mut().enumerate() {
        let [l, r] = *f;
        if !v.releasing {
            v.follower.tick((l.abs() + r.abs()) * v.env, b.follow);
        }
        let g = level * v.env;
        v.last_out = [l * g, r * g];
        *f = v.last_out;
        loud = loud.max(f[0].abs() + f[1].abs());
        v.env *= fall;
        if v.env < SILENT {
            sounding = false;
            frames = i + 1;
            break;
        }
    }
    v.loud = loud;
    if !sounding {
        v.active = false;
        v.releasing = false;
        v.sostenuto_held = false;
    }
    frames
}

/// The voices of one layer for one block (see [`PianoLayer::voice_work`]).
pub struct VoiceWork<'a> {
    voices: &'a mut [PianoVoice],
    out: &'a mut [[[f32; 2]; MAX_CHUNK]],
    len: &'a mut [usize],
    sound: Option<&'a NpnoSound>,
    block: &'a Block,
    lifts: &'a [f32],
}

impl<'a> VoiceWork<'a> {
    /// Groups of `size` neighbouring voices, leaving out groups in which no voice sounds.
    pub fn groups(self, size: usize) -> impl Iterator<Item = VoiceGroup<'a>> {
        let Self {
            voices,
            out,
            len,
            sound,
            block,
            lifts,
        } = self;
        let size = size.max(1);
        voices
            .chunks_mut(size)
            .zip(out.chunks_mut(size))
            .zip(len.chunks_mut(size))
            .filter(|((voices, _), _)| voices.iter().any(|v| v.active))
            .map(move |((voices, out), len)| VoiceGroup {
                voices,
                out,
                len,
                sound,
                block,
                lifts,
            })
    }
}

/// Some voices of one layer, rendered by one thread.
pub struct VoiceGroup<'a> {
    voices: &'a mut [PianoVoice],
    out: &'a mut [[[f32; 2]; MAX_CHUNK]],
    len: &'a mut [usize],
    sound: Option<&'a NpnoSound>,
    block: &'a Block,
    lifts: &'a [f32],
}

impl VoiceGroup<'_> {
    /// Renders the sounding voices of the group. Allocation free.
    pub fn render(&mut self) {
        let n = self.lifts.len();
        // About 26 KB, on the stack of the thread that renders the group.
        let mut weights = Weights::new();
        let all = self.voices.iter_mut().zip(self.out.iter_mut());
        for ((v, out), len) in all.zip(self.len.iter_mut()) {
            if v.active {
                let (sound, block, lifts) = (self.sound, self.block, self.lifts);
                *len = render_voice(v, sound, block, lifts, &mut out[..n], &mut weights);
            }
        }
    }

    /// Voices in the group that sound.
    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::layer;
    use super::*;

    fn chord(p: &mut PianoLayer, notes: std::ops::Range<u8>) {
        p.set_damper_pedal(true, 100);
        notes.for_each(|n| p.note_on(n, 70 + n % 40));
    }

    #[test]
    fn voices_rendered_in_any_order_give_the_bits_of_the_layer_alone() {
        let mut alone = layer(true);
        chord(&mut alone, 40..76);
        let mut split = alone.clone();
        for n in [128usize, 37, 256, 1] {
            let (mut a, mut b) = (vec![[0.0f32; 2]; n], vec![[0.0f32; 2]; n]);
            alone.render_block(&mut a);
            let work = split.voice_work(n).expect("high fidelity with a sound");
            let mut groups: Vec<_> = work.groups(5).collect();
            assert!(groups.len() > 2, "{} groups", groups.len());
            // Threads finish in any order: render the groups backwards.
            groups.iter_mut().rev().for_each(VoiceGroup::render);
            drop(groups);
            split.render_block(&mut b);
            let bits = |x: &[[f32; 2]]| x.iter().flatten().map(|s| s.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&a), bits(&b), "block of {n}");
            assert!(a.iter().flatten().any(|s| s.abs() > 1e-3), "it sounds");
        }
        assert_eq!(alone.active_voice_count(), split.active_voice_count());
    }

    #[test]
    fn work_is_offered_only_where_the_layer_would_render_voices() {
        let mut default_engine = layer(false);
        assert!(default_engine.voice_work(64).is_none());
        let mut hifi = layer(true);
        assert!(hifi.voice_work(0).is_none() && hifi.voice_work(MAX_CHUNK + 1).is_none());
        let silent = hifi.voice_work(64).expect("work").groups(8).count();
        assert_eq!(silent, 0, "no voice sounds, no group");
        let mut hifi = layer(true);
        hifi.note_on(60, 100);
        let groups: Vec<_> = hifi.voice_work(64).expect("work").groups(8).collect();
        assert_eq!(groups.len(), 1);
        assert!(groups[0].sounding() >= 1);
        let mut none = layer(true);
        none.set_sound(None);
        assert!(none.voice_work(64).is_none());
    }
}
