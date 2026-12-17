//! Every piano, organ preset, synth preset, program and sample of a real bank, up to the sound. Runs
//! when `NS4_FACTORY_BACKUP` names one (best with `--release`), otherwise there is nothing to check.

use crate::catalog::scan_all;
use crate::npno_file::{self, LoadControl};
use crate::patch_loader::{read, Content};
use crate::patches::{PatchItem, PatchKind};
use crate::sections::tests::Bench;
use crate::sections::{ProgramPiano, Saved};
use nord_core::midi::MidiEvent;
use std::path::PathBuf;

fn bank() -> Option<Vec<PatchItem>> {
    let path = std::env::var_os("NS4_FACTORY_BACKUP").map(PathBuf::from)?;
    let found = scan_all(&path).expect("the bank");
    Some(found.patches)
}

#[test]
fn every_piano_of_a_real_bank_loads() {
    let Some(path) = std::env::var_os("NS4_FACTORY_BACKUP").map(PathBuf::from) else {
        return;
    };
    let mut failed = Vec::new();
    let pianos = scan_all(&path).expect("the bank").pianos;
    let pianos = pianos.iter().filter(|p| p.preset.is_none());
    for item in pianos.clone() {
        match npno_file::load(&item.location, 4, &LoadControl::default()) {
            Ok(sound) if !sound.strokes.is_empty() => {}
            Ok(_) => failed.push(format!("{}: empty", item.title)),
            // The computer is too small for it, which says nothing about the file.
            Err(e) if e.contains("memory") => println!("{}: {e}", item.title),
            Err(e) => failed.push(format!("{}: {e}", item.title)),
        }
    }
    println!("{} pianos; failed: {failed:#?}", pianos.count());
    assert!(failed.is_empty());
}

fn release(b: &mut Bench) {
    for note in [48, 55, 64] {
        b.engine.handle_midi(MidiEvent::NoteOff {
            channel: 0,
            note,
            velocity: 64,
        });
    }
}

#[test]
fn every_sound_of_a_real_bank_is_heard() {
    let Some(patches) = bank() else { return };
    let of = |kind| patches.iter().filter(move |p| p.kind == kind);
    let mut silent = Vec::new();
    let mut count = [0; 4];
    for (n, kind) in [PatchKind::Organ, PatchKind::Synth, PatchKind::Program]
        .into_iter()
        .enumerate()
    {
        for item in of(kind) {
            count[n] += 1;
            let mut b = Bench::new(&Saved::default());
            b.sources.patches = patches.clone();
            b.s.request(item.clone());
            let pianos = b.settle();
            if let Some(e) = b.s.error.take() {
                silent.push(format!("{}: {e}", item.title));
            }
            // A program may be nothing but pianos, which are not part of this.
            let alone = matches!(pianos, Some(ProgramPiano::Play(_)))
                && !b.s.organ.state.on
                && !b.s.synth.state.on;
            // Slow pads and sounds that wait for the arpeggiator get their time.
            let mut peak = b.peak(0.6);
            if peak < 0.003 {
                peak = peak.max(b.peak(4.0));
            }
            release(&mut b);
            if peak < 0.003 && !alone {
                silent.push(format!("{} {:?}: {peak}", item.title, item.kind));
            }
            assert!(peak < 8.0, "{}: {peak}", item.title);
        }
    }
    for item in of(PatchKind::Sample) {
        count[3] += 1;
        match read(item) {
            Ok(Content::Sample(s)) => assert!(!s.zones.is_empty(), "{}", item.title),
            Ok(_) => panic!("{} is no sample", item.title),
            Err(e) => silent.push(e),
        }
    }
    println!("{count:?}; silent: {silent:#?}");
    assert!(silent.len() < 12, "{} are silent", silent.len());
}
