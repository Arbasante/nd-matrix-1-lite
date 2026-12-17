//! The parts of a program (`.ns4p`, `.ns4l`) as sounds of their own.
//!
//! The banks of other musicians hold programs but no presets: their organ, piano and synth sounds
//! are only inside the programs. Here each part a program plays becomes an entry of the list, which
//! loads into its section alone and can be edited there.

use crate::catalog::PianoItem;
use crate::patches::{PatchItem, PatchKind};
use crate::preset::Preset;
use nord_core::cbin::{CbinError, CbinFile, ProgramDecoded, SectionPreset};

/// `true` for the bytes of a program.
pub fn is_program(bytes: &[u8]) -> bool {
    matches!(bytes.get(8..12), Some(b"ns4p" | b"ns4l"))
}

/// Bits of `scene_1_mask` of the sections: Organ A, B, Piano A, B, Synth A, B, C.
const ORGAN: u8 = 0b11;
const PIANO: u8 = 0b1100;
const SYNTH: u8 = 0b111_0000;

/// Reads a program. What sounds is its first scene; a section that is silent in it keeps its own
/// layer switches.
pub fn read(bytes: &[u8]) -> Result<ProgramDecoded, CbinError> {
    let mut p = ProgramDecoded::from_cbin_file(&CbinFile::parse(bytes)?)?;
    apply_scene(&mut p);
    Ok(p)
}

/// Puts the layer switches of the sections where the first scene has them.
pub fn apply_scene(p: &mut ProgramDecoded) {
    let mask = p.global.scene_1_mask;
    let on = |n: usize| mask & (1 << n) != 0;
    if mask & ORGAN != 0 {
        (p.organ.layer_a_enabled, p.organ.layer_b_enabled) = (on(0), on(1));
    }
    if mask & PIANO != 0 {
        (p.piano.layer_a.enabled, p.piano.layer_b.enabled) = (on(2), on(3));
    }
    if mask & SYNTH != 0 {
        let s = &mut p.synth;
        let layers = [&mut s.layer_a, &mut s.layer_b, &mut s.layer_c];
        for (i, layer) in layers.into_iter().enumerate() {
            layer.enabled = on(4 + i);
        }
    }
}

/// The organ or synth of a program as a preset.
pub fn section(p: ProgramDecoded, kind: PatchKind) -> Option<SectionPreset> {
    match kind {
        PatchKind::Organ => Some(SectionPreset::Organ(Box::new(p.organ))),
        PatchKind::Synth => Some(SectionPreset::Synth(Box::new(p.synth))),
        PatchKind::Sample | PatchKind::Program => None,
    }
}

/// Whether a layer of the organ or synth of `p` sounds: switched on with its level above 0.
/// Some musicians keep a section at level 0 and raise it while playing; alone it would be mute.
fn audible(p: &ProgramDecoded, kind: PatchKind) -> bool {
    let o = &p.organ;
    let s = &p.synth;
    match kind {
        PatchKind::Organ => [
            (o.layer_a_enabled, o.layer_a_level),
            (o.layer_b_enabled, o.layer_b_level),
        ]
        .iter()
        .any(|&(on, level)| on && level > 0.0),
        PatchKind::Synth => [&s.layer_a, &s.layer_b, &s.layer_c]
            .iter()
            .any(|l| l.enabled && l.level > 0.0),
        PatchKind::Sample | PatchKind::Program => false,
    }
}

/// The organ and the synth that the program `item` with these bytes plays, and its pianos.
pub fn parts(item: &PatchItem, bytes: &[u8]) -> (Vec<PatchItem>, Option<PianoItem>) {
    let Ok(p) = read(bytes) else {
        return (Vec::new(), None);
    };
    let mask = p.global.scene_1_mask;
    let sections = [(PatchKind::Organ, ORGAN), (PatchKind::Synth, SYNTH)];
    let sections = sections.into_iter();
    let sections = sections.filter(|&(kind, bits)| mask & bits != 0 && audible(&p, kind));
    let patches = sections.map(|(kind, _)| item.part(kind)).collect();
    let piano = (mask & PIANO != 0).then(|| piano(&p, item));
    (patches, piano)
}

/// The pianos of a program as a piano preset.
pub fn piano(p: &ProgramDecoded, item: &PatchItem) -> PianoItem {
    let mut preset = Preset::of(&p.piano);
    preset.of_program = true;
    PianoItem {
        title: item.title.clone(),
        stem: item.stem.clone(),
        preset: Some(preset),
        category: None,
        location: item.location.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npno_file::NpnoLocation;

    #[test]
    fn a_program_is_listed_by_the_sections_its_scene_plays() {
        let location = NpnoLocation {
            path: "bank.ns4pbundle".into(),
            offset: 7,
            len: 868,
        };
        let item = PatchItem::new("Program/Bank H/Night.ns4p", location).expect("a program");
        let mut p = ProgramDecoded::default();
        p.global.scene_1_mask = 0b010_1001;
        p.synth.layer_a.enabled = true;
        apply_scene(&mut p);
        assert!(p.organ.layer_a_enabled && !p.organ.layer_b_enabled);
        assert!(!p.piano.layer_a.enabled && p.piano.layer_b.enabled);
        assert!(!p.synth.layer_a.enabled && p.synth.layer_b.enabled);
        // Silent in the scene: its switches stay.
        p.global.scene_1_mask = 0b1;
        apply_scene(&mut p);
        assert!(p.synth.layer_b.enabled);
        let got = piano(&p, &item);
        assert_eq!(
            (got.title.as_str(), got.type_label()),
            ("Night", "From programs")
        );
        assert!(section(p.clone(), PatchKind::Program).is_none());
        let s = section(p, PatchKind::Synth);
        assert!(matches!(s, Some(SectionPreset::Synth(s)) if s.layer_b.enabled));
        assert!(parts(&item, b"CBIN\x01\0\0\0ns4p torn").0.is_empty());
    }

    #[test]
    fn a_section_kept_at_level_zero_is_not_a_sound_of_its_own() {
        let mut p = ProgramDecoded::default();
        p.organ.layer_a_enabled = true;
        p.organ.layer_b_enabled = false;
        p.organ.layer_a_level = 0.0;
        p.organ.layer_b_level = 1.0;
        assert!(!audible(&p, PatchKind::Organ));
        p.organ.layer_a_level = 0.5;
        assert!(audible(&p, PatchKind::Organ));
        for l in [
            &mut p.synth.layer_a,
            &mut p.synth.layer_b,
            &mut p.synth.layer_c,
        ] {
            (l.enabled, l.level) = (true, 0.0);
        }
        assert!(!audible(&p, PatchKind::Synth));
        p.synth.layer_c.level = 0.3;
        assert!(audible(&p, PatchKind::Synth));
        p.synth.layer_c.enabled = false;
        assert!(!audible(&p, PatchKind::Synth));
        assert!(is_program(b"CBIN\x01\0\0\0ns4l") && !is_program(b"CBIN"));
    }
}
