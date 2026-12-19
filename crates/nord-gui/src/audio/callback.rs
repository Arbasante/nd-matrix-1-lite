//! The body of the CPAL output callback, free of `cpal` types so it can be tested and metered.
//!
//! Per callback: drain the command queue, render every frame, publish telemetry, then record the
//! timings and the output level in the [`AudioMeter`]. No allocation, lock or I/O here
//! (`.agents/rules/dsp-and-realtime.md`); `Instant::now` is a clock read, not a syscall that blocks.

use super::garbage::{Bin, Garbage};
use super::meter::{AudioMeter, BlockSample, BlockStats};
use super::priority::boost_current_thread;
use super::{apply_audio_command, AudioCommand};
use crossbeam_channel::Receiver;
use nord_core::bench::STANDALONE_MASTER_VOL;
use nord_core::engine::{Stage4Engine, VoiceGovernor};
use nord_core::midi::MidiEvent;
use nord_core::render_pool::{flush_denormals, RenderPool};
use std::sync::Arc;
use std::time::Instant;

/// State the audio thread owns for the life of the stream.
pub struct AudioCallback {
    engine: Stage4Engine,
    rx: Receiver<AudioCommand>,
    channels: usize,
    master_vol: f32,
    meter: Arc<AudioMeter>,
    /// The first block raises the thread priority once (`priority.rs`).
    boosted: bool,
    /// `--no-thread-boost`: leave the thread as the driver made it (comparison runs).
    boost_enabled: bool,
    last_start: Option<Instant>,
    /// Where spent program boxes and replaced sound banks go instead of being freed here.
    bin: Bin,
    /// Threads that share the layers of a block.
    pool: RenderPool,
    /// Voice cap of the piano rack from the time of each block (`VoiceGovernor`).
    governor: VoiceGovernor,
}

impl AudioCallback {
    pub fn new(
        engine: Stage4Engine,
        rx: Receiver<AudioCommand>,
        channels: usize,
        meter: Arc<AudioMeter>,
    ) -> Self {
        Self {
            engine,
            rx,
            channels: channels.max(1),
            master_vol: STANDALONE_MASTER_VOL,
            meter,
            boosted: false,
            boost_enabled: true,
            last_start: None,
            bin: Bin::inline(),
            pool: RenderPool::serial(),
            governor: VoiceGovernor::new(),
        }
    }

    /// Spreads the layers over `pool` (`priority::render_pool`); serial without it.
    pub fn with_pool(mut self, pool: RenderPool) -> Self {
        self.pool = pool;
        self
    }

    /// Routes values the callback would free to `bin` (a reaper thread), see `garbage.rs`.
    pub fn with_garbage(mut self, bin: Bin) -> Self {
        self.bin = bin;
        self
    }

    /// Switches the one-time thread boost off (`--no-thread-boost`).
    pub fn with_thread_boost(mut self, on: bool) -> Self {
        self.boost_enabled = on;
        self
    }

    /// Prepares for another stream with `channels` channels: its thread gets the boost again.
    pub fn enter_stream(&mut self, channels: usize) {
        self.channels = channels.max(1);
        self.boosted = false;
        self.last_start = None;
    }

    /// Applies the commands that wait; `true` when the queue was full, so later ones were lost.
    pub fn drain(&mut self) -> bool {
        let full = self.rx.is_full();
        while let Ok(cmd) = self.rx.try_recv() {
            apply_realtime(cmd, &mut self.engine, &mut self.master_vol, &self.bin);
        }
        full
    }

    /// Plays one event between two [`Self::render_to`] (a host tells the frame it belongs to).
    pub fn midi(&mut self, event: MidiEvent) {
        self.engine.handle_midi(event);
    }

    /// Renders into two separate sides, without the queue and the meter of [`Self::run`].
    pub fn render_to(&mut self, left: &mut [f32], right: &mut [f32]) {
        flush_denormals();
        let (vol, frames) = (self.master_vol, left.len().min(right.len()));
        self.engine
            .render_frames(&mut self.pool, frames, |i, [l, r, ..]| {
                left[i] = l * vol;
                right[i] = r * vol;
            });
    }

    /// Shows the state of the engine to the window.
    pub fn publish(&mut self) {
        self.engine.publish_telemetry();
    }

