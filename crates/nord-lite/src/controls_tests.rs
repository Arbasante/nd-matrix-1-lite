//! Every control of the synth and organ bays against every sound of a real bank: each must change
//! what is heard, and the edited sound must be the one that comes back after a restart. Runs when
//! `NS4_FACTORY_BACKUP` names a bank (with `--release --nocapture`); `NS4_SWEEP` = `n` takes about
//! n sounds from all over it. The pianos are in `piano/bank_tests.rs`.

use crate::bay::Turn;
use crate::catalog::scan_all;
use crate::patches::{PatchItem, PatchKind};
use crate::sections::tests::Bench;
use crate::sections::Saved;
use crate::synth::knobs;
use nord_core::midi::MidiEvent;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::standalone_engine;
use nord_gui::firmware_panel::live::live_options;
use nord_gui::panel::ui_state::{Knob, SynthPage};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const THREADS: usize = 3;

/// Brings a sound where the control has something to do, as a player would before using it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum With {
    Nothing,
    Arp,
    Pattern,
    Mono,
    Vibrato,
    Lfo,
    Filter,
    OscEnv,
    Percussion,
    Rotary,
    Live,
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Knob(Knob),
    Press(usize, bool),
    /// Button that opens the page, its dial, and the steps.
    Dial(usize, usize, i32),
    Bar(usize),
}

type Control = (With, Act);

fn synth_controls() -> Vec<Control> {
    use Act::{Dial, Knob as K, Press};
    let mut all = vec![
        (With::Arp, K(Knob::ArpRate)),
        (With::Arp, K(Knob::ArpRange)),
        (With::Mono, K(Knob::Glide)),
        (With::Lfo, K(Knob::LfoModAmt)),
        (With::Lfo, K(Knob::LfoRate)),
        (With::Nothing, K(Knob::OscCtrl)),
        (With::OscEnv, K(Knob::OscEnvAmt)),
        (With::Filter, K(Knob::FilterEnvAmt)),
        (With::Filter, K(Knob::FilterFreq)),
        (With::Filter, K(Knob::FilterRes)),
    ];
    for (with, button, second) in [
        (With::Nothing, 54, false),
        (With::Nothing, 58, false),
        (With::Nothing, 59, false),
        (With::Nothing, 60, false),
        (With::Nothing, 61, false),
        (With::Nothing, 62, false),
        (With::Nothing, 63, true),
        (With::Arp, 64, false),
        (With::Pattern, 64, true),
        (With::Nothing, 66, false),
        (With::Mono, 66, true),
        (With::Vibrato, 67, false),
        (With::Lfo, 70, false),
        (With::OscEnv, 71, true),
        (With::OscEnv, 72, true),
        (With::Filter, 74, true),
        (With::Filter, 75, false),
        (With::Nothing, 76, true),
        (With::Nothing, 77, false),
    ] {
        all.push((with, Press(button, second)));
    }
    for (with, page, dials, steps) in [
        (With::Nothing, 63, 3, 1),
        (With::Filter, 73, 3, 1),
        (With::OscEnv, 72, 3, 30),
        (With::Filter, 74, 3, 30),
        (With::Nothing, 76, 3, 30),
        (With::Lfo, 69, 1, 1),
        (With::Vibrato, 68, 2, 20),
        (With::Nothing, 71, 2, 5),
        (With::Pattern, 65, 3, 1),
    ] {
        for dial in 0..dials {
            // The first dial of the arpeggiator turns the pages.
            // Its third one, the length, has to end inside the phrase.
            match (page, dial) {
                (65, 0) => {}
                (65, 2) => all.push((with, Dial(page, dial, 13))),
                _ => all.push((with, Dial(page, dial, steps))),
            }
        }
    }
    all
}

