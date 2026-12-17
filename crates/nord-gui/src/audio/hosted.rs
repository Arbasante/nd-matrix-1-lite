//! The engine inside a host (a DAW): the host calls for audio and brings the notes, so there is no
//! sound card, no MIDI port and no stream here. Window and engine talk through the same
//! [`AudioHandle`] and [`AudioOutput`] as in the standalone program.

use super::callback::AudioCallback;
use super::garbage::{spawn_reaper, Bin};
use super::output::{AudioOutput, OutputSetup};
use super::{priority, standalone_engine, AudioCommand, AudioHandle};
use crossbeam_channel::Receiver;
use nord_core::midi::MidiEvent;
use std::sync::Arc;

/// Stack of the thread that builds an engine. ASSUMED: the engine is a large value on its way to the
/// heap, and the thread of a host may have 1 MB only.
const STACK: usize = 32 << 20;

/// The audio side: lives in the plugin, next to the host's audio callback.
pub struct HostedAudio {
    audio: AudioHandle,
    out: AudioOutput,
    rx: Receiver<AudioCommand>,
    bin: Bin,
    playing: Option<Box<AudioCallback>>,
    rate: u32,
}

impl Default for HostedAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl HostedAudio {
    /// Without an engine and without threads, so a host that only looks at the plugin pays nothing.
    pub fn new() -> Self {
        let (audio, rx) = AudioHandle::standalone();
        Self {
            audio,
            out: AudioOutput::detached(OutputSetup::default()),
            rx,
            bin: Bin::inline(),
            playing: None,
            rate: 0,
        }
    }

    /// The window's way to the engine.
    pub fn handle(&self) -> &AudioHandle {
        &self.audio
    }

    /// Tells the window when a new engine plays (`OutputView::generation`).
    pub fn output(&self) -> &AudioOutput {
        &self.out
    }

    /// Makes ready for `rate` Hz; the engine stays while the rate does. Allocates: not for the audio
    /// callback. `false` when no engine could be built.
    pub fn start(&mut self, rate: u32) -> bool {
        if self.playing.is_some() && rate == self.rate {
            return true;
        }
        if self.playing.is_none() {
            self.bin = spawn_reaper();
        }
        let telemetry = self.audio.telemetry().cell();
        let (rx, meter) = (self.rx.clone(), Arc::clone(self.audio.meter()));
        let (control, to_audio) = (self.audio.control().cloned(), self.audio.cmd_sender.clone());
        let bin = self.bin.clone();
        let build = move || {
            let mut engine = standalone_engine(rate as f32);
            engine.attach_telemetry(telemetry);
            if let Some(link) = control {
                link.attach(rate as f32, to_audio);
            }
            let cb = AudioCallback::new(engine, rx, 2, meter)
                .with_thread_boost(false)
                .with_pool(priority::render_pool())
                .with_garbage(bin);
            Box::new(cb)
        };
        let thread = std::thread::Builder::new()
            .name("ns4-engine-build".into())
            .stack_size(STACK);
        let Some(built) = thread.spawn(build).ok().and_then(|t| t.join().ok()) else {
            return self.playing.is_some();
        };
        self.playing = Some(built);
        self.rate = rate;
        // The rate first: whoever sees the new generation builds for it.
        self.audio.meter().set_sample_rate(rate);
        self.out.renew();
        true
    }

    /// Applies what the window sent. `true` when the queue was full, so some of it may be lost
    /// (the host had stopped calling for audio): everything has to be sent again.
    pub fn drain(&mut self) -> bool {
        self.playing.as_mut().is_some_and(|cb| cb.drain())
    }

    /// Plays one event of the host.
    pub fn midi(&mut self, event: MidiEvent) {
        if let Some(cb) = &mut self.playing {
            cb.midi(event);
        }
    }

    /// Renders as many frames as the shorter side holds; silence without an engine.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        match &mut self.playing {
            Some(cb) => cb.render_to(left, right),
            None => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
    }

    /// Shows the window what plays: once at the end of a block.
    pub fn publish(&mut self) {
        if let Some(cb) = &mut self.playing {
            cb.publish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(note: u8) -> MidiEvent {
        MidiEvent::NoteOn {
            channel: 0,
            note,
            velocity: 110,
        }
    }

    fn peak(h: &mut HostedAudio) -> f32 {
        let (mut l, mut r) = ([0.0f32; 2048], [0.0f32; 2048]);
        h.render(&mut l, &mut r);
        l.iter().chain(&r).fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn a_host_gets_silence_before_the_start_and_notes_after_it() {
        let mut h = HostedAudio::new();
        h.midi(note(60));
        assert_eq!(peak(&mut h), 0.0);
        assert_eq!(h.output().snapshot().generation, 0);
        assert!(h.start(48_000));
        h.midi(note(60));
        assert!(peak(&mut h) > 1e-3);
        h.publish();
        assert!(h.handle().telemetry().latest().get().is_some());
    }

    #[test]
    fn the_engine_stays_while_the_rate_does() {
        let mut h = HostedAudio::new();
        assert!(h.start(48_000) && h.start(48_000));
        assert_eq!(h.output().snapshot().generation, 1);
        assert!(h.start(44_100));
        assert_eq!(h.output().snapshot().generation, 2);
        assert_eq!(h.handle().meter().snapshot().sample_rate, 44_100);
    }

    #[test]
    fn a_queue_that_ran_over_is_reported_once() {
        let mut h = HostedAudio::new();
        assert!(h.start(48_000));
        assert!(!h.drain());
        while h.handle().send_command(AudioCommand::SetMasterVolume(0.5)) {}
        assert!(h.drain() && !h.drain());
    }
}