    /// Fills `data` (interleaved, `channels` wide) and records the block in the meter.
    /// `write` stores one stereo frame in the device sample format.
    pub fn run<S>(&mut self, data: &mut [S], write: fn(usize, f32, f32, &mut [S])) {
        let start = Instant::now();
        let gap_ns = self
            .last_start
            .map_or(0, |p| start.duration_since(p).as_nanos() as u64);
        self.last_start = Some(start);
        if !self.boosted {
            self.boosted = true;
            if self.boost_enabled {
                self.meter.set_boost(boost_current_thread());
            }
        }
        // The one-time boost is not part of the first block's timing.
        let t0 = Instant::now();
        // Every block, in case the driver's thread changes: effect tails must not sink into
        // denormals (`render_pool/fp_control.rs`).
        flush_denormals();
        self.drain();
        let t1 = Instant::now();
        let mut stats = BlockStats::default();
        let clamped_before = self.engine.master_bus.clamped_frames;
        let vol = self.master_vol;
        let channels = self.channels;
        let mut out = data.chunks_mut(channels);
        let frames = out.len();
        self.engine
            .render_frames(&mut self.pool, frames, |_, [l, r, ..]| {
                let (l, r) = (l * vol, r * vol);
                stats.push(l, r);
                if let Some(frame) = out.next() {
                    write(channels, l, r, frame);
                }
            });
        let t2 = Instant::now();
        self.engine.publish_telemetry();
        let t3 = Instant::now();
        let ns = |a: Instant, b: Instant| b.duration_since(a).as_nanos() as u64;
        self.govern(ns(t0, t3), frames);
        self.meter.record(BlockSample {
            frames: (data.len() / self.channels) as u32,
            total_ns: ns(t0, t3),
            drain_ns: ns(t0, t1),
            publish_ns: ns(t2, t3),
            peak: stats.peak,
            over_0db: stats.over_0db,
            gap_ns,
            clamped: (self.engine.master_bus.clamped_frames - clamped_before) as u32,
        });
    }
}

impl AudioCallback {
    /// Gives the piano rack the voice cap the time of the last block calls for, and shows it on
    /// the meter. Plain arithmetic and the rack's voice count: nothing that blocks.
    fn govern(&mut self, spent_ns: u64, frames: usize) {
        let seconds = frames as f32 / self.engine.sample_rate.max(1.0);
        let Some(rack) = self.engine.piano_rack_mut().filter(|_| seconds > 0.0) else {
            return;
        };
        let load = spent_ns as f32 * 1e-9 / seconds;
        let cap = self.governor.update(load, rack.kept_voice_count(), seconds);
        rack.set_voice_cap(cap);
        self.meter.set_voice_cap(cap);
    }
}

/// Applies one command inside the audio callback. A control operation (allocating) that reached
/// this thread despite the control link is dropped and counted, never executed here.
pub fn apply_realtime(
    cmd: AudioCommand,
    engine: &mut Stage4Engine,
    master_vol: &mut f32,
    bin: &Bin,
) {
    match cmd {
        AudioCommand::Program(e) if e.is_control_op() => {
            engine.note_retire_overflow();
            std::mem::forget(e);
        }
        // The spent box / replaced bank is freed by the reaper, not here.
        AudioCommand::LoadProgram(prog) => {
            engine.apply_program(&prog);
            bin.put(Garbage::Program(prog));
        }
        AudioCommand::LoadPianoSound { slot_b, sound } => {
            let layer = if slot_b {
                &mut engine.piano_b
            } else {
                &mut engine.piano_a
            };
            bin.put(Garbage::Piano(layer.replace_sound(sound)));
        }
        AudioCommand::InstallPianoRack(rack) => {
            bin.put(Garbage::Rack(engine.install_piano_rack(rack)));
        }
        AudioCommand::LoadRackSound { channel, sound } => {
            let old = match engine.piano_rack_mut() {
                Some(rack) => rack.replace_sound(channel, sound),
                None => sound,
            };
            bin.put(Garbage::Piano(old));
        }
        AudioCommand::LoadSynthSample { layer_idx, sound } => {
            let layer = match layer_idx {
                0 => &mut engine.synth_a,
                1 => &mut engine.synth_b,
                2 => &mut engine.synth_c,
                _ => return,
            };
            bin.put(Garbage::Synth(layer.replace_sample(sound)));
        }
        AudioCommand::SectionSound(preset) => {
            engine.set_section_sound(&preset);
            bin.put(Garbage::Section(preset));
        }
        AudioCommand::SynthSound { layer, sound } => {
            engine.set_synth_sound(layer, &sound);
            bin.put(Garbage::Patch(sound));
        }
        other => apply_audio_command(other, engine, master_vol),
    }
}

