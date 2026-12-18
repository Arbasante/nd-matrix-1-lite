//! Audio output the player can set up while it runs: driver, device, rate, bits and buffer (D310).
//!
//! [`AudioOutput`] is the window's side. A worker thread (`worker.rs`) owns the stream, reopens it
//! on request and hands the running engine from the old stream to the new one. The audio thread
//! takes no lock and knows nothing of this.
//!
//! - `shared.rs`: the system mixer through `cpal`. Windows sets rate and bits there.
//!   On Linux that is ALSA (PipeWire or a sound card by itself) or JACK (PipeWire or a JACK server).
//! - `jack.rs`: JACK (Linux) with the buffer the player chooses.
//! - `exclusive.rs`: WASAPI exclusive mode (Windows): the device runs at the chosen rate, bits and
//!   buffer, and no other program can use it meanwhile.

mod bits;
#[cfg(windows)]
mod exclusive;
#[cfg(target_os = "linux")]
mod jack;
mod lease;
mod shared;
pub mod ui;
mod worker;

pub use bits::Bits;
pub(super) use worker::{spawn, Parts};

use crossbeam_channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Way to the sound card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Driver {
    /// Through the system mixer, beside other programs.
    #[default]
    Shared,
    /// WASAPI exclusive mode.
    Exclusive,
    /// JACK, served by PipeWire or a JACK server (Linux): its rate and buffer, lowest latency.
    Jack,
}

/// What the player asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSetup {
    pub driver: Driver,
    /// Device name; `None` is the system default.
    pub device: Option<String>,
    /// Sample rate in Hz (exclusive only); `None` is the one the system mixer uses.
    pub rate: Option<u32>,
    /// Sample size (exclusive only).
    pub bits: Bits,
    /// Buffer in frames; `None` leaves it to the driver.
    pub frames: Option<u32>,
}

/// What is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub device: String,
    pub driver: Driver,
    pub rate: u32,
    /// Sample format in words.
    pub format: String,
    /// Frames the device takes at a time, when known.
    pub frames: Option<u32>,
}

/// State the window shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputView {
    pub devices: Vec<String>,
    pub setup: OutputSetup,
    pub playing: Option<Playing>,
    /// Last problem, empty when all is as asked.
    pub status: String,
    /// Rates and sizes the chosen device takes in exclusive mode.
    pub formats: Vec<(u32, Bits)>,
    /// Counts the engines built. A change means: a new engine in its start state is playing (its
    /// sample rate is another), so its settings have to be sent again.
    pub generation: u32,
}

/// Requests to the worker.
#[derive(Debug, PartialEq)]
enum Ctl {
    Apply(OutputSetup),
    /// The stream with this number broke.
    Lost(u32, String),
}

/// The window's side.
#[derive(Clone)]
pub struct AudioOutput {
    view: Arc<Mutex<OutputView>>,
    tx: Sender<Ctl>,
}

impl AudioOutput {
    fn new(setup: OutputSetup) -> (Self, Receiver<Ctl>) {
        let (tx, rx) = unbounded();
        let view = OutputView {
            setup,
            ..OutputView::default()
        };
        let view = Arc::new(Mutex::new(view));
        (Self { view, tx }, rx)
    }

    /// An output without a sound card, for tests of windows that show one.
    pub fn detached(setup: OutputSetup) -> Self {
        Self::new(setup).0
    }

    /// Copy of the state.
    pub fn snapshot(&self) -> OutputView {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }

    /// Reopens the output as `setup` says (also to look for devices plugged in since).
    pub fn apply(&self, setup: OutputSetup) {
        self.edit(|v| {
            v.setup = setup.clone();
            v.playing = None;
            v.status.clear();
        });
        let _ = self.tx.send(Ctl::Apply(setup));
    }

    /// A new engine plays, or the one that plays has to be set up again.
    pub fn renew(&self) {
        self.edit(|v| v.generation = v.generation.wrapping_add(1));
    }

    fn edit(&self, change: impl FnOnce(&mut OutputView)) {
        if let Ok(mut v) = self.view.lock() {
            change(&mut v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_shows_at_once_and_reaches_the_worker() {
        let (out, rx) = AudioOutput::new(OutputSetup::default());
        let want = OutputSetup {
            driver: Driver::Exclusive,
            frames: Some(128),
            ..OutputSetup::default()
        };
        out.apply(want.clone());
        assert_eq!(out.snapshot().setup, want);
        assert_eq!(rx.try_recv(), Ok(Ctl::Apply(want)));
    }

    #[test]
    fn a_saved_setup_comes_back_and_missing_fields_take_the_default() {
        let s = OutputSetup {
            driver: Driver::Exclusive,
            device: Some("Speakers".into()),
            rate: Some(96_000),
            bits: Bits::B16,
            frames: Some(256),
        };
        let text = serde_json::to_string(&s).expect("write");
        assert_eq!(serde_json::from_str::<OutputSetup>(&text).expect("read"), s);
        let empty: OutputSetup = serde_json::from_str("{}").expect("read");
        assert_eq!(empty, OutputSetup::default());
    }
}