fn organ_controls() -> Vec<Control> {
    let mut all: Vec<Control> = (0..9).map(|n| (With::Nothing, Act::Bar(n))).collect();
    all.extend((0..9).map(|n| (With::Live, Act::Bar(n))));
    for (with, button, second) in [
        (With::Rotary, 0, false),
        (With::Rotary, 0, true),
        (With::Rotary, 1, true),
        (With::Rotary, 2, false),
        (With::Nothing, 3, false),
        (With::Nothing, 6, false),
        (With::Nothing, 7, false),
        (With::Nothing, 8, false),
        (With::Nothing, 9, false),
        (With::Vibrato, 10, false),
        (With::Nothing, 11, false),
        (With::Percussion, 12, false),
        (With::Percussion, 12, true),
        (With::Percussion, 13, false),
        (With::Percussion, 14, false),
        (With::Nothing, 15, false),
    ] {
        all.push((with, Act::Press(button, second)));
    }
    all
}

fn far(now: f32) -> Turn {
    Turn::To(if now < 0.5 { 1.0 } else { 0.0 })
}

fn synth_with(b: &mut Bench, with: With) {
    let s = &mut b.s.synth;
    let f = s.state.focus;
    let knob = |s: &mut crate::synth::Synth, k, at| {
        s.edit(knobs::group(k), |dec| knobs::set(dec, k, at));
    };
    match with {
        With::Arp | With::Pattern => {
            if !s.ui.layers[f].arp_run {
                s.press(59, false);
            }
            knob(s, Knob::ArpRate, 0.95);
            if with == With::Pattern {
                if !s.ui.layers[f].pattern_on {
                    s.press(64, true);
                }
                // The first preset has every step alike.
                s.ui.page = SynthPage::Arp(2);
                s.operate(|s| s.turn_dial(1, 3, false));
            }
        }
        With::Mono => {
            for _ in 0..3 {
                if s.ui.layers[f].voice != 1 {
                    s.press(66, false);
                }
            }
            knob(s, Knob::Glide, 0.6);
        }
        With::Vibrato => {
            for _ in 0..6 {
                if s.ui.layers[f].vib_mode != 1 {
                    s.press(67, false);
                }
            }
        }
        With::Lfo => {
            s.state.layer_mut(f).filter_on = true;
            knob(s, Knob::FilterFreq, 0.6);
            knob(s, Knob::LfoModAmt, 0.7);
            knob(s, Knob::LfoRate, 0.7);
            for _ in 0..4 {
                if s.ui.layers[f].lfo_dest != 1 {
                    s.press(70, false);
                }
            }
        }
        With::Filter => {
            s.state.layer_mut(f).filter_on = true;
            knob(s, Knob::FilterFreq, 0.5);
            knob(s, Knob::FilterEnvAmt, 0.5);
        }
        With::OscEnv => {
            if !s.ui.layers[f].env_to_pitch {
                s.press(71, true);
            }
            knob(s, Knob::OscEnvAmt, 0.8);
        }
        _ => {}
    }
}

fn organ_with(b: &mut Bench, with: With) {
    let o = &mut b.s.organ;
    let f = o.state.focus;
    match with {
        With::Percussion if !o.state.percussion(f)[0] => o.press(15, false),
        With::Vibrato if !o.state.vibrato(f) => o.press(11, false),
        With::Rotary => {
            o.state.sound.rotary_enabled = true;
            // The close microphones and the angle are heard after it has spun up.
            o.state.sound.rotary_speed = nord_core::organ::RotarySpeed::Fast;
        }
        With::Live => (o.state.live, o.state.live_bars) = (true, [8, 6, 7, 5, 4, 5, 3, 2, 1]),
        _ => {}
    }
}

