//! Everything in a bank that is not a piano: organ and synth presets, synth samples and programs
//! (D314). Only names and places are listed; a file is read when it is chosen.

use crate::npno_file::NpnoLocation;
use nord_core::cbin::PresetSection;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What a patch plays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PatchKind {
    Organ,
    Synth,
    /// A sample for the oscillator of one synth layer.
    Sample,
    /// Organ, pianos and synth together.
    Program,
}

impl PatchKind {
    pub const ALL: [Self; 4] = [Self::Organ, Self::Synth, Self::Sample, Self::Program];

    /// Kind of the file `name`, by its extension.
    pub fn of(name: &str) -> Option<Self> {
        let ext = Path::new(name).extension()?.to_str()?.to_lowercase();
        Some(match ext.as_str() {
            "ns4o" => Self::Organ,
            "ns4y" => Self::Synth,
            "nsmp4" | "nsmp3" => Self::Sample,
            "ns4p" | "ns4l" => Self::Program,
            _ => return None,
        })
    }

    /// The preset section behind the kind, if it is a section preset.
    pub fn section(self) -> Option<PresetSection> {
        match self {
            Self::Organ => Some(PresetSection::Organ),
            Self::Synth => Some(PresetSection::Synth),
            Self::Sample | Self::Program => None,
        }
    }
}

/// Extensions of every patch.
pub const EXTENSIONS: [&str; 6] = ["ns4o", "ns4y", "nsmp4", "ns4p", "ns4l", "nsmp3"];

/// One patch of the library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatchItem {
    pub title: String,
    /// File name without the extension, as a program names its samples.
    pub stem: String,
    pub kind: PatchKind,
    /// The bank or the sample category: the folder the file lies in.
    pub group: String,
    /// Category id of the file header, 0 when there is none.
    #[serde(default)]
    pub category: u32,
    pub location: NpnoLocation,
}

/// Names of the category ids in the headers of presets and programs.
///
/// EMPIRICAL: read off the names of the 448 organ and synth presets and 384 programs of
/// `Nord Stage 4 Factory Restore RevK v1.66.ns4b` (all 55 synth presets with id 46 are pads, the 48
/// with id 6 are leads, and so on). The words the instrument shows are not known (OQ26).
const CATEGORIES: [(u32, &str); 26] = [
    (1, "Bass"),
    (2, "Brass"),
    (3, "Bells"),
    (6, "Lead"),
    (7, "Organ"),
    (9, "Piano"),
    (11, "Strings"),
    (13, "Choir"),
    (18, "B3"),
    (19, "Farfisa"),
    (20, "Vox"),
    (21, "Grand"),
    (22, "Upright"),
    (23, "Electric piano"),
    (24, "Digital piano"),
    (26, "Pipe organ"),
    (30, "Arpeggio"),
    (40, "Effects"),
    (42, "Plucked"),
    (44, "Synth bass"),
    (45, "Synth"),
    (46, "Pad"),
    (47, "Wind"),
    (49, "Synth strings"),
    (51, "Keys"),
    (52, "Synth brass"),
];

impl PatchItem {
    /// The patch in the file or archive entry `name`; `None` for another kind of file.
    pub fn new(name: &str, location: NpnoLocation) -> Option<Self> {
        let kind = PatchKind::of(name)?;
        let mut path = name.rsplit(['/', '\\']);
        let file = path.next()?;
        let stem = file.rsplit_once('.')?.0.to_string();
        let mut group = path.next().unwrap_or_default().replace('_', " ");
        if name.to_lowercase().ends_with(".ns4l") {
            group = "Live".to_string();
        }
        Some(Self {
            title: stem.split_whitespace().collect::<Vec<_>>().join(" "),
            stem,
            kind,
            group,
            category: 0,
            location,
        })
    }

    /// What sort of sound it is, `None` when the file does not tell.
    pub fn sort_of_sound(&self) -> Option<&'static str> {
        let hit = CATEGORIES.iter().find(|(id, _)| *id == self.category);
        hit.map(|c| c.1)
    }

    /// The `kind` part of this program, as a sound of its own.
    pub fn part(&self, kind: PatchKind) -> Self {
        Self {
            kind,
            group: format!("Programs {}", self.group),
            ..self.clone()
        }
    }

    /// `true` when both are the same patch, also in another copy of the bank.
    pub fn same(&self, other: &Self) -> bool {
        self.key() == other.key()
    }

    /// `true` when `name` is its file name, with the extension of its kind.
    pub fn is_file(&self, name: &str) -> bool {
        let stem = name.rsplit_once('.').map(|(stem, _)| stem);
        PatchKind::of(name) == Some(self.kind)
            && stem.is_some_and(|s| s.eq_ignore_ascii_case(&self.stem))
    }

    pub fn key(&self) -> (PatchKind, String, String) {
        let low = |t: &str| t.to_lowercase();
        (self.kind, low(&self.group), low(&self.title))
    }
}

