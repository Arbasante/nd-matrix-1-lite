//! Lists the sounds of a source without decoding one: a bank (`.ns4b` backup or a bundle), a folder
//! of banks and of files as they come out of one, or a single file. Pianos and piano presets are read here, the rest is named by
//! `patches.rs`.

use crate::groups::{self, sort};
use crate::npno_file::NpnoLocation;
use crate::patches::{tidy, PatchItem, PatchKind, EXTENSIONS};
use crate::preset::{Choice, Preset, MAX_BYTES};
use crate::programs;
use nord_core::cbin::{Ns4BackupArchive, Ns4BackupEntry};
use nord_core::piano::PianoCategory;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Folder levels searched below the chosen one. ASSUMED: the vendor piano bank downloads nest one
/// folder per type; the extra levels cover a folder that holds several banks.
const MAX_DEPTH: usize = 4;
/// Bytes of the `CBIN` header, enough for the piano type.
const HEADER: usize = 48;

/// One piano or preset that can be loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct PianoItem {
    pub title: String,
    /// File name without the extension, as a preset names its pianos.
    pub stem: String,
    pub preset: Option<Preset>,
    pub category: Option<PianoCategory>,
    pub location: NpnoLocation,
}

impl PianoItem {
    /// Name of the group in the list: the piano type, or the kind of preset.
    pub fn type_label(&self) -> &'static str {
        match (&self.preset, self.category) {
            (Some(p), _) if p.of_program => "From programs",
            (Some(p), _) if p.parts.len() > 1 => "Layered presets",
            (Some(_), kind) => kind.map_or("Other presets", |c| groups::PRESETS[c.index().min(5)]),
            (None, _) if is_sfz(&self.location.path) => SFZ_GROUP,
            (None, kind) => kind.map_or("Other", PianoCategory::label),
        }
    }

    /// `false` for a preset whose pianos are not in the library.
    pub fn is_playable(&self) -> bool {
        self.preset.as_ref().is_none_or(Preset::is_complete)
    }

    pub fn choice(&self) -> Choice {
        Choice {
            title: self.title.clone(),
            location: self.location.clone(),
            preset: self.preset.clone(),
        }
    }

    /// `true` when `choice` is this item, also from another copy of the bank.
    pub fn is(&self, choice: &Choice) -> bool {
        let same = |t: &str| t.to_lowercase();
        self.location == choice.location
            || self.preset.is_some() == choice.preset.is_some()
                && same(&self.title) == same(&choice.title)
    }

    pub fn megabytes(&self) -> f64 {
        self.location.len as f64 / f64::from(1 << 20)
    }
}

/// Group of the list that holds the SFZ instruments (sampled sounds, for example of a VST).
pub const SFZ_GROUP: &str = "SFZ";

