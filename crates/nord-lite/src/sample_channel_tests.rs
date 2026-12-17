//! Samples of a real bank on a LIVE channel and on the synth (D322, D323), when
//! `NS4_FACTORY_BACKUP` names one (best with `--release`); otherwise there is nothing to check.

use crate::mixer::picker::channel_item;
use crate::patches::{PatchItem, PatchKind};
use crate::sections::tests::Bench;
use crate::sections::Saved;
use crate::slots::{start_state, Slots};
use nord_core::engine::Stage4Engine;
use nord_core::midi::MidiEvent;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::{apply_audio_command, standalone_engine, AudioHandle};
use nord_gui::panel::Stage4PanelState;
use std::path::PathBuf;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Every tenth sample of the bank, so a bank of hundreds stays quick.
fn samples() -> Option<(Vec<PatchItem>, Vec<PatchItem>)> {
    let path = std::env::var_os("NS4_FACTORY_BACKUP").map(PathBuf::from)?;
    let all = crate::catalog::scan_all(&path).expect("scan");
    let some = all.patches.iter().filter(|p| p.kind == PatchKind::Sample);
    Some((some.step_by(10).cloned().collect(), all.patches))
}

/// An engine with only the channels on, as the window starts it, and `sample` on channel 1.
fn on_a_channel(sample: &PatchItem) -> Box<Stage4Engine> {
    let (audio, rx) = AudioHandle::new();
    audio.meter().set_sample_rate(48_000);
    let mut engine = Box::new(standalone_engine(48_000.0));
    start_state(&mut Stage4PanelState::default(), &audio);
    let mut s = Slots::new(FirmwareOptions::default());
    s.request(0, &channel_item(sample));
    for _ in 0..60_000 {
        s.poll(&audio);
        if s.rack.ready() && !s.loader.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        s.slots[0].error.is_none(),
        "{}: {:?}",
        sample.title,
        s.slots[0].error
    );
    for cmd in rx.try_iter() {
        apply_audio_command(cmd, &mut engine, &mut 1.0);
    }
    engine
}

/// Middle C at velocity 100: `held` seconds down, then one second up; both channels summed.
fn play(engine: &mut Stage4Engine, held: usize) -> Vec<f32> {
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
    engine.handle_midi(key(true));
    let mut out = Vec::new();
    for n in 0..48_000 * (held + 1) {
        if n == 48_000 * held {
            engine.handle_midi(key(false));
        }
        let [l, r] = engine.render_frame();
        assert!(l.is_finite() && r.is_finite() && l.abs() < 4.0);
        out.push(l + r);
    }
    out
}

#[test]
fn samples_of_a_real_bank_play_on_a_channel_and_stop_with_the_key() {
    let Some((samples, _)) = samples() else {
        return;
    };
    let (mut held, mut checked) = (0, 0);
    for sample in &samples {
        let out = play(&mut on_a_channel(sample), 3);
        let (start, late) = (rms(&out[..24_000]), rms(&out[120_000..144_000]));
        assert!(start > 1e-3, "{} is heard", sample.title);
        checked += 1;
        // A looped sample still sounds after 2.5 s; a drum or a pluck ends by itself.
        held += usize::from(late > start * 0.1);
        let tail = rms(&out[out.len() - 4_800..]);
        assert!(
            tail < start * 0.05,
            "{} stops when the key is up",
            sample.title
        );
    }
    println!("{checked} samples on a channel, {held} still sound after 2.5 s");
    assert!(checked > 0);
}

#[test]
fn samples_of_a_real_bank_play_as_loud_on_the_synth_as_on_a_channel() {
    let Some((samples, patches)) = samples() else {
        return;
    };
    let mut gaps = Vec::new();
    for sample in &samples {
        let channel = rms(&play(&mut on_a_channel(sample), 2)[..24_000]);
        let mut b = Bench::new(&Saved::default());
        b.sources.patches = patches.clone();
        b.s.synth_from_sample(sample.clone(), &b.audio);
        b.settle();
        b.pump();
        let synth = rms(&play(&mut b.engine, 2)[..24_000]);
        let db = 20.0 * (synth / channel.max(1e-9)).log10();
        assert!(
            db.abs() < 7.0,
            "{}: synth {synth} channel {channel}, {db:+.1} dB",
            sample.title
        );
        gaps.push(db);
    }
    gaps.sort_by(f32::total_cmp);
    println!("synth against channel, dB: {gaps:?}");
    let median = gaps[gaps.len() / 2];
    assert!(median.abs() < 1.5, "median {median:+.1} dB");
}