fn synth_act(b: &mut Bench, act: Act) {
    let s = &mut b.s.synth;
    match act {
        Act::Knob(k) => {
            let now = knobs::place(s.state.layer(s.state.focus), k);
            s.turn(k, far(now), now, false);
        }
        Act::Press(n, second) => s.press(n, second),
        Act::Dial(page, dial, steps) => {
            // A page that is open would close.
            s.ui.page = SynthPage::Waveform;
            if page != 63 {
                s.press(page, false);
            }
            if page == 65 {
                // On to the page with the presets of the patterns.
                s.operate(|s| s.turn_dial(0, 1, false));
            }
            let before = s.state.clone();
            s.operate(|s| s.turn_dial(dial, steps, false));
            if s.state == before {
                s.operate(|s| s.turn_dial(dial, -steps, false));
            }
        }
        Act::Bar(_) => unreachable!("an organ control"),
    }
}

fn organ_act(b: &mut Bench, act: Act) {
    match act {
        Act::Press(n, second) => b.s.organ.press(n, second),
        Act::Bar(n) => {
            let bar = &mut b.s.organ.state.bars_mut()[n];
            *bar = if *bar < 4 { 8 } else { 0 };
        }
        _ => unreachable!("a synth control"),
    }
}

/// Three notes of different strength, one after the other, and their end.
fn phrase(b: &mut Bench) -> Vec<[f32; 2]> {
    let on = |note, velocity| MidiEvent::NoteOn {
        channel: 0,
        note,
        velocity,
    };
    let off = |note| MidiEvent::NoteOff {
        channel: 0,
        note,
        velocity: 64,
    };
    let mut out = Vec::with_capacity(40_000);
    for (frames, event) in [
        (6_000, on(60, 100)),
        (6_000, on(52, 45)),
        (6_000, on(67, 90)),
        (4_000, off(67)),
        (4_000, off(60)),
        (6_000, off(52)),
    ] {
        b.engine.handle_midi(event);
        out.extend((0..frames).map(|_| b.engine.render_frame()));
    }
    out
}

/// A new engine with what the sections hold now.
fn fresh(b: &mut Bench) {
    *b.engine = standalone_engine(48_000.0);
    live_options(FirmwareOptions::default()).apply_exact(&mut b.engine);
    b.s.resend(&b.effects, &b.audio);
    b.poll();
}

/// Largest difference, against the louder of the two.
fn apart(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    let peak = |x: &[[f32; 2]]| x.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let most = a.iter().zip(b).fold(0.0f32, |m, (a, b)| {
        m.max((a[0] - b[0]).abs()).max((a[1] - b[1]).abs())
    });
    most / peak(a).max(peak(b)).max(1e-4)
}

/// A difference nobody hears. ASSUMED: -80 dB below the peak.
const SAME: f32 = 1e-4;

#[derive(Default)]
struct Report {
    sounds: usize,
    /// Per control: sounds it changed, and some it did not.
    heard: BTreeMap<String, (usize, Vec<String>)>,
    /// Edits that sound otherwise after a restart.
    other: BTreeMap<String, (f32, Vec<String>)>,
    failed: Vec<String>,
}