/// An SFZ instrument: a text file that names its WAV recordings.
pub fn is_sfz(path: &Path) -> bool {
    has_ext(path, "sfz")
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn stem_of(name: &str) -> &str {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.rsplit_once('.').map_or(file, |(s, _)| s)
}

/// Runs of spaces joined (`Marimba  6.1` reads `Marimba 6.1`).
fn title_of(stem: &str) -> String {
    stem.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn item(name: &str, location: NpnoLocation) -> Option<PianoItem> {
    let stem = stem_of(name).to_string();
    if is_sfz(Path::new(name)) {
        return Some(PianoItem {
            title: title_of(&stem),
            stem,
            preset: None,
            category: None,
            location,
        });
    }
    if has_ext(Path::new(name), "ns4n") {
        return Some(PianoItem {
            title: title_of(&stem),
            stem,
            preset: Some(Preset::read(&location.head(MAX_BYTES).ok()?)?),
            category: None,
            location,
        });
    }
    let head = location.head(HEADER).ok()?;
    if head.get(..4) != Some(b"CBIN") || head.get(8..12) != Some(b"npno") {
        return None;
    }
    Some(PianoItem {
        title: title_of(&stem),
        stem,
        preset: None,
        category: PianoCategory::from_npno_header(&head)
            .or_else(|| PianoCategory::from_entry_path(name)),
        location,
    })
}

/// Where the bytes of the stored archive entry `e` start: after its local header, whose name and
/// extra lengths may differ from the central directory's.
fn entry_location(file: &mut File, path: &Path, e: &Ns4BackupEntry) -> Option<NpnoLocation> {
    if e.compression_method != 0 {
        return None;
    }
    let mut h = [0u8; 30];
    file.seek(SeekFrom::Start(e.local_header_offset)).ok()?;
    file.read_exact(&mut h).ok()?;
    if &h[..4] != b"PK\x03\x04" {
        return None;
    }
    let word = |i: usize| u64::from(u16::from_le_bytes([h[i], h[i + 1]]));
    let location = NpnoLocation {
        path: path.to_path_buf(),
        offset: e.local_header_offset + 30 + word(26) + word(28),
        len: e.uncompressed_size,
    };
    let end = location.offset.checked_add(location.len)?;
    (end <= file.metadata().ok()?.len()).then_some(location)
}

/// Everything found at one place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub pianos: Vec<PianoItem>,
    pub patches: Vec<PatchItem>,
}

impl Listing {
    pub fn len(&self) -> usize {
        self.pianos.len() + self.patches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn add(&mut self, name: &str, location: NpnoLocation) {
        let Some(mut patch) = PatchItem::new(name, location.clone()) else {
            self.pianos.extend(item(name, location));
            return;
        };
        let most = match patch.kind {
            // Its category is its folder.
            PatchKind::Sample => 0,
            PatchKind::Program => MAX_BYTES,
            PatchKind::Organ | PatchKind::Synth => HEADER,
        };
        let head = match most {
            0 => Vec::new(),
            n => patch.location.head(n).unwrap_or_default(),
        };
        if let Some(Ok(id)) = head.get(16..20).map(<[u8; 4]>::try_from) {
            patch.category = u32::from_le_bytes(id);
        }
        if patch.kind == PatchKind::Program {
            let (patches, piano) = programs::parts(&patch, &head);
            self.patches.extend(patches);
            self.pianos.extend(piano);
        }
        self.patches.push(patch);
    }
}

/// Files that hold a whole bank. All are stored zip archives with the same folders; pianos and
/// samples are the same files for every instrument, programs of another instrument than the
/// Stage 4 are passed over.
///
/// VERIFIED: the first eight, and `ng2b`, `nw2b` and `np6b` (Nord Grand, Wave 2 and Piano 6
/// factory restores, D320), by listing one vendor file of each and reading all its sounds
/// (`bank_tests.rs`). ASSUMED: the others, the backup or bundle of the same instruments by the same
/// naming; a file that is no archive is reported.
pub const BANKS: [&str; 15] = [
    "ns4b",
    "ns4pbundle",
    "ns3fb",
    "ng2pbundle",
    "nw2pbundle",
    "np5pbundle",
    "ne6pbundle",
    "ne7b",
    "ng2b",
    "nw2b",
    "np5b",
    "ne6b",
    "ne7pbundle",
    "np6b",
    "np6pbundle",
];

/// A backup or bundle.
pub fn is_bank_file(path: &Path) -> bool {
    BANKS.iter().any(|ext| has_ext(path, ext))
}

fn scan_archive(path: &Path) -> Result<Listing, String> {
    let archive = Ns4BackupArchive::open(path).map_err(|e| format!("{e:?}"))?;
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut entries = archive.entries_with_ext(".npno");
    entries.extend(archive.entries_with_ext(".ns4n"));
    for ext in EXTENSIONS {
        entries.extend(archive.entries_with_ext(&format!(".{ext}")));
    }
    let mut out = Listing::default();
    for e in entries {
        if let Some(location) = entry_location(&mut file, path, e) {
            out.add(&e.name, location);
        }
    }
    Ok(out)
}

fn scan_folder(dir: &Path, depth: usize, out: &mut Listing) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            if depth < MAX_DEPTH {
                // A folder that cannot be read does not hide the others.
                let _ = scan_folder(&path, depth + 1, out);
            }
        } else if is_sound_file(&path) {
            if let Ok(location) = NpnoLocation::whole_file(&path) {
                out.add(&path.to_string_lossy(), location);
            }
        } else if is_bank_file(&path) {
            // Nor does a damaged bank.
            if let Ok(found) = scan_archive(&path) {
                out.pianos.extend(found.pianos);
                out.patches.extend(found.patches);
            }
        }
    }
    Ok(())
}

