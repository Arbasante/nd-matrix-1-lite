//! The thread that owns the output stream: opens it, reopens it on request, and falls back to one
//! that works, so a wrong choice or an unplugged device never leaves the player without sound.

use super::super::callback::AudioCallback;
use super::super::control::ControlLink;
use super::super::garbage::Bin;
use super::super::meter::AudioMeter;
use super::super::{priority, standalone_engine, AudioCommand};
use super::lease::Lease;
use super::{shared, AudioOutput, Ctl, Driver, OutputSetup, Playing};
use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use nord_core::engine::TelemetryCell;
use std::sync::Arc;
use std::time::Duration;

/// Stack of the worker. ASSUMED: the engine is a large value on its way to the heap.
const STACK: usize = 32 << 20;
/// Wait for the engine to come back from a closed stream. ASSUMED: above any driver's closing time.
const HOME_WAIT: Duration = Duration::from_secs(3);
/// Pause before a broken output is reopened (Windows needs a moment after a device left), and
/// between tries while nothing plays. ASSUMED.
const SETTLE: Duration = Duration::from_millis(400);
const RETRY: Duration = Duration::from_secs(3);

/// What an engine needs to run in a stream.
pub(in super::super) struct Parts {
    pub rx: Receiver<AudioCommand>,
    pub control: Option<Arc<ControlLink>>,
    pub to_audio: Sender<AudioCommand>,
    pub telemetry: Arc<TelemetryCell>,
    pub meter: Arc<AudioMeter>,
    pub bin: Bin,
    pub boost: bool,
}

/// An open stream; closing is dropping.
enum Stream {
    Shared {
        _stream: cpal::Stream,
    },
    #[cfg(windows)]
    Exclusive {
        _stream: super::exclusive::Stream,
    },
    #[cfg(target_os = "linux")]
    Jack {
        _stream: super::jack::Stream,
    },
}

struct Worker {
    parts: Parts,
    out: AudioOutput,
    stream: Option<Stream>,
    /// Number of the stream, to tell a late error of a closed one.
    number: u32,
    /// The engine between two streams, and its sample rate.
    idle: Option<Box<AudioCallback>>,
    rate: u32,
    home: (Sender<Box<AudioCallback>>, Receiver<Box<AudioCallback>>),
}

/// Starts the worker with `setup`.
pub(in super::super) fn spawn(parts: Parts, setup: OutputSetup) -> AudioOutput {
    let (out, rx) = AudioOutput::new(setup.clone());
    let side = out.clone();
    let spawned = std::thread::Builder::new()
        .name("ns4-audio-output".into())
        .stack_size(STACK)
        .spawn(move || {
            Worker {
                parts,
                out: side,
                stream: None,
                number: 0,
                idle: None,
                rate: 0,
                home: unbounded(),
            }
            .serve(setup, &rx);
        });
    if let Err(e) = spawned {
        out.edit(|v| v.status = format!("Audio could not start: {e}"));
    }
    out
}

/// Buffer on Linux without a choice. ASSUMED: 5.3 ms at 48 kHz, which usual computers keep up with.
const LINUX_FRAMES: u32 = 256;

/// What to try for `setup`, in order: the wish, the same device through the mixer, the default.
fn attempts(setup: &OutputSetup) -> Vec<OutputSetup> {
    let mut setup = setup.clone();
    // What ALSA calls its default are 100 ms, and PipeWire runs JACK at 1024 frames (21 ms) unless
    // a program asks for less: both far too late for playing live.
    if cfg!(target_os = "linux") && matches!(setup.driver, Driver::Shared | Driver::Jack) {
        setup.frames = setup.frames.or(Some(LINUX_FRAMES));
    }
    let mixer = OutputSetup {
        driver: Driver::Shared,
        ..setup.clone()
    };
    let default = OutputSetup {
        device: None,
        ..mixer.clone()
    };
    let plain = OutputSetup {
        frames: None,
        ..default.clone()
    };
    let mut all = vec![setup.clone(), mixer, default, plain];
    all.dedup();
    all
}