#[cfg(test)]
mod tests {
    use super::super::frame::{render_frame_to_f32, render_frame_to_i16};
    use super::super::standalone_engine;
    use super::*;

    fn callback(channels: usize) -> (AudioCallback, crossbeam_channel::Sender<AudioCommand>) {
        let (tx, rx) = crossbeam_channel::bounded(16);
        let meter = Arc::new(AudioMeter::default());
        meter.set_sample_rate(48_000);
        (
            AudioCallback::new(standalone_engine(48_000.0), rx, channels, meter),
            tx,
        )
    }

    #[test]
    fn an_overrun_caps_the_rack_voices_and_quiet_blocks_lift_the_cap() {
        let (mut cb, _tx) = callback(2);
        cb.govern(10_000_000, 128);
        assert_eq!(
            cb.meter.snapshot().voice_cap,
            None,
            "no rack, nothing to cap"
        );
        let rack = nord_core::engine::PianoRack::new(&cb.engine.piano_a).with_hifi();
        cb.engine.install_piano_rack(Box::new(rack));
        let block_ns = 2_666_667;
        cb.govern(block_ns / 2, 128);
        assert_eq!(
            cb.meter.snapshot().voice_cap,
            None,
            "half the time: every voice"
        );
        cb.govern(block_ns * 2, 128);
        let cap = cb.engine.piano_rack_mut().and_then(|r| r.voice_cap());
        assert_eq!(cap, Some(nord_core::engine::governor::MIN_CAP));
        assert_eq!(cb.meter.snapshot().voice_cap, cap.map(|c| c as u32));
        for _ in 0..48_000 {
            cb.govern(block_ns / 2, 128);
        }
        assert_eq!(cb.meter.snapshot().voice_cap, None, "quiet again: no cap");
    }

    #[test]
    fn a_callback_records_one_block_with_its_frame_count() {
        let (mut cb, _tx) = callback(2);
        let mut data = [0.0f32; 256];
        cb.run(&mut data, render_frame_to_f32);
        let s = cb.meter.snapshot();
        assert_eq!((s.blocks, s.frames), (1, 128));
        assert!(s.worst_ms > 0.0);
    }

    #[test]
    fn drained_midi_sounds_and_the_peak_is_metered() {
        let (mut cb, tx) = callback(2);
        let note = |n| {
            AudioCommand::Midi(MidiEvent::NoteOn {
                channel: 0,
                note: n,
                velocity: 120,
            })
        };
        for n in [48, 55, 60, 64, 67] {
            tx.send(note(n)).unwrap();
        }
        let mut data = [0i16; 2 * 4800];
        cb.run(&mut data, render_frame_to_i16);
        assert!(data.iter().any(|&s| s != 0), "the chord is audible");
        let s = cb.meter.snapshot();
        assert!(s.peak > 0.0 && s.peak.is_finite());
        assert!(s.worst_drain_ms > 0.0);
    }