/// The sounds at `path`, by type and then by name. An error when there is none. The piano presets
/// do not know their pianos yet: see [`groups::resolve`].
pub fn scan_all(path: &Path) -> Result<Listing, String> {
    let mut items = Listing::default();
    if path.is_dir() {
        scan_folder(path, 0, &mut items)?;
    } else if is_bank_file(path) {
        items = scan_archive(path)?;
    } else {
        let location = NpnoLocation::whole_file(path)?;
        items.add(&path.to_string_lossy(), location);
    }
    if items.is_empty() {
        return Err(format!("no sounds found in {}", path.display()));
    }
    sort(&mut items.pianos);
    tidy(&mut items.patches);
    Ok(items)
}

/// The pianos and piano presets at `path`.
pub fn scan(path: &Path) -> Result<Vec<PianoItem>, String> {
    scan_all(path).map(|found| found.pianos)
}

/// Every kind of file that can be opened by itself.
pub fn file_kinds() -> impl Iterator<Item = &'static str> {
    ["npno", "ns4n", "sfz"].into_iter().chain(EXTENSIONS)
}

/// A file that can be opened by itself.
pub fn is_sound_file(path: &Path) -> bool {
    file_kinds().any(|ext| has_ext(path, ext))
}

/// Folders of an unpacked backup whose files use the sounds beside them.
const PRESET_FOLDERS: [&str; 6] = [
    "Piano Preset",
    "Organ Preset",
    "Synth Preset",
    "Samp Lib",
    "Program",
    "Live",
];

