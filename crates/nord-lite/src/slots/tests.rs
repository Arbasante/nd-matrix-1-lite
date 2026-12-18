//! The channels with a rack and an engine: pianos, presets, failures, restarts and saved settings.

use super::*;
use crate::catalog::scan;
use crate::fixture::{npno, preset, StrokeSpec, TempDir};
use crate::groups::{resolve, sort};
use crossbeam_channel::Receiver;
use nord_core::engine::Stage4Engine;
use nord_core::midi::MidiEvent;
use nord_gui::audio::{apply_audio_command, standalone_engine};

fn slots(audio: &AudioHandle) -> Slots {
    audio.meter().set_sample_rate(48_000);
    Slots::new(FirmwareOptions::default())
}

/// Polls until the rack is in and nothing loads.
fn settle(s: &mut Slots, audio: &AudioHandle) {
    for _ in 0..60_000 {
        s.poll(audio);
        if s.rack.ready() && !s.loader.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("never settled");
}

fn apply(rx: &Receiver<AudioCommand>, engine: &mut Stage4Engine) {
    for cmd in rx.try_iter() {
        apply_audio_command(cmd, engine, &mut 1.0);
    }
}

fn items(dir: &TempDir) -> Vec<PianoItem> {
    let spec = StrokeSpec {
        pages: 8,
        ..StrokeSpec::default()
    };
    for name in ["a", "b", "c"] {
        let raw = npno(name, 0, 1, std::slice::from_ref(&spec));
        dir.write(&format!("{name}.npno"), &raw);
    }
    scan(dir.path()).expect("scan")
}

fn voices(engine: &mut Stage4Engine) -> usize {
    engine.piano_rack_mut().expect("rack").active_voice_count()
}

#[test]
fn three_channels_sound_together_and_one_can_be_silenced_and_emptied() {
    let dir = TempDir::new("slots");
    let items = items(&dir);
    let (audio, rx) = AudioHandle::new();
    let mut engine = standalone_engine(48_000.0);
    let mut panel = Stage4PanelState::default();
    start_state(&mut panel, &audio);
    let mut s = slots(&audio);
    // Set before the rack exists: it has to arrive with this setting.
    let quiet = Strip {
        mute: true,
        ..Strip::default()
    };
    s.set_strip(7, quiet, &audio);
    for (channel, item) in [(0, 0), (3, 1), (7, 2)] {
        s.request(channel, &items[item]);
    }
    assert!(s.slots[3].holds(&items[1].location));
    settle(&mut s, &audio);
    apply(&rx, &mut engine);
    assert_eq!(engine.scene.scene_1_mask, 0b000_0100, "the channels only");
    assert!(panel.piano_a_active && !panel.organ_a_active);
    let note = |note| MidiEvent::NoteOn {
        channel: 0,
        note,
        velocity: 100,
    };
    engine.handle_midi(note(60));
    assert_eq!(voices(&mut engine), 2, "channel 8 is muted");
    let peak = (0..4800).fold(0.0f32, |m, _| m.max(engine.render_frame()[0].abs()));
    assert!(peak > 1e-3, "peak {peak}");

    s.set_strip(7, Strip::default(), &audio);
    s.clear(0, &audio);
    assert_eq!(s.slots[0], Slot::default());
    apply(&rx, &mut engine);
    engine.panic();
    (0..9600).for_each(|_| {
        engine.render_frame();
    });
    engine.handle_midi(note(64));
    assert_eq!(voices(&mut engine), 2, "channels 4 and 8");
    // A fader at 15 % or below mutes channel 4: it starts no notes.
    let low = Strip {
        level: 0.15,
        ..Strip::default()
    };
    s.set_strip(3, low, &audio);
    apply(&rx, &mut engine);
    engine.panic();
    (0..9600).for_each(|_| {
        engine.render_frame();
    });
    engine.handle_midi(note(65));
    assert_eq!(voices(&mut engine), 1, "channel 8 only");
    s.set_strip(3, Strip::default(), &audio);
    apply(&rx, &mut engine);

    s.set_classic(false, &audio);
    assert!(rx.try_recv().is_err(), "it starts in high fidelity");
    s.set_classic(true, &audio);
    let hifi_off =
        |c| matches!(c, AudioCommand::PianoRack { edit, .. } if edit == RackEdit::Hifi(false));
    assert_eq!(
        rx.try_iter()
            .filter_map(|c| hifi_off(c).then_some(()))
            .count(),
        CHANNELS
    );
}

#[test]
fn a_new_engine_at_another_rate_gets_the_channels_and_the_release_again() {
    let dir = TempDir::new("slot-rate");
    let spec = StrokeSpec {
        pages: 120,
        ..StrokeSpec::default()
    };
    let path = dir.write("long.npno", &npno("long", 0, 1, &[spec]));
    let items = scan(&path).expect("scan");
    let (audio, rx) = AudioHandle::new();
    let mut s = slots(&audio);
    s.set_release(1.0, &audio);
    s.request(1, &items[0]);
    settle(&mut s, &audio);
    rx.try_iter().for_each(drop);
    audio.meter().set_sample_rate(44_100);
    s.restart();
    assert!(!s.rack.ready() && s.slots[1].loading.is_some());
    settle(&mut s, &audio);
    let mut engine = standalone_engine(44_100.0);
    start_state(&mut Stage4PanelState::default(), &audio);
    apply(&rx, &mut engine);
    let skip = |engine: &mut Stage4Engine, frames: usize| {
        (0..frames).for_each(|_| {
            engine.render_frame();
        });
    };
    // Level 0.6 s after a short note: the piano's own release is over by then.
    let left = |engine: &mut Stage4Engine| {
        let (channel, note) = (0, 60);
        engine.handle_midi(MidiEvent::NoteOn {
            channel,
            note,
            velocity: 100,
        });
        skip(engine, 441);
        engine.handle_midi(MidiEvent::NoteOff {
            channel,
            note,
            velocity: 0,
        });
        let frames = (0..44_100).map(|_| engine.render_frame()[0].abs());
        frames.skip(26_460).fold(0.0f32, f32::max)
    };
    let long = left(&mut engine);
    s.set_release(0.0, &audio);
    apply(&rx, &mut engine);
    skip(&mut engine, 88_200);
    let short = left(&mut engine);
    assert!(long > 20.0 * short.max(1e-6), "{long} {short}");
}

#[test]
fn a_failed_load_is_reported_and_keeps_the_playing_piano() {
    let dir = TempDir::new("slot-fail");
    let raw = npno("A", 0, 1, &[StrokeSpec::default()]);
    let path = dir.write("a.npno", &raw);
    let item = scan(&path).expect("scan").remove(0);
    dir.write("a.npno", &raw[..raw.len() / 2]);
    let (audio, _rx) = AudioHandle::new();
    let mut s = slots(&audio);
    s.slots[0].loaded = Some(Choice {
        title: "Old".into(),
        ..item.choice()
    });
    s.request(0, &item);
    settle(&mut s, &audio);
    let e = s.slots[0].error.as_deref().expect("error");
    assert!(e.starts_with("a: "), "{e}");
    assert_eq!(
        s.slots[0].loaded.as_ref().map(|l| l.title.as_str()),
        Some("Old")
    );
}

#[test]
fn a_preset_plays_two_pianos_with_its_settings_and_hands_out_its_effects() {
    let dir = TempDir::new("slot-preset");
    for (name, parts) in [
        ("both", &[("a", 1.0, -1), ("b", 0.5, 1)][..]),
        ("gone", &[("nowhere", 1.0, 0)]),
    ] {
        dir.write(&format!("{name}.ns4n"), &preset(parts));
    }
    let mut items = items(&dir);
    resolve(&mut items);
    sort(&mut items);
    let find = |title: &str| items.iter().find(|i| i.title == title).expect("item");
    let (audio, rx) = AudioHandle::new();
    let mut engine = standalone_engine(48_000.0);
    let mut s = slots(&audio);
    let quiet = Strip {
        level: 0.5,
        fx: false,
        ..Strip::default()
    };
    s.set_strip(1, quiet, &audio);
    s.request(1, find("both"));
    let mut chain = None;
    while chain.is_none() {
        chain = s.poll(&audio);
    }
    assert!(chain.expect("effects").delay_on);
    let strip = s.slots[1].strip;
    assert_eq!(
        (strip.level, strip.octave, strip.fx),
        (0.5, -1, false),
        "FX stays off"
    );
    let turned = Strip {
        octave: 0,
        ..s.slots[1].strip
    };
    s.set_strip(1, turned, &audio);
    let high = Strip {
        octave: 2,
        ..s.voicing(1, 1)
    };
    s.set_voicing(1, 1, high, &audio);
    assert_eq!(
        s.slots[1].pianos[1].as_ref().map(|p| p.0.as_str()),
        Some("b")
    );
    apply(&rx, &mut engine);
    let octaves = |engine: &mut Stage4Engine| -> Vec<i8> {
        let rack = engine.piano_rack_mut().expect("rack");
        rack.layers_mut().map(|l| l.octave_shift).collect()
    };
    assert_eq!(octaves(&mut engine)[2..4], [0, 2]);
    engine.handle_midi(MidiEvent::NoteOn {
        channel: 0,
        note: 60,
        velocity: 100,
    });
    assert_eq!(voices(&mut engine), 2, "both pianos");

    // It comes back from the settings file without moving the effects again.
    let text = serde_json::to_string(&s.save()).expect("write");
    let mut again = slots(&audio);
    again.restore(serde_json::from_str(&text).expect("read"), true);
    while again.slots[1].loading.is_some() {
        assert!(again.poll(&audio).is_none());
    }
    let second = |s: &Slots| s.slots[1].loaded.as_ref()?.second().cloned();
    assert_eq!(second(&again), second(&s));

    s.request(1, find("gone"));
    assert!(s.slots[1].error.is_some() && s.slots[1].loading.is_none());
    s.request(1, find("c"));
    settle(&mut s, &audio);
    assert_eq!(s.slots[1].strip, quiet, "a plain piano plays plain");
    apply(&rx, &mut engine);
    engine.handle_midi(MidiEvent::NoteOn {
        channel: 0,
        note: 64,
        velocity: 100,
    });
    assert_eq!(voices(&mut engine), 1);
}

#[test]
fn saved_channels_come_back_with_their_pianos() {
    let dir = TempDir::new("slot-save");
    let items = items(&dir);
    let (audio, _rx) = AudioHandle::new();
    let mut s = slots(&audio);
    s.request(2, &items[1]);
    let pan = Strip {
        pan: 0.5,
        ..Strip::default()
    };
    s.set_strip(2, pan, &audio);
    let saved = s.save();
    let mut again = slots(&audio);
    again.restore(saved.clone(), true);
    assert!(again.slots[2].loading.is_some());
    settle(&mut again, &audio);
    assert!(again.slots[2].loaded.is_some());
    assert_eq!(again.save(), saved);
    let mut bare = slots(&audio);
    bare.restore(saved, false);
    assert_eq!((bare.slots[2].strip, bare.loader.busy()), (pan, false));
}
