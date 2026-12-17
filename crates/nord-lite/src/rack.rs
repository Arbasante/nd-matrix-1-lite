//! Puts the eight piano channels into the running engine.
//!
//! The rack needs the sample rate of the sound card, which is known once the audio thread has
//! opened it, and takes a moment to build: both happen away from the audio and the window thread.

use crossbeam_channel::{bounded, Receiver};
use nord_core::engine::{PianoRack, RackMeters};
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::{standalone_engine, AudioHandle};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Wait for the sound card before the rack is built for [`FALLBACK_RATE`]. ASSUMED: longer than
/// any driver start seen; without a sound card the window still has to work.
const DEVICE_WAIT: Duration = Duration::from_secs(5);
const FALLBACK_RATE: u32 = 48_000;
/// Stack of the building thread. ASSUMED: the engine is a large value on its way to the heap.
const STACK: usize = 32 << 20;

enum State {
    Waiting(Instant),
    Building(Receiver<Box<PianoRack>>),
    Ready(RackMeters),
}

/// Progress of the rack into the engine.
pub struct RackLink {
    state: State,
    firmware: FirmwareOptions,
}

/// A rack with the piano settings the running engine starts with, and the high-fidelity pianos.
fn build(sample_rate: f32, firmware: &FirmwareOptions) -> Box<PianoRack> {
    let mut engine = standalone_engine(sample_rate);
    firmware.apply_exact(&mut engine);
    Box::new(PianoRack::new(&engine.piano_a).with_hifi())
}

impl RackLink {
    pub fn new(firmware: FirmwareOptions) -> Self {
        Self {
            state: State::Waiting(Instant::now()),
            firmware,
        }
    }

    /// `true` once the engine has the rack.
    pub fn ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    /// `true` while the rate of the engine is unknown, so nothing was built for a wrong one.
    pub fn waiting(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }

    /// Per-frame step; returns the finished rack once, for the caller to set up and install.
    pub fn poll(&mut self, audio: &AudioHandle) -> Option<Box<PianoRack>> {
        match &self.state {
            State::Waiting(since) => {
                let rate = match audio.meter().snapshot().sample_rate {
                    0 if since.elapsed() < DEVICE_WAIT => return None,
                    0 => FALLBACK_RATE,
                    rate => rate,
                };
                let (tx, rx) = bounded(1);
                let firmware = self.firmware;
                let spawned = std::thread::Builder::new()
                    .name("ns4-lite-rack".into())
                    .stack_size(STACK)
                    .spawn(move || {
                        let _ = tx.send(build(rate as f32, &firmware));
                    });
                if spawned.is_ok() {
                    self.state = State::Building(rx);
                }
                None
            }
            State::Building(rx) => {
                let rack = rx.try_recv().ok()?;
                self.state = State::Ready(rack.meters());
                Some(rack)
            }
            State::Ready(_) => None,
        }
    }

    /// Peak of channel `i` after its fader (full scale 1.0).
    pub fn peak(&self, i: usize) -> f32 {
        match &self.state {
            State::Ready(m) => m
                .get(i)
                .map_or(0.0, |p| f32::from_bits(p.load(Ordering::Relaxed))),
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rack_waits_for_the_sound_card_and_arrives_once() {
        let (audio, _rx) = AudioHandle::new();
        let mut link = RackLink::new(FirmwareOptions::default());
        assert!(link.poll(&audio).is_none());
        assert!(link.waiting());
        audio.meter().set_sample_rate(44_100);
        let end = Instant::now() + Duration::from_secs(60);
        let rack = loop {
            if let Some(rack) = link.poll(&audio) {
                break rack;
            }
            assert!(Instant::now() < end, "never built");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(link.ready() && !link.waiting() && link.poll(&audio).is_none());
        assert_eq!(rack.active_voice_count(), 0);
        assert_eq!((link.peak(0), link.peak(99)), (0.0, 0.0));
    }
}