fn sweep(b: &mut Bench, item: &PatchItem, controls: &[Control], report: &Mutex<Report>) {
    let organ = item.kind == PatchKind::Organ;
    b.s.request(item.clone());
    b.settle();
    if let Some(e) = b.s.error.take() {
        let mut r = report.lock().expect("report");
        r.failed.push(format!("{}: {e}", item.title));
        return;
    }
    let start = (b.s.organ.state.clone(), b.s.synth.state.clone());
    let title = if organ {
        item.title.clone()
    } else {
        let s = &start.1;
        let dec = s.layer(s.focus);
        let wave = crate::synth::source_name(s, s.focus);
        let (mode, filter) = (dec.osc_mode, dec.filter_model);
        format!("{} ({mode:?} {wave}, {filter:?})", item.title)
    };
    let back = |b: &mut Bench| {
        (b.s.organ.state, b.s.synth.state) = start.clone();
        b.s.synth.refresh();
        b.s.organ.solo = false;
        b.s.synth.solo = false;
    };
    let mut base: Vec<(With, Vec<[f32; 2]>)> = Vec::new();
    let mut lines = Vec::new();
    for (with, act) in controls {
        back(b);
        if organ {
            organ_with(b, *with);
        } else {
            synth_with(b, *with);
        }
        let before = (b.s.organ.state.clone(), b.s.synth.state.clone());
        if base.iter().all(|x| x.0 != *with) {
            fresh(b);
            let sound = phrase(b);
            if sound.iter().flatten().all(|x| x.abs() < 1e-3) {
                let mut r = report.lock().expect("report");
                r.failed.push(format!("{title}: silent with {with:?}"));
                return;
            }
            base.push((*with, sound));
        }
        fresh(b);
        if organ {
            organ_act(b, *act);
            b.s.organ.send_changes(&before.0, &b.audio);
        } else {
            synth_act(b, *act);
            b.s.synth.send_changes(&before.1, &b.audio);
        }
        // A sample chosen with the dials is read first.
        b.settle();
        let live = phrase(b);
        fresh(b);
        let again = phrase(b);
        let plain = base.iter().find(|x| x.0 == *with).expect("base");
        lines.push((
            format!("{act:?} {with:?}"),
            apart(&plain.1, &live),
            apart(&live, &again),
        ));
    }
    let mut r = report.lock().expect("report");
    r.sounds += 1;
    for (name, change, off) in lines {
        let h = r.heard.entry(name.clone()).or_default();
        if change > SAME {
            h.0 += 1;
        } else if h.1.len() < 14 {
            h.1.push(title.clone());
        }
        if off > SAME {
            let o = r.other.entry(name).or_default();
            o.0 = o.0.max(off);
            o.1.push(item.title.clone());
        }
    }
}

fn run(kind: PatchKind, controls: &[Control]) {
    let Some(path) = std::env::var_os("NS4_FACTORY_BACKUP") else {
        return;
    };
    let most: Option<usize> = std::env::var("NS4_SWEEP").ok().and_then(|n| n.parse().ok());
    let patches = scan_all(std::path::Path::new(&path))
        .expect("the bank")
        .patches;
    let of = patches.iter().filter(|p| p.kind == kind);
    let step = most.map_or(1, |m| (of.clone().count() / m).max(1));
    let items: Vec<PatchItem> = of.step_by(step).cloned().collect();
    let (next, report) = (AtomicUsize::new(0), Mutex::new(Report::default()));
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            let work = || {
                let mut b = Bench::new(&Saved::default());
                b.sources.patches = patches.clone();
                b.s.synth.set_samples(&patches);
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    sweep(&mut b, item, controls, &report);
                }
            };
            let thread = std::thread::Builder::new().stack_size(32 << 20);
            thread.spawn_scoped(scope, work).expect("thread");
        }
    });
    let r = report.into_inner().expect("report");
    println!("{kind:?}: {} of {} sounds", r.sounds, items.len());
    for (name, (n, not)) in &r.heard {
        println!("{n:5} {name:40} not: {not:?}");
    }
    for (name, (most, at)) in &r.other {
        println!(
            "OTHER {name:40} {most:.4} in {}: {:?}",
            at.len(),
            &at[..at.len().min(4)]
        );
    }
    println!("failed: {:#?}", r.failed);
    let dead: Vec<&String> = r
        .heard
        .iter()
        .filter(|x| x.1 .0 == 0)
        .map(|x| x.0)
        .collect();
    // A bank with a handful of sounds may have none a control is for.
    assert!(
        r.sounds < 10 || dead.is_empty(),
        "no effect at all: {dead:?}"
    );
    assert!(r.other.is_empty(), "edits sound otherwise after a restart");
}

#[test]
fn every_synth_control_works_with_every_sound_of_a_real_bank() {
    run(PatchKind::Synth, &synth_controls());
}

#[test]
fn every_organ_control_works_with_every_sound_of_a_real_bank() {
    run(PatchKind::Organ, &organ_controls());
}