/// The folder with all pianos that belong to the file `path`: its folder, or the one above when
/// its folder is named after a piano type, as in the vendor's bank downloads. For a preset of an
/// unpacked backup it is the whole backup. A file on the top level of a drive stands for itself.
pub fn bank_folder(path: &Path) -> PathBuf {
    let presets = path.ancestors().find(|a| {
        let name = a.file_name().unwrap_or_default();
        PRESET_FOLDERS.iter().any(|p| name.eq_ignore_ascii_case(p))
    });
    if let Some(bank) = presets
        .and_then(Path::parent)
        .filter(|b| b.parent().is_some())
    {
        return bank.to_path_buf();
    }
    let Some(folder) = path.parent().filter(|f| f.parent().is_some()) else {
        return path.to_path_buf();
    };
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let typed = PianoCategory::ALL.iter().any(|c| {
        let label = c.label();
        name.get(..label.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(label))
    });
    let above = folder.parent().filter(|a| typed && a.parent().is_some());
    above.unwrap_or(folder).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{archive, npno, StrokeSpec, TempDir};
    use crate::npno_file::{load, LoadControl};

    fn piano(name: &str, category: u16) -> Vec<u8> {
        npno(name, category, 1, &[StrokeSpec::default()])
    }

    fn titles(items: &[PianoItem]) -> Vec<(&str, &str)> {
        items
            .iter()
            .map(|i| (i.type_label(), i.title.as_str()))
            .collect()
    }

    #[test]
    fn a_folder_lists_nested_pianos_by_type_and_skips_other_files() {
        let dir = TempDir::new("folder");
        dir.write("Electric/EP  1.npno", &piano("EP", 2));
        dir.write("Grand/b.npno", &piano("B", 0));
        dir.write("Grand/A grand.NPNO", &piano("A", 0));
        dir.write("Grand/readme.txt", b"text");
        dir.write("Grand/fake.npno", b"not a piano at all, only a name");
        let items = scan(dir.path()).expect("scan");
        let want = [("Grand", "A grand"), ("Grand", "b"), ("Electric", "EP 1")];
        assert_eq!(titles(&items), want);
    }

    #[test]
    fn sfz_instruments_are_listed_in_their_own_group_after_the_pianos() {
        let dir = TempDir::new("catalog-sfz");
        dir.write("Grand/b.npno", &piano("B", 0));
        dir.write(
            "Sonidos/My  Pad/My  Pad.sfz",
            b"<region> sample=samples/a.wav\n",
        );
        dir.write("Sonidos/My  Pad/samples/a.wav", b"RIFF");
        let items = scan(dir.path()).expect("scan");
        assert_eq!(titles(&items), [("Grand", "b"), (SFZ_GROUP, "My Pad")]);
        assert!(is_sound_file(Path::new("x/Pad.SFZ")) && file_kinds().any(|k| k == "sfz"));
        assert!(
            !is_sound_file(Path::new("x/a.wav")),
            "the recordings are not listed"
        );
    }

    #[test]
    fn a_backup_lists_its_pianos_and_they_load_from_inside_it() {
        let dir = TempDir::new("backup");
        let (g, e) = (piano("Inner Grand", 0), piano("Inner EP", 2));
        let zip = archive(&[
            ("meta.xml", b"<x/>"),
            ("Piano/Grand/Inner Grand.npno", &g),
            ("Program/A/One.ns4p", b"CBIN"),
            ("Piano/Electric/Inner EP.npno", &e),
        ]);
        let path = dir.write("b.ns4b", &zip);
        let all = scan_all(&path).expect("scan");
        let patches: Vec<&str> = all.patches.iter().map(|p| p.title.as_str()).collect();
        assert_eq!((patches, all.len()), (vec!["One"], 3));
        let items = all.pianos;
        let want = [("Grand", "Inner Grand"), ("Electric", "Inner EP")];
        assert_eq!(titles(&items), want);
        let s = load(&items[1].location, 2, &LoadControl::default()).expect("load");
        assert_eq!(s.name, "Inner EP");
    }

    #[test]
    fn every_kind_of_bank_is_listed_alone_and_from_its_folder() {
        let dir = TempDir::new("bundles");
        for (n, ext) in BANKS.iter().enumerate() {
            let (grand, sample) = (
                format!("Piano/Grand/G{n}.npno"),
                format!("Samp Lib/A/S{n}.nsmp3"),
            );
            let zip = archive(&[
                (grand.as_str(), &piano("G", 0)),
                (sample.as_str(), b"CBIN"),
                ("Program/Bank A/Other.ne7p", b"CBIN"),
            ]);
            let path = dir.write(&format!("in/Bank {n}.{}", ext.to_uppercase()), &zip);
            let one = scan_all(&path).expect("bank");
            assert_eq!((one.pianos.len(), one.patches.len()), (1, 1), "{ext}");
            assert_eq!(one.patches[0].kind, PatchKind::Sample);
        }
        dir.write("in/broken.ns4pbundle", b"no bank");
        let all = scan_all(dir.path()).expect("folder");
        let n = BANKS.len();
        assert_eq!((all.pianos.len(), all.patches.len()), (n, n));
        assert!(is_bank_file(Path::new("Nord Piano 6 Factory Restore.np6b")));
    }

    #[test]
    fn a_file_belongs_to_the_bank_above_its_type_folder() {
        let dir = TempDir::new("root");
        let at = |p: &str| dir.path().join(p);
        assert_eq!(bank_folder(&at("b/Clavinet/c.npno")), at("b"));
        assert_eq!(bank_folder(&at("b/grand/c.npno")), at("b"));
        assert_eq!(bank_folder(&at("b/mine/c.npno")), at("b/mine"));
        assert_eq!(bank_folder(&at("b/Piano Preset/Bank 1/x.ns4n")), at("b"));
        assert_eq!(bank_folder(&at("b/Samp Lib/Bass/x.nsmp4")), at("b"));
        assert!(is_sound_file(&at("x.ns4n")) && is_sound_file(&at("x.NS4P")));
        assert!(!is_sound_file(&at("x.ns4b")) && !is_sound_file(&at("x.txt")));
    }

    #[test]
    fn single_files_and_sources_without_pianos() {
        let dir = TempDir::new("single");
        let one = dir.write("One.npno", &piano("One", 9));
        let items = scan(&one).expect("scan");
        assert_eq!(titles(&items), [("Other", "One")]);
        assert!(items[0].megabytes() > 0.0);
        let empty = dir.write("sub/none.txt", b"");
        assert!(scan(empty.parent().expect("dir")).is_err());
        assert!(scan(&dir.write("x.ns4b", b"not a zip")).is_err());
        assert!(scan(&dir.path().join("missing.npno")).is_err());
    }
}
