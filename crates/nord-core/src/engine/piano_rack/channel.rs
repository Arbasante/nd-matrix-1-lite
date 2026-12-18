//! One channel of the rack: up to two pianos, their gain, meter and the way to the effects.

use super::{RackEdit, RACK_LEVEL, RACK_PARTS};
use crate::piano::PianoLayer;
use crate::render_pool::MAX_CHUNK;

#[derive(Debug, Clone)]
pub(super) struct Channel {
    /// The piano, and the one a layered preset plays with it (D313).
    pub layers: [PianoLayer; RACK_PARTS],
    /// Gain of each piano in front of the fader.
    pub trim: [f32; RACK_PARTS],
    pub level: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    fx: bool,
    /// Share that goes to the effects now; moves to 1 or 0 with `fx`.
    send: f32,
    /// Left and right gain now, and where they move to.
    gain: [f32; 2],
    pub target: [f32; 2],
    pub peak: f32,
    /// Frames of one piano and of the channel, for one pass of the pool.
    raw: Box<[[f32; 2]]>,
    pub out: Box<[Buses]>,
}

/// Stereo frames of the two ways a channel can take.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(in crate::engine) struct Buses {
    /// Through the layer effects.
    pub fx: [f32; 2],
    /// Past them.
    pub dry: [f32; 2],
}

impl std::ops::Add for Buses {
    type Output = Self;

    fn add(self, o: Self) -> Self {
        let sum = |a: [f32; 2], b: [f32; 2]| [a[0] + b[0], a[1] + b[1]];
        Self {
            fx: sum(self.fx, o.fx),
            dry: sum(self.dry, o.dry),
        }
    }
}

/// Coefficients of one sample rate.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rates {
    pub gain: f32,
    pub meter: f32,
}

/// Changes a setting of one piano; the edits of a channel do nothing here.
pub(super) fn edit_piano(layer: &mut PianoLayer, edit: RackEdit) {
    match edit {
        RackEdit::Touch(t) => layer.touch = t,
        RackEdit::Timbre(t) => layer.timbre = t,
        RackEdit::Unison(n) => layer.unison = n.min(3),
        RackEdit::DynComp(n) => layer.dyn_comp = n.min(3),
        RackEdit::Octave(n) => layer.octave_shift = n.clamp(-2, 2),
        RackEdit::StringRes(on) => layer.string_resonance_enabled = on,
        RackEdit::PedalNoise(on) => layer.pedal_noise_enabled = on,
        RackEdit::SoftRelease(on) => layer.soft_release = on,
        _ => {}
    }
}

impl Channel {
    /// A channel without a sound and with the settings of `template`.
    pub fn new(template: &PianoLayer) -> Self {
        let mut layer = template.clone();
        layer.set_sound(None);
        Self {
            layers: std::array::from_fn(|_| layer.clone()),
            trim: [1.0; RACK_PARTS],
            level: RACK_LEVEL,
            pan: 0.0,
            mute: false,
            solo: false,
            fx: true,
            send: 1.0,
            gain: [0.0; 2],
            target: [0.0; 2],
            peak: 0.0,
            raw: vec![[0.0; 2]; MAX_CHUNK].into_boxed_slice(),
            out: vec![Buses::default(); MAX_CHUNK].into_boxed_slice(),
        }
    }

    /// Changes the channel or its first piano.
    pub fn edit(&mut self, edit: RackEdit) {
        match edit {
            RackEdit::Level(v) => self.level = v.clamp(0.0, 1.0),
            RackEdit::Pan(v) => self.pan = v.clamp(-1.0, 1.0),
            RackEdit::Mute(on) => self.mute = on,
            RackEdit::Solo(on) => self.solo = on,
            RackEdit::Fx(on) => self.fx = on,
            edit => edit_piano(&mut self.layers[0], edit),
        }
    }

    pub(super) fn idle(&self) -> bool {
        self.layers.iter().all(PianoLayer::is_idle)
    }

    pub fn render_frame(&mut self, rates: Rates) -> Buses {
        if self.idle() {
            self.peak = 0.0;
            return Buses::default();
        }
        let mut sum = [0.0; 2];
        for (layer, trim) in self.layers.iter_mut().zip(self.trim) {
            if !layer.is_idle() {
                let x = layer.render_frame();
                sum = [sum[0] + x[0] * trim, sum[1] + x[1] * trim];
            }
        }
        self.mix_frame(sum, rates)
    }

    /// `n` frames into `out`, the same bits as `n` calls of [`Self::render_frame`].
    pub fn render_block(&mut self, rates: Rates, n: usize) {
        self.out[..n].fill(Buses::default());
        if self.idle() {
            self.peak = 0.0;
            return;
        }
        for (layer, trim) in self.layers.iter_mut().zip(self.trim) {
            if layer.sound.is_none() {
                // A sound taken off fades within the block, so frame by frame like the other way.
                for o in &mut self.out[..n] {
                    if !layer.is_idle() {
                        let x = layer.render_frame();
                        o.dry = [o.dry[0] + x[0] * trim, o.dry[1] + x[1] * trim];
                    }
                }
                continue;
            }
            layer.render_block(&mut self.raw[..n]);
            for (o, x) in self.out[..n].iter_mut().zip(&self.raw[..n]) {
                o.dry = [o.dry[0] + x[0] * trim, o.dry[1] + x[1] * trim];
            }
        }
        for i in 0..n {
            self.out[i] = self.mix_frame(self.out[i].dry, rates);
        }
    }

    /// Gain, meter and effects send of one frame.
    #[inline]
    fn mix_frame(&mut self, dry: [f32; 2], rates: Rates) -> Buses {
        let out: [f32; 2] = std::array::from_fn(|c| {
            self.gain[c] += rates.gain * (self.target[c] - self.gain[c]);
            dry[c] * self.gain[c]
        });
        self.peak = (self.peak * rates.meter)
            .max(out[0].abs())
            .max(out[1].abs());
        let goal = if self.fx { 1.0 } else { 0.0 };
        self.send += rates.gain * (goal - self.send);
        if (goal - self.send).abs() < 1e-4 {
            self.send = goal;
        }
        Buses {
            fx: out.map(|x| x * self.send),
            dry: out.map(|x| x * (1.0 - self.send)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buses_add_side_by_side() {
        let a = Buses {
            fx: [1.0, 2.0],
            dry: [3.0, 4.0],
        };
        let sum = a + a;
        assert_eq!((sum.fx, sum.dry), ([2.0, 4.0], [6.0, 8.0]));
    }

    #[test]
    fn a_piano_ignores_the_edits_of_a_channel() {
        let mut layer = PianoLayer::new(48_000.0);
        edit_piano(&mut layer, RackEdit::Mute(true));
        edit_piano(&mut layer, RackEdit::Octave(9));
        assert_eq!(layer.octave_shift, 2);
        let mut c = Channel::new(&layer);
        c.edit(RackEdit::Octave(-1));
        let octaves = c.layers.each_ref().map(|l| l.octave_shift);
        assert_eq!(octaves, [-1, 2]);
        assert!(
            c.idle()
                && c.render_frame(Rates {
                    gain: 1.0,
                    meter: 0.0
                }) == Buses::default()
        );
    }
}
