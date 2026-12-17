//! Every synth sound of a real bank reaches both sides (D318). Runs when `NS4_FACTORY_BACKUP` names a
//! bank (with `--release`); `NS4_SWEEP` = `n` takes about n sounds from all over it (default 25).
//! Before D318 the stored pan 0 of most layers played them on the left only.

use crate::catalog::scan_all;
use crate::patches::PatchKind;
use crate::sections::tests::Bench;
use crate::sections::Saved;
use nord_core::midi::MidiEvent;

/// Energy of the left and the right side of one held C4, half a second at 48 kHz.
fn sides(b: &mut Bench) -> [f64; 2] {
    let key = |on: bool| {
        if on {
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            }
        } else {
            MidiEvent::NoteOff {
                channel: 0,
                note: 60,
                velocity: 64,
            }
        }
    };
    b.engine.handle_midi(key(true));
    let mut e = [0.0f64; 2];
    for _ in 0..24_000 {
        let [l, r] = b.engine.render_frame();
        e[0] += f64::from(l * l);
        e[1] += f64::from(r * r);
    }
    b.engine.handle_midi(key(false));
    for _ in 0..24_000 {
        b.engine.render_frame();
    }
    e
}

#[test]
fn every_synth_sound_of_a_real_bank_plays_on_both_sides() {
    let Some(path) = std::env::var_os("NS4_FACTORY_BACKUP") else {
        return;
    };
    let patches = scan_all(std::path::Path::new(&path))
        .expect("the bank")
        .patches;
    let most: usize = std::env::var("NS4_SWEEP")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(25);
    let of: Vec<_> = patches
        .iter()
        .filter(|p| p.kind == PatchKind::Synth)
        .collect();
    let step = (of.len() / most.max(1)).max(1);
    let mut b = Bench::new(&Saved::default());
    b.sources.patches = patches.clone();
    b.s.synth.set_samples(&patches);
    let mut lopsided = Vec::new();
    for item in of.iter().step_by(step) {
        b.s.request((*item).clone());
        b.settle();
        let [l, r] = sides(&mut b);
        println!("{:40} left {l:9.3} right {r:9.3}", item.title);
        // ASSUMED: a side 12 dB down (1/16 of the energy) is a sound placed off the middle.
        if l.max(r) > 1e-3 && l.min(r) < l.max(r) / 16.0 {
            lopsided.push(item.title.clone());
        }
    }
    assert!(lopsided.is_empty(), "one side only: {lopsided:?}");
}