/// Sorts by kind, then by bank, then by name, and takes doubles out.
pub fn tidy(items: &mut Vec<PatchItem>) {
    items.sort_by_cached_key(PatchItem::key);
    items.dedup_by(|a, b| a.same(b));
}

/// The patch after `now` in its bank, or before it, round and round; the first or last one of
/// `kind` when `now` is not listed.
pub fn neighbour<'a>(
    items: &'a [PatchItem],
    kind: PatchKind,
    now: Option<&PatchItem>,
    forward: bool,
) -> Option<&'a PatchItem> {
    let all: Vec<&PatchItem> = items.iter().filter(|i| i.kind == kind).collect();
    let listed = now.filter(|n| all.iter().any(|i| i.same(n)));
    let bank: Vec<&PatchItem> = match listed {
        Some(n) => all.into_iter().filter(|i| i.group == n.group).collect(),
        None if forward => return all.first().copied(),
        None => return all.last().copied(),
    };
    let at = bank
        .iter()
        .position(|i| listed.is_some_and(|n| i.same(n)))?;
    let step = if forward { 1 } else { bank.len() - 1 };
    bank.get((at + step) % bank.len()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> PatchItem {
        let location = NpnoLocation {
            path: "bank.ns4b".into(),
            offset: name.len() as u64,
            len: 9,
        };
        PatchItem::new(name, location).expect("a patch")
    }

    #[test]
    fn names_give_kind_bank_and_title() {
        let i = at("Synth Preset/Bank 3/12 dB  PWM Whl.ns4y");
        assert_eq!((i.kind, i.group.as_str()), (PatchKind::Synth, "Bank 3"));
        assert_eq!(
            (i.title.as_str(), i.stem.as_str()),
            ("12 dB PWM Whl", "12 dB  PWM Whl")
        );
        assert_eq!(at("Samp Lib/Brass_Solo/Horn.nsmp4").group, "Brass Solo");
        assert_eq!(at("Live/Bank 1/Live 0.ns4l").group, "Live");
        for (ext, kind) in EXTENSIONS.into_iter().zip([0, 1, 2, 3, 3, 2]) {
            let name = format!("x.{}", ext.to_uppercase());
            assert_eq!(PatchKind::of(&name), Some(PatchKind::ALL[kind]));
        }
        assert!(PatchKind::of("a.npno").is_none() && PatchKind::of("ns4o").is_none());
        assert_eq!(PatchKind::Organ.section(), Some(PresetSection::Organ));
        let mut program = at("Program/Bank A/Ice Pad.ns4p");
        program.category = 46;
        let synth = program.part(PatchKind::Synth);
        assert_eq!(synth.sort_of_sound(), Some("Pad"));
        assert_eq!(synth.group, "Programs Bank A");
        assert!(!synth.same(&program) && i.sort_of_sound().is_none());
    }

    #[test]
    fn a_list_is_sorted_without_doubles_and_the_arrows_stay_in_the_bank() {
        let mut items: Vec<PatchItem> = [
            "B 2/z.ns4y",
            "B 1/b.ns4y",
            "B 1/a.ns4y",
            "copy/B 1/A.ns4y",
            "B 1/o.ns4o",
        ]
        .map(at)
        .into();
        tidy(&mut items);
        let titles: Vec<String> = items.iter().map(|i| i.title.to_lowercase()).collect();
        assert_eq!(titles, ["o", "a", "b", "z"]);
        let step = |now: Option<usize>, forward| {
            let now = now.map(|n| &items[n]);
            let next = neighbour(&items, PatchKind::Synth, now, forward);
            next.map(|i| i.title.to_lowercase()).unwrap_or_default()
        };
        assert_eq!(
            (step(None, true), step(None, false)),
            ("a".into(), "z".into())
        );
        assert_eq!(step(Some(1), true), "b");
        assert_eq!(step(Some(2), true), "a", "not into the next bank");
        assert_eq!(step(Some(1), false), "b");
        assert!(neighbour(&items, PatchKind::Program, None, true).is_none());
    }
}
