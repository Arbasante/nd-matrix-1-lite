//! Block render of `Stage4Engine` over a [`RenderPool`] (D305).
//!
//! A pass runs the per-frame control work, lets the pool render every layer with its FX rack into
//! a buffer of its own, and mixes the buffers frame by frame in the serial order. Between two MIDI
//! events the layers share no state, so the output equals [`Stage4Engine::render_frame_multi`] bit
//! for bit (`tests::the_pool_renders_the_same_bits`).

use super::mix::MixPlan;
use super::*;
use crate::render_pool::{RenderPool, LAYERS, MAX_CHUNK};

/// Passes shorter than this run on the calling thread.
///
/// ASSUMED: at 16 frames the wake-up of the workers costs about what they save.
const MIN_CHUNK: usize = 16;

enum Source<'a> {
    Organ(&'a mut OrganLayer),
    Piano(&'a mut PianoLayer),
    Synth(&'a mut SynthLayer),
    /// Frames the piano rack has already rendered.
    Ready(std::slice::Iter<'a, [f32; 2]>),
}

/// One layer of a pass: all it reads and writes.
struct LayerTask<'a> {
    source: Source<'a>,
    /// Swell gain between the source and the rack.
    swell: f32,
    fx: &'a mut LayerFxChain,
    ctrl: &'a MorphControllers,
    bpm: f32,
    out: &'a mut [[f32; 2]],
}

impl LayerTask<'_> {
    fn render(&mut self) {
        for out in self.out.iter_mut() {
            let mut raw = match &mut self.source {
                Source::Organ(l) => l.render_frame(),
                Source::Piano(l) => l.render_frame(),
                Source::Synth(l) => l.render_frame(),
                Source::Ready(frames) => frames.next().copied().unwrap_or_default(),
            };
            if self.swell != 1.0 {
                raw = raw.map(|x| x * self.swell);
            }
            self.fx.apply_morph(self.ctrl);
            *out = self.fx.process_frame_with_bpm(raw, self.bpm);
        }
    }
}

impl Stage4Engine {
    /// Renders `frames` frames of all four outputs on `pool`, passing each to `sink(index, frame)`
    /// in order. Same bits as calling [`Self::render_frame_multi`] `frames` times. Allocation free.
    pub fn render_frames(
        &mut self,
        pool: &mut RenderPool,
        frames: usize,
        mut sink: impl FnMut(usize, [f32; 4]),
    ) {
        let mut at = 0;
        while at < frames {
            let n = (frames - at)
                .min(MAX_CHUNK)
                .min(self.organ_trigger.frames_before_next_note());
            if pool.threads() == 1 || n < MIN_CHUNK {
                for i in at..at + n {
                    sink(i, self.render_frame_multi());
                }
            } else {
                self.render_pass(pool, n, |i, f| sink(at + i, f));
            }
            at += n;
        }
    }

    /// [`Self::process_block_multi`] on a pool.
    pub fn process_block_pooled(&mut self, pool: &mut RenderPool, out: [&mut [f32]; 4]) {
        let frames = out.iter().map(|o| o.len()).min().unwrap_or(0);
        self.begin_block();
        self.render_frames(pool, frames, |i, f| {
            out[0][i] = f[0];
            out[1][i] = f[1];
            out[2][i] = f[2];
            out[3][i] = f[3];
        });
        self.publish_telemetry();
    }

    /// `n` frames, at most [`MAX_CHUNK`], in which no delayed organ note starts after the first.
    fn render_pass(
        &mut self,
        pool: &mut RenderPool,
        n: usize,
        mut sink: impl FnMut(usize, [f32; 4]),
    ) {
        let ctrl = self.begin_frame();
        for _ in 1..n {
            self.tick_clocks();
        }
        let plan = MixPlan::new(self, &ctrl);

        let mut buffers = std::mem::take(&mut pool.buffers);
        self.render_layers(pool, &mut buffers, n, &ctrl);
        let frame = |i| -> [[f32; 2]; LAYERS] { std::array::from_fn(|l| buffers[l][i]) };
        for i in 0..n {
            let dry = self.piano_rack.as_ref().map(|rack| rack.dry(i));
            sink(i, self.mix_outputs(frame(i), dry, &plan, &ctrl));
        }
        pool.buffers = buffers;
    }

    fn render_layers(
        &mut self,
        pool: &mut RenderPool,
        buffers: &mut [[[f32; 2]; MAX_CHUNK]],
        n: usize,
        ctrl: &MorphControllers,
    ) {
        let swell = self.organ_swell_gains();
        let bpm = self.master_clock.bpm;
        // The rack goes first: its channels are items of their own.
        let piano_a = match &mut self.piano_rack {
            Some(rack) => Source::Ready(rack.render_block(pool, n).iter()),
            None => Source::Piano(&mut self.piano_a),
        };
        let sources = [
            Source::Organ(&mut self.organ_a),
            Source::Organ(&mut self.organ_b),
            piano_a,
            Source::Piano(&mut self.piano_b),
            Source::Synth(&mut self.synth_a),
            Source::Synth(&mut self.synth_b),
            Source::Synth(&mut self.synth_c),
        ];
        let mut racks = self.fx_chains.iter_mut();
        let mut outs = buffers.iter_mut();
        let mut swell = swell.into_iter();
        let mut tasks = sources.map(|source| LayerTask {
            source,
            swell: swell.next().unwrap_or(1.0),
            fx: racks.next().expect("one FX rack per layer"),
            ctrl,
            bpm,
            out: &mut outs.next().expect("one buffer per layer")[..n],
        });
        pool.run(&mut tasks, LayerTask::render);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{press_all_keys, typical_engine, worst_case_engine};

    fn cc(e: &mut Stage4Engine, controller: u8, value: u8) {
        e.handle_midi(MidiEvent::ControlChange {
            channel: 0,
            controller,
            value,
        });
    }

    /// Renders `engine` frame by frame and on a pool, with the same events between blocks of
    /// uneven length, and compares the bits of every output and the master clock.
    fn assert_same(engine: Stage4Engine, threads: usize) {
        let (mut a, mut b) = (engine.clone(), engine);
        let mut pool = RenderPool::new(threads, || {});
        let mut peak = 0.0f32;
        for (block, frames) in [128usize, 1, 300, 15, 64, 513, 17, 256, 40, 128]
            .into_iter()
            .enumerate()
        {
            for e in [&mut a, &mut b] {
                cc(e, crate::midi::cc::MOD_WHEEL, block as u8 * 12);
                let note = 40 + block as u8 * 3;
                e.handle_midi(MidiEvent::NoteOff {
                    channel: 0,
                    note,
                    velocity: 0,
                });
                e.handle_midi(MidiEvent::NoteOn {
                    channel: 0,
                    note: note + 1,
                    velocity: 90,
                });
            }
            let mut seen = 0;
            b.render_frames(&mut pool, frames, |i, f| {
                assert_eq!(i, seen, "frames arrive in order");
                seen += 1;
                let want = a.render_frame_multi();
                assert_eq!(
                    f.map(f32::to_bits),
                    want.map(f32::to_bits),
                    "block {block}, frame {i}"
                );
                peak = f.iter().fold(peak, |m, x| m.max(x.abs()));
            });
            assert_eq!(seen, frames);
            assert_eq!(a.master_clock.beat_phase, b.master_clock.beat_phase);
        }
        assert!(peak > 0.0, "the comparison was silent");
    }

    #[test]
    fn the_pool_renders_the_same_bits() {
        let mut worst = worst_case_engine(48_000.0);
        press_all_keys(&mut worst);
        for threads in [1, 2, 4] {
            assert_same(worst.clone(), threads);
            assert_same(typical_engine(48_000.0), threads);
        }
    }

    #[test]
    fn swell_morph_rotary_and_global_reverb_render_the_same_bits() {
        let mut e = worst_case_engine(48_000.0);
        e.set_swell_pedal(0.4);
        e.layer_levels[2].delta_wheel = -0.5;
        e.synth_cutoff_morph[0].delta_wheel = 0.4;
        e.synth_morph[1].resonance.delta_wheel = 0.5;
        e.fx_chains[4].morph.mod1_rate.delta_wheel = 0.5;
        e.fx_chains[3].amp_cabinet = AmpCabinet::ToRotary;
        e.fx_chains[5].amp_cabinet = AmpCabinet::ToRotary;
        e.fx_sharing.reverb_global = Some(2);
        e.apply_fx_sharing();
        assert_same(e, 4);
    }

    #[test]
    fn delayed_organ_notes_start_on_the_same_frame() {
        let mut e = Stage4Engine::new(48_000.0);
        e.organ_trigger.point = TriggerPoint::Low;
        assert_same(e, 4);
    }

    #[test]
    fn the_pooled_block_equals_the_serial_block() {
        let (mut a, mut b) = (typical_engine(48_000.0), typical_engine(48_000.0));
        let mut pool = RenderPool::new(3, || {});
        let (mut x, mut y) = ([[0.0f32; 128]; 4], [[0.0f32; 128]; 4]);
        for _ in 0..4 {
            a.process_block_multi(x.each_mut().map(|c| &mut c[..]));
            b.process_block_pooled(&mut pool, y.each_mut().map(|c| &mut c[..]));
            assert_eq!(x, y);
        }
    }
}
