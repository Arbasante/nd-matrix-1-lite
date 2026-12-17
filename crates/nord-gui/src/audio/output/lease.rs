//! Lends the audio callback (with the engine in it) to a stream and gets it back when the stream
//! closes, so a change of device or buffer keeps the engine as it is, sounding notes included.

use super::super::callback::AudioCallback;
use crossbeam_channel::Sender;

/// The callback on loan. Dropping it, which a stream does on its way out, sends it home.
pub(super) struct Lease {
    callback: Option<Box<AudioCallback>>,
    home: Sender<Box<AudioCallback>>,
}

impl Lease {
    pub fn new(callback: Box<AudioCallback>, home: Sender<Box<AudioCallback>>) -> Self {
        let callback = Some(callback);
        Self { callback, home }
    }

    /// Fills one device buffer; see [`AudioCallback::run`].
    pub fn run<S>(&mut self, data: &mut [S], write: fn(usize, f32, f32, &mut [S])) {
        if let Some(cb) = &mut self.callback {
            cb.run(data, write);
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(cb) = self.callback.take() {
            let _ = self.home.send(cb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{render_frame_to_f32, standalone_engine, AudioHandle};
    use super::*;
    use crossbeam_channel::unbounded;
    use nord_core::midi::MidiEvent;
    use std::sync::Arc;

    #[test]
    fn the_engine_comes_home_and_goes_on_sounding_in_the_next_stream() {
        let (audio, rx) = AudioHandle::new();
        let engine = standalone_engine(48_000.0);
        let cb = AudioCallback::new(engine, rx, 2, Arc::clone(audio.meter()));
        let (home, returned) = unbounded();
        let mut first = Lease::new(Box::new(cb.with_thread_boost(false)), home.clone());
        audio.send_midi(MidiEvent::NoteOn {
            channel: 0,
            note: 60,
            velocity: 110,
        });
        let mut data = [0.0f32; 4800];
        first.run(&mut data, render_frame_to_f32);
        assert!(returned.try_recv().is_err(), "still on loan");
        drop(first);
        let mut cb = returned.try_recv().expect("home");
        // Four channels now: the note goes on, on the first two.
        cb.enter_stream(4);
        let mut second = Lease::new(cb, home);
        let mut data = [0.0f32; 4800];
        second.run(&mut data, render_frame_to_f32);
        let peak = data.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 1e-3, "{peak}");
    }
}