    #[test]
    fn a_pool_writes_the_same_samples() {
        let render = |threads| {
            let (cb, tx) = callback(2);
            let mut cb = cb
                .with_thread_boost(false)
                .with_pool(RenderPool::new(threads, || {}));
            let on = MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 120,
            };
            tx.send(AudioCommand::Midi(on)).unwrap();
            let mut data = [0.0f32; 2 * 700];
            cb.run(&mut data, render_frame_to_f32);
            data.map(f32::to_bits)
        };
        let serial = render(1);
        assert!(serial.iter().any(|&b| b != 0));
        assert!(serial == render(4));
    }

    #[test]
    fn mono_and_multichannel_buffers_count_frames_not_samples() {
        let (mut cb, _tx) = callback(6);
        let mut data = [0.0f32; 6 * 64];
        cb.run(&mut data, render_frame_to_f32);
        assert_eq!(cb.meter.snapshot().frames, 64);
    }

    #[test]
    fn a_block_leaves_the_audio_thread_flushing_denormals() {
        use std::hint::black_box;
        let tiny = || black_box(black_box(1.0e-30f32) * black_box(1.0e-10f32));
        let (before, after) = std::thread::spawn(move || {
            let before = tiny();
            let (mut cb, _tx) = callback(2);
            let mut data = [0.0f32; 256];
            cb.run(&mut data, render_frame_to_f32);
            (before, tiny())
        })
        .join()
        .unwrap();
        assert!(before > 0.0, "a fresh thread keeps denormals");
        assert_eq!(after, 0.0, "effect tails cannot sink into denormals");
    }

    #[test]
    fn the_first_block_boosts_the_thread_once_and_the_opt_out_leaves_it_alone() {
        let (cb, _tx) = callback(2);
        let mut cb = cb.with_thread_boost(false);
        let mut data = [0.0f32; 256];
        cb.run(&mut data, render_frame_to_f32);
        assert_eq!(cb.meter.snapshot().boost, Default::default(), "opted out");
        // The boosted run happens on a scratch thread so the test thread keeps its priority.
        let boosted = std::thread::spawn(|| {
            let (mut cb, _tx) = callback(2);
            let mut data = [0.0f32; 256];
            cb.run(&mut data, render_frame_to_f32);
            cb.run(&mut data, render_frame_to_f32);
            cb.meter.snapshot().boost
        })
        .join()
        .unwrap();
        #[cfg(windows)]
        assert!(boosted.is_raised() && boosted.mmcss, "{boosted:?}");
        #[cfg(target_os = "linux")]
        assert_eq!(boosted.before, Some(0), "{boosted:?}");
        #[cfg(not(any(windows, target_os = "linux")))]
        assert_eq!(boosted, Default::default());
    }

    #[test]
    fn the_gap_between_callbacks_is_metered_from_the_second_block() {
        let (mut cb, _tx) = callback(2);
        let mut data = [0.0f32; 256];
        cb.run(&mut data, render_frame_to_f32);
        assert_eq!(cb.meter.snapshot().worst_gap_ms, 0.0, "no gap on the first");
        std::thread::sleep(std::time::Duration::from_millis(8));
        cb.run(&mut data, render_frame_to_f32);
        let s = cb.meter.snapshot();
        assert!(s.worst_gap_ms >= 8.0, "{}", s.worst_gap_ms);
        assert_eq!(
            s.slow_gaps, 1,
            "128 frames = 2.7 ms period, 8 ms gap is slow"
        );
    }

    #[test]
    fn spent_program_boxes_and_sound_banks_go_to_the_bin_not_the_free_list() {
        let (bin, reaper) = super::super::garbage::channel();
        let mut engine = standalone_engine(48_000.0);
        let mut vol = 0.85;
        let load = AudioCommand::LoadProgram(Box::default());
        apply_realtime(load, &mut engine, &mut vol, &bin);
        let piano = AudioCommand::LoadPianoSound {
            slot_b: true,
            sound: None,
        };
        apply_realtime(piano, &mut engine, &mut vol, &bin);
        let synth = AudioCommand::LoadSynthSample {
            layer_idx: 2,
            sound: None,
        };
        apply_realtime(synth, &mut engine, &mut vol, &bin);
        let patch = AudioCommand::SynthSound {
            layer: 1,
            sound: Arc::new(nord_core::cbin::SynthLayerDecoded {
                filter_resonance: 0.7,
                ..Default::default()
            }),
        };
        apply_realtime(patch, &mut engine, &mut vol, &bin);
        assert_eq!(engine.synth_b.resonance, 0.7);
        let mut organ = nord_core::cbin::OrganPresetDecoded::default();
        organ.drawbars_a[3] = 7;
        let organ = Arc::new(nord_core::cbin::SectionPreset::Organ(Box::new(organ)));
        let section = AudioCommand::SectionSound(organ);
        apply_realtime(section, &mut engine, &mut vol, &bin);
        assert_eq!(engine.organ_a.drawbars[3], 7);
        let got: Vec<_> = reaper.try_iter().collect();
        assert_eq!(got.len(), 5);
        assert!(matches!(got[4], Garbage::Section(_)));
        assert!(matches!(got[3], Garbage::Patch(_)));
        assert!(matches!(got[0], Garbage::Program(_)));
        assert!(matches!(got[1], Garbage::Piano(_)));
        assert!(matches!(got[2], Garbage::Synth(_)));
        // A bad layer index is ignored and queues nothing.
        let bad = AudioCommand::LoadSynthSample {
            layer_idx: 9,
            sound: None,
        };
        apply_realtime(bad, &mut engine, &mut vol, &bin);
        assert_eq!(reaper.try_iter().count(), 0);
    }
}
