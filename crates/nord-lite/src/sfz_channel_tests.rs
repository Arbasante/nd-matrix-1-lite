//! An SFZ instrument on a LIVE channel answers to everything the channel has, as a piano does: the
//! fader, the RELEASE knob, the FX switch with the layer effects, mute and pan.

use crate::catalog::scan;
use crate::fixture::{wav_stereo, TempDir};
use crate::slots::{start_state, Slots};
use crate::strip::Strip;
use crossbeam_channel::Receiver;
use nord_core::engine::{Stage4Engine, RACK_LEVEL};
use nord_core::midi::MidiEvent;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::{apply_audio_command, standalone_engine, AudioCommand, AudioHandle};
use nord_gui::panel::ui_state::fx::ChainUi;
use nord_gui::panel::Stage4PanelState;
use std::path::Path;

const FS: usize = 48_000;

struct Channel {
    slots: Slots,
    audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    engine: Box<Stage4Engine>,
}

impl Channel {
    /// The first sound at `path` on channel 1, with only the channels on, as the window starts.
    fn new(path: &Path) -> Self {
        let (audio, rx) = AudioHandle::new();
        audio.meter().set_sample_rate(FS as u32);
        let engine = Box::new(standalone_engine(FS as f32));
        start_state(&mut Stage4PanelState::default(), &audio);
        let mut slots = Slots::new(FirmwareOptions::default());
        let item = scan(path).expect("scan").remove(0);
        slots.request(0, &item);
        for _ in 0..20_000 {
            slots.poll(&audio);
            if slots.rack.ready() && !slots.loader.busy() && slots.slots[0].loading.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(slots.slots[0].error.is_none(), "{:?}", slots.slots[0].error);
        let mut c = Self {
            slots,
            audio,
            rx,
            engine,
        };
        c.pump();
        c
    }

    fn pump(&mut self) {
        for cmd in self.rx.try_iter() {
            apply_audio_command(cmd, &mut self.engine, &mut 1.0);
        }
    }

    fn strip(&mut self, change: impl Fn(&mut Strip)) {
        let mut s = self.slots.slots[0].strip;
        change(&mut s);
        self.slots.set_strip(0, s, &self.audio);
        self.pump();
    }

    /// Middle C held 0.6 s, then 1.4 s with the key up: `(left, right)` frames.
    fn play(&mut self) -> Vec<[f32; 2]> {
        let key = |on: bool| match on {
            true => MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            },
            false => MidiEvent::NoteOff {
                channel: 0,
                note: 60,
                velocity: 0,
            },
        };
        self.engine.handle_midi(key(true));
        (0..2 * FS)
            .map(|n| {
                if n == FS * 6 / 10 {
                    self.engine.handle_midi(key(false));
                }
                let f = self.engine.render_frame();
                assert!(f[0].is_finite() && f[1].is_finite());
                f
            })
            .collect()
    }
}

fn rms(x: &[[f32; 2]], side: Option<usize>) -> f32 {
    let v = |f: &[f32; 2]| side.map_or(f[0] + f[1], |s| f[s]);
    (x.iter().map(|f| v(f).powi(2)).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// While the key is down (0.2 s to 0.5 s).
fn held(x: &[[f32; 2]]) -> f32 {
    rms(&x[FS / 5..FS / 2], None)
}

/// 0.4 s to 0.6 s after the key is up.
fn after(x: &[[f32; 2]]) -> f32 {
    rms(&x[FS..FS * 12 / 10], None)
}

/// A sustained stereo tone of 3 s, louder on the left, as an SFZ instrument for every key.
fn sfz(dir: &TempDir) -> std::path::PathBuf {
    let tone = |a: f32| -> Vec<f32> {
        (0..3 * FS)
            .map(|n| a * (n as f32 * 2.0 * std::f32::consts::PI * 261.6 / FS as f32).sin())
            .collect()
    };
    dir.write("Tone/tone.wav", &wav_stereo(&tone(0.5), &tone(0.3)));
    dir.write(
        "Tone/Tone.sfz",
        b"<region> sample=tone.wav lokey=0 hikey=127 pitch_keycenter=60\n",
    )
}

/// The fader follows the law of the pianos (half way is about -12 dB, `RackEdit::Level`).
#[test]
fn the_fader_and_mute_set_the_level_of_an_sfz() {
    let dir = TempDir::new("sfz-fader");
    let mut c = Channel::new(&sfz(&dir));
    let full = held(&c.play());
    assert!(full > 1e-3, "the SFZ is heard");
    c.strip(|s| s.level = RACK_LEVEL / 2.0);
    let ratio = held(&c.play()) / full;
    println!("fader at half: {ratio:.3}");
    assert!((0.15..0.5).contains(&ratio), "half the fader gives {ratio}");
    c.strip(|s| s.level = 0.0);
    assert!(held(&c.play()) < full * 1e-3, "fader down is silent");
    c.strip(|s| (s.level, s.mute) = (RACK_LEVEL, true));
    assert!(held(&c.play()) < full * 1e-3, "mute");
}

#[test]
fn the_release_knob_lets_an_sfz_ring_on() {
    let dir = TempDir::new("sfz-release");
    let mut c = Channel::new(&sfz(&dir));
    let natural = c.play();
    c.slots.set_release(0.8, &c.audio);
    c.pump();
    let long = c.play();
    let (cut, rings) = (after(&natural) / held(&natural), after(&long) / held(&long));
    println!("left 0.5 s after the key-up: natural {cut:.4}, release 0.8 {rings:.4}");
    assert!(cut < 0.05, "the natural release ends the note: {cut}");
    assert!(rings > 0.3, "RELEASE keeps it ringing: {rings}");
}

#[test]
fn the_fx_switch_sends_an_sfz_through_the_layer_effects() {
    let dir = TempDir::new("sfz-fx");
    let mut c = Channel::new(&sfz(&dir));
    // A long echo on the piano effects: heard after the key-up only through the effects.
    let chain = ChainUi {
        all_on: true,
        delay_on: true,
        tempo_ms: 300.0,
        feedback: 0.6,
        delay_mix: 0.8,
        ..ChainUi::default()
    };
    for edit in chain.all_edits(crate::effects::focus::SLOTS[crate::effects::focus::PIANO]) {
        c.audio.send_command(AudioCommand::Fx(edit));
    }
    c.pump();
    let with = c.play();
    c.strip(|s| s.fx = false);
    let without = c.play();
    let (echo, dry) = (after(&with) / held(&with), after(&without) / held(&without));
    println!("left after the key-up: FX on {echo:.4}, FX off {dry:.4}");
    assert!(
        echo > dry * 5.0 && echo > 0.02,
        "the echo: {echo} against {dry}"
    );
}

#[test]
fn an_sfz_keeps_its_stereo_and_follows_the_pan() {
    let dir = TempDir::new("sfz-pan");
    let mut c = Channel::new(&sfz(&dir));
    let middle = c.play();
    let (l, r) = (
        rms(&middle[FS / 5..FS / 2], Some(0)),
        rms(&middle[FS / 5..FS / 2], Some(1)),
    );
    assert!(
        l > r * 1.3,
        "the louder left of the recording stays: {l} {r}"
    );
    c.strip(|s| s.pan = 1.0);
    let right = c.play();
    let (l2, r2) = (
        rms(&right[FS / 5..FS / 2], Some(0)),
        rms(&right[FS / 5..FS / 2], Some(1)),
    );
    assert!(r2 > l2 * 2.0, "panned right: {l2} {r2}");
}