impl Worker {
    fn serve(mut self, mut setup: OutputSetup, rx: &Receiver<Ctl>) {
        self.apply(&setup, "");
        loop {
            // While nothing plays, a device plugged in meanwhile is picked up.
            let next = if self.stream.is_some() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                rx.recv_timeout(RETRY)
            };
            match next {
                Ok(Ctl::Apply(mut new)) => {
                    // Only the latest of several quick choices.
                    for later in rx.try_iter() {
                        if let Ctl::Apply(s) = later {
                            new = s;
                        }
                    }
                    setup = new;
                    self.apply(&setup, "");
                }
                Ok(Ctl::Lost(number, e)) if number == self.number => {
                    eprintln!("[Audio] output lost: {e}");
                    std::thread::sleep(SETTLE);
                    self.apply(&setup, &format!("The output was interrupted ({e}). "));
                }
                Ok(Ctl::Lost(..)) => {}
                Err(RecvTimeoutError::Timeout) => self.apply(&setup, ""),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Closes the stream and takes the engine back.
    fn close(&mut self) {
        if self.stream.take().is_some() && self.idle.is_none() {
            self.idle = self.home.1.recv_timeout(HOME_WAIT).ok();
        }
    }

    /// Opens the first of the [`attempts`] that works and tells the window.
    fn apply(&mut self, setup: &OutputSetup, before: &str) {
        self.close();
        let mut problem = String::new();
        let mut playing = None;
        for (n, try_this) in attempts(setup).iter().enumerate() {
            match self.open(try_this) {
                Ok(p) => {
                    playing = Some(p);
                    break;
                }
                Err(e) if n == 0 => problem = e,
                Err(_) => {}
            }
        }
        let status = match &playing {
            _ if problem.is_empty() => before.to_string(),
            Some(p) => format!("{before}Not possible: {problem}. Playing on {}.", p.device),
            None => format!("{before}No sound: {problem}."),
        };
        if let Some(p) = &playing {
            let frames = p.frames.map_or("driver default".into(), |n| n.to_string());
            eprintln!(
                "[Audio] {:?}: {}, {} Hz, {}, buffer {frames}",
                p.driver, p.device, p.rate, p.format
            );
        }
        let devices = shared::device_names();
        #[cfg(windows)]
        let formats = super::exclusive::formats(setup.device.as_deref());
        #[cfg(not(windows))]
        let formats = Vec::new();
        self.out.edit(|v| {
            v.devices = devices;
            v.formats = formats;
            v.playing = playing;
            v.status = status;
        });
    }

    fn open(&mut self, setup: &OutputSetup) -> Result<Playing, String> {
        let name = setup.device.as_deref();
        self.number = self.number.wrapping_add(1);
        let (number, tx) = (self.number, self.out.tx.clone());
        let lost = move |e: String| {
            let _ = tx.send(Ctl::Lost(number, e));
        };
        #[cfg(windows)]
        if setup.driver == Driver::Exclusive {
            let plan = super::exclusive::Plan::new(name, setup.rate, setup.bits)?;
            let lease = self.lend(plan.rate, 2);
            let (stream, playing) = plan.open(setup.frames, lease, lost)?;
            self.stream = Some(Stream::Exclusive { _stream: stream });
            return Ok(playing);
        }
        #[cfg(target_os = "linux")]
        if setup.driver == Driver::Jack {
            let lease_for = |rate| self.lend(rate, 2);
            let (stream, playing) = super::jack::open(setup.frames, lease_for, lost)?;
            self.stream = Some(Stream::Jack { _stream: stream });
            return Ok(playing);
        }
        if setup.driver == Driver::Jack {
            return Err("JACK is offered on Linux only".into());
        }
        if setup.driver == Driver::Exclusive {
            return Err("exclusive mode exists on Windows only".into());
        }
        let plan = shared::Plan::new(name)?;
        let lease = self.lend(plan.rate(), plan.channels());
        let (stream, playing) = plan.open(setup.frames, lease, lost)?;
        self.stream = Some(Stream::Shared { _stream: stream });
        Ok(playing)
    }

    /// The engine for a stream at `rate`: the one that played so far, or a new one when the rate is
    /// another (every filter and voice of an engine is built for its rate).
    fn lend(&mut self, rate: u32, channels: usize) -> Lease {
        let returned = self.idle.take().or_else(|| self.home.1.try_recv().ok());
        let mut callback = match returned {
            Some(cb) if rate == self.rate => cb,
            _ => self.build(rate),
        };
        callback.enter_stream(channels);
        self.parts.meter.request_reset();
        Lease::new(callback, self.home.0.clone())
    }

    fn build(&mut self, rate: u32) -> Box<AudioCallback> {
        let p = &self.parts;
        let mut engine = standalone_engine(rate as f32);
        engine.attach_telemetry(Arc::clone(&p.telemetry));
        if let Some(link) = &p.control {
            link.attach(rate as f32, p.to_audio.clone());
        }
        // The rate first: whoever sees the new generation builds for it.
        p.meter.set_sample_rate(rate);
        self.rate = rate;
        self.out.edit(|v| v.generation += 1);
        let cb = AudioCallback::new(engine, p.rx.clone(), 2, Arc::clone(&p.meter))
            .with_thread_boost(p.boost)
            .with_pool(priority::render_pool())
            .with_garbage(p.bin.clone());
        Box::new(cb)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{render_frame_to_f32, AudioHandle};
    use super::*;

    fn worker() -> Worker {
        let (audio, rx) = AudioHandle::new();
        Worker {
            parts: Parts {
                rx,
                control: None,
                to_audio: audio.cmd_sender.clone(),
                telemetry: audio.telemetry().cell(),
                meter: Arc::clone(audio.meter()),
                bin: Bin::inline(),
                boost: false,
            },
            out: AudioOutput::detached(OutputSetup::default()),
            stream: None,
            number: 0,
            idle: None,
            rate: 0,
            home: unbounded(),
        }
    }

    #[test]
    fn a_wish_that_fails_falls_back_to_the_mixer_and_the_default_device() {
        let wish = OutputSetup {
            driver: Driver::Exclusive,
            device: Some("Box".into()),
            frames: Some(64),
            ..OutputSetup::default()
        };
        let tries: Vec<_> = attempts(&wish)
            .into_iter()
            .map(|s| (s.driver, s.device, s.frames))
            .collect();
        let name = Some("Box".to_string());
        assert_eq!(
            tries,
            [
                (Driver::Exclusive, name.clone(), Some(64)),
                (Driver::Shared, name, Some(64)),
                (Driver::Shared, None, Some(64)),
                (Driver::Shared, None, None),
            ]
        );
        let plain = attempts(&OutputSetup::default());
        if cfg!(target_os = "linux") {
            let frames: Vec<_> = plain.iter().map(|s| s.frames).collect();
            assert_eq!(frames, [Some(LINUX_FRAMES), None]);
        } else {
            assert_eq!(plain.len(), 1);
        }
    }

    #[test]
    fn jack_without_a_choice_asks_for_the_standard_buffer_and_keeps_a_choice() {
        let jack = |frames| OutputSetup {
            driver: Driver::Jack,
            frames,
            ..OutputSetup::default()
        };
        let first = |s: OutputSetup| attempts(&s)[0].frames;
        if cfg!(target_os = "linux") {
            assert_eq!(first(jack(None)), Some(LINUX_FRAMES));
        }
        assert_eq!(first(jack(Some(128))), Some(128));
    }

    #[test]
    fn the_same_rate_keeps_the_engine_and_another_one_counts_a_new_generation() {
        let mut w = worker();
        let play = |mut lease: Lease| lease.run(&mut [0.0f32; 256], render_frame_to_f32);
        for (rate, generation) in [(48_000, 1), (48_000, 1), (44_100, 2)] {
            play(w.lend(rate, 2));
            assert_eq!(w.out.snapshot().generation, generation);
            assert_eq!(w.parts.meter.snapshot().sample_rate, rate);
        }
    }
}
