//! Every control of the piano bay, pressed with the mouse, against every piano of a real bank. Runs
//! when `NS4_FACTORY_BACKUP` names a bank, see `controls_tests.rs`; `NS4_SWEEP` = `n` takes about
//! n of them.

use super::tests::Bench;
use crate::catalog::scan_all;
use crate::sources::Sources;
use nord_core::midi::MidiEvent;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::standalone_engine;
use nord_gui::firmware_panel::live::live_options;
use std::collections::BTreeMap;

/// Button and whether its second function is meant.
const CONTROLS: [(usize, bool, &str); 12] = [
    (16, false, "on"),
    (17, true, "sustain pedal"),
    (18, true, "pitch stick"),
    (19, false, "timbre"),
    (20, false, "octave down"),
    (21, false, "octave up"),
    (22, false, "soft release"),
    (22, true, "pedal noise"),
    (23, false, "unison"),
    (24, false, "touch"),
    (25, false, "dyn comp"),
    // Twice: from string resonance alone to soft release alone, see `buttons.rs`.
    (0, false, "string resonance"),
];

/// Notes, the pitch stick, a release without and one with the pedal.
fn phrase(b: &mut Bench) -> Vec<[f32; 2]> {
    let note = |on, note, velocity| {
        let channel = 0;
        if on {
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            }
        } else {
            MidiEvent::NoteOff {
                channel,
                note,
                velocity,
            }
        }
    };
    let pedal = |value| MidiEvent::ControlChange {
        channel: 0,
        controller: 64,
        value,
    };
    let stick = |value| MidiEvent::PitchBend { channel: 0, value };
    let mut out = Vec::with_capacity(60_000);
    for (frames, event) in [
        (6_000, note(true, 60, 60)),
        (6_000, note(true, 67, 100)),
        (6_000, stick(12_000)),
        (2_000, stick(8_192)),
        (9_000, note(false, 67, 64)),
        (3_000, pedal(127)),
        (9_000, note(false, 60, 64)),
        (9_000, pedal(0)),
    ] {
        b.engine.handle_midi(event);
        out.extend((0..frames).map(|_| b.engine.render_frame()));
    }
    out
}

/// A new engine and rack with what the tab holds now.
fn fresh(b: &mut Bench) {
    b.engine = standalone_engine(48_000.0);
    live_options(FirmwareOptions::default()).apply_exact(&mut b.engine);
    b.sections.resend(&b.effects, &b.audio);
    b.slots.restart();
    b.settle();
}

fn apart(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    let peak = |x: &[[f32; 2]]| x.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let most = a.iter().flatten().zip(b.iter().flatten());
    most.fold(0.0f32, |m, (a, b)| m.max((a - b).abs())) / peak(a).max(peak(b)).max(1e-4)
}

#[test]
fn every_piano_control_works_with_every_piano_of_a_real_bank() {
    let Some(path) = std::env::var_os("NS4_FACTORY_BACKUP") else {
        return;
    };
    let most: Option<usize> = std::env::var("NS4_SWEEP").ok().and_then(|n| n.parse().ok());
    let listing = scan_all(std::path::Path::new(&path)).expect("the bank");
    let mut sources = Sources::default();
    sources.items = listing.pianos;
    let all = sources.items.clone();
    let pianos = all.iter().filter(|p| p.preset.is_none());
    let step = most.map_or(1, |m| (pianos.clone().count() / m).max(1));
    let mut b = Bench::with(sources);
    let (mut count, mut failed) = (0, Vec::new());
    let mut heard: BTreeMap<&str, (usize, Vec<String>)> = BTreeMap::new();
    let mut other = Vec::new();
    for item in pianos.step_by(step) {
        b.slots.request(b.channel, item);
        b.settle();
        if let Some(e) = &b.slots.slots[b.channel].error {
            failed.push(format!("{}: {e}", item.title));
            continue;
        }
        count += 1;
        let start = (b.slots.slots[b.channel].strip, b.sections.pedals);
        let back = |b: &mut Bench| {
            b.slots.set_strip(b.channel, start.0, &b.audio);
            b.sections.pedals = start.1;
            fresh(b);
        };
        back(&mut b);
        let plain = phrase(&mut b);
        if plain.iter().flatten().all(|x| x.abs() < 1e-3) {
            failed.push(format!("{}: silent", item.title));
        }
        for (button, second, name) in CONTROLS {
            back(&mut b);
            if button == 0 {
                // String resonance, the third step of the button, against none, the fourth.
                for _ in 0..2 {
                    b.press(22, false);
                }
            } else {
                b.press(button, second);
            }
            let live = phrase(&mut b);
            let h = heard.entry(name).or_default();
            if apart(&plain, &live) > 1e-4 {
                h.0 += 1;
            } else {
                h.1.push(item.title.clone());
            }
            fresh(&mut b);
            let off = apart(&live, &phrase(&mut b));
            if off > 1e-4 {
                other.push(format!("{name} {}: {off:.4}", item.title));
            }
        }
    }
    println!("{count} pianos");
    for (name, (n, not)) in &heard {
        println!("{n:5} {name:20} not: {not:?}");
    }
    println!("after a restart: {other:#?}\nfailed: {failed:#?}");
    let dead: Vec<_> = heard.iter().filter(|x| x.1 .0 == 0).collect();
    assert!(count == 0 || dead.is_empty(), "no effect: {dead:?}");
    assert!(other.is_empty());
}
