//! The library: folders, backups and the sounds found in them, and the file dialogs that add
//! to it. Files are read on worker threads.

use crate::catalog::{bank_folder, file_kinds, is_sound_file, scan_all, Listing, PianoItem, BANKS};
use crate::groups::{resolve, sort};
use crate::patches::{tidy, PatchItem, PatchKind};
use crossbeam_channel::{unbounded, Receiver, Sender};
use nord_gui::file_picker::{poll_slot, PendingPick};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// What the user wants to add.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    File,
    Sfz,
    Folder,
    Backup,
}

impl SourceKind {
    pub const ALL: [Self; 4] = [Self::File, Self::Sfz, Self::Folder, Self::Backup];

    pub fn label(self) -> &'static str {
        match self {
            Self::File => "Open sound...",
            Self::Sfz => "Load SFZ...",
            Self::Folder => "Add folder...",
            Self::Backup => "Add bank...",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Self::File => {
                "Load one piano, preset, sample or program; the other sounds of its bank join the list"
            }
            Self::Sfz => {
                "Load a sampled instrument (.sfz with its WAV files), for example a VST recorded by the \
                 Reaper script; the other SFZ in its folder join the list"
            }
            Self::Folder => {
                "List every bank, piano, preset, sample and program in a folder and the folders inside it"
            }
            Self::Backup => {
                "List the sounds inside a backup or bundle (.ns4b, .ns4pbundle, .ns3fb, .ne7b...). \
                 Of other instruments: the pianos and samples, not the programs"
            }
        }
    }

    fn pick(self, start: Option<PathBuf>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = start {
            dialog = dialog.set_directory(dir);
        }
        match self {
            Self::Backup => dialog
                .add_filter("Nord backups and bundles", &BANKS)
                .pick_file(),
            Self::Folder => dialog.pick_folder(),
            Self::Sfz => dialog.add_filter("SFZ instruments", &["sfz"]).pick_file(),
            Self::File => dialog
                .add_filter("Sounds for Nord Stage 4", &file_kinds().collect::<Vec<_>>())
                .pick_file(),
        }
    }
}

/// News for the window.
#[derive(Debug, PartialEq)]
pub enum Found {
    /// A single file that was opened for this channel.
    Piano(usize, Box<PianoItem>),
    /// A single organ or synth preset, sample or program that was opened; its bank is listed.
    Patch(Box<PatchItem>),
    /// The list changed.
    Listed,
}

/// A sound that was opened by itself.
enum Opened {
    Piano(usize, Box<PianoItem>),
    Patch(Box<PatchItem>),
}

enum Message {
    Opened(Opened),
    Listed {
        path: PathBuf,
        found: Result<Listing, String>,
        /// Stays in the library without pianos too: a drive that is not plugged in today.
        keep: bool,
    },
}

/// One folder or backup of the library.
pub struct Place {
    pub path: PathBuf,
    pub items: Vec<PianoItem>,
    pub patches: Vec<PatchItem>,
}

impl Place {
    /// Number of sounds in it.
    pub fn len(&self) -> usize {
        self.items.len() + self.patches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Sources {
    /// The pianos and presets of all places by type and name, each once.
    pub items: Vec<PianoItem>,
    /// The other sounds of all places, each once.
    pub patches: Vec<PatchItem>,
    /// A sound that was chosen in the list and waits for [`Self::take_chosen`].
    pub chosen: Option<PatchItem>,
    /// The list asked to leave this kind empty (No organ, No synth, No sample; D320).
    pub emptied: Option<PatchKind>,
    /// The sample in `chosen` was picked where the synth's own sound is chosen: it becomes the
    /// whole synth sound, not that of one layer (D321).
    pub whole_synth: bool,
    /// The LIVE channel `chosen` was picked for, `None` from a section (D324).
    pub chosen_for: Option<usize>,
    /// What the organ, the synth and its layers play, for the mark in the list.
    pub playing: Vec<PatchItem>,
    /// The list is to open with this kind of sound.
    pub show: Option<PatchKind>,
    /// The list is to open with the pianos, for the channel in the hand.
    pub show_pianos: bool,
    pub places: Vec<Place>,
    pub error: Option<String>,
    pick: Option<PendingPick>,
    /// Channel the dialog was opened for.
    pick_for: Option<usize>,
    /// A sound that was opened and needs others: they are in the bank being read.
    waiting: Option<Opened>,
    /// The library was cleared since [`Self::take_cleared`].
    cleared: bool,
    /// Sounds are loaded in the channels, the organ or the synth: the window sets it every frame,
    /// and Clear library stays on offer while it is `true`, also with no place left.
    pub holding: bool,
    /// Places still being read.
    reading: usize,
    /// Counts the times the library was cleared; what was read before is not taken.
    round: u32,
    tx: Sender<(u32, Message)>,
    rx: Receiver<(u32, Message)>,
}

impl Default for Sources {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self {
            items: Vec::new(),
            patches: Vec::new(),
            chosen: None,
            emptied: None,
            whole_synth: false,
            chosen_for: None,
            playing: Vec::new(),
            show: None,
            show_pianos: false,
            places: Vec::new(),
            error: None,
            pick: None,
            pick_for: None,
            waiting: None,
            cleared: false,
            holding: false,
            reading: 0,
            round: 0,
            tx,
            rx,
        }
    }
}

/// Reads `path` and sends what is there.
fn read(path: PathBuf, channel: Option<usize>, keep: bool, send: &impl Fn(Message)) {
    let (path, found) = if is_sound_file(&path) {
        match scan_all(&path) {
            Ok(mut one) => {
                // First the sound asked for, then its bank, which can take longer.
                if let (Some(channel), Some(item)) = (channel, one.pianos.pop()) {
                    send(Message::Opened(Opened::Piano(channel, Box::new(item))));
                }
                if let (Some(_), Some(item)) = (channel, one.patches.pop()) {
                    send(Message::Opened(Opened::Patch(Box::new(item))));
                }
                let bank = bank_folder(&path);
                let found = scan_all(&bank);
                (bank, found)
            }
            Err(e) => (path, Err(e)),
        }
    } else {
        let found = scan_all(&path);
        (path, found)
    };
    send(Message::Listed { path, found, keep });
}

impl Sources {
    /// Shows the dialog of `kind` unless one is open. A single file goes to `channel`.
    pub fn choose(&mut self, kind: SourceKind, channel: Option<usize>) {
        if self.pick.is_none() {
            let last = self.places.last().map(|p| p.path.as_path());
            let start = last.and_then(|p| if p.is_dir() { Some(p) } else { p.parent() });
            let start = start.map(Path::to_path_buf);
            self.pick_for = channel;
            self.pick = PendingPick::spawn_with(move || kind.pick(start));
        }
    }

    /// Adds `path` to the library. A single file stands for its whole bank and is also handed to
    /// `channel`, or to its section when it is not a piano.
    pub fn open(&mut self, path: PathBuf, channel: Option<usize>) {
        let send = self.sender();
        self.spawn(1, move || read(path, channel, false, &send));
    }

    fn sender(&self) -> impl Fn(Message) + Send + 'static {
        let (tx, round) = (self.tx.clone(), self.round);
        move |m| {
            let _ = tx.send((round, m));
        }
    }

    /// Brings a saved library back, in its order.
    pub fn restore(&mut self, paths: Vec<PathBuf>) {
        let send = self.sender();
        self.spawn(paths.len(), move || {
            for path in paths {
                read(path, None, true, &send);
            }
        });
    }

    fn spawn(&mut self, places: usize, work: impl FnOnce() + Send + 'static) {
        let name = std::thread::Builder::new().name("ns4-lite-scan".into());
        match name.spawn(work) {
            Ok(_) => self.reading += places,
            Err(e) => self.error = Some(format!("cannot read the sounds: {e}")),
        }
    }

    pub fn is_scanning(&self) -> bool {
        self.reading > 0
    }

    /// Takes a place off the library; pianos that are loaded stay loaded.
    pub fn remove(&mut self, path: &Path) {
        self.places.retain(|p| p.path != path);
        self.merge();
    }

    /// Empties the library, also of what is still being read. Files stay where they are; the window
    /// takes the loaded sounds off, see [`Self::take_cleared`].
    pub fn clear(&mut self) {
        self.holding = false;
        self.round = self.round.wrapping_add(1);
        self.reading = 0;
        self.cleared = true;
        (self.waiting, self.error, self.chosen) = (None, None, None);
        self.whole_synth = false;
        self.chosen_for = None;
        self.places.clear();
        self.merge();
    }

    /// `true` once after the library was cleared.
    pub fn take_cleared(&mut self) -> bool {
        std::mem::take(&mut self.cleared)
    }

    /// The kind the list asked to leave empty since the last call.
    pub fn take_emptied(&mut self) -> Option<PatchKind> {
        self.emptied.take()
    }

    /// The sound that was chosen in the list since the last call.
    pub fn take_chosen(&mut self) -> Option<PatchItem> {
        self.chosen.take()
    }

    /// The library as it is written to the settings file.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.places.iter().map(|p| p.path.clone()).collect()
    }

    fn merge(&mut self) {
        let mut seen = HashSet::new();
        let all = self.places.iter().flat_map(|p| &p.items);
        // The same piano in a folder and in a backup is one piano, and so is a preset.
        let hashes = |i: &PianoItem| {
            let parts = i.preset.iter().flat_map(|p| &p.parts);
            parts.map(|p| p.hash).collect::<Vec<u32>>()
        };
        let new = all.filter(|i| seen.insert((i.title.to_lowercase(), i.location.len, hashes(i))));
        self.items = new.cloned().collect();
        resolve(&mut self.items);
        sort(&mut self.items);
        let patches = self.places.iter().flat_map(|p| &p.patches);
        self.patches = patches.cloned().collect();
        tidy(&mut self.patches);
    }

    /// Per-frame step. A place that cannot be read leaves the list as it is.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Found> {
        if let Some(path) = poll_slot(&mut self.pick, ctx) {
            self.open(path, self.pick_for);
        }
        let (round, message) = self.rx.try_recv().ok()?;
        if round != self.round {
            return None;
        }
        let (path, found, keep) = match message {
            Message::Opened(Opened::Piano(channel, item)) if item.preset.is_none() => {
                return Some(Found::Piano(channel, item));
            }
            Message::Opened(opened) => {
                self.waiting = Some(opened);
                return None;
            }
            Message::Listed { path, found, keep } => (path, found, keep),
        };
        self.reading = self.reading.saturating_sub(1);
        self.error = found.as_ref().err().cloned();
        if found.is_err() && !keep {
            return None;
        }
        let found = found.unwrap_or_default();
        let (items, patches) = (found.pianos, found.patches);
        match self.places.iter_mut().find(|p| p.path == path) {
            Some(place) => (place.items, place.patches) = (items, patches),
            None => {
                // A folder takes the place of the folders inside it.
                self.places.retain(|p| !p.path.starts_with(&path));
                self.places.push(Place {
                    path,
                    items,
                    patches,
                });
            }
        }
        self.merge();
        Some(self.waiting_sound().unwrap_or(Found::Listed))
    }

    /// The opened preset or program, once the list has its sounds or nothing more is being read.
    fn waiting_sound(&mut self) -> Option<Found> {
        let asked = match self.waiting.take()? {
            Opened::Patch(item) => return Some(Found::Patch(item)),
            Opened::Piano(channel, item) => (channel, item),
        };
        let found = self.waiting_preset(&asked.1);
        if found.is_none() {
            self.waiting = Some(Opened::Piano(asked.0, asked.1));
            return None;
        }
        Some(Found::Piano(asked.0, found?))
    }

    fn waiting_preset(&self, asked: &PianoItem) -> Option<Box<PianoItem>> {
        let choice = asked.choice();
        let listed = self.items.iter().find(|i| i.is(&choice)).cloned();
        let listed = listed.filter(|i| i.is_playable() || self.reading == 0);
        if listed.is_none() && self.reading > 0 {
            return None;
        }
        Some(Box::new(listed.unwrap_or_else(|| asked.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{archive, npno, preset, StrokeSpec, TempDir};

    fn settle(s: &mut Sources) -> Vec<Found> {
        let ctx = egui::Context::default();
        let mut got = Vec::new();
        for _ in 0..5000 {
            got.extend(s.poll(&ctx));
            if !s.is_scanning() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        got
    }

    fn bank(dir: &TempDir) {
        for (file, kind) in [("Grand/A.npno", 0), ("Clavinet/C.npno", 3)] {
            let raw = npno("x", kind, 1, &[StrokeSpec::default()]);
            dir.write(&format!("bank/{file}"), &raw);
        }
    }

    fn titles(s: &Sources) -> Vec<&str> {
        s.items.iter().map(|i| i.title.as_str()).collect()
    }

    #[test]
    fn one_file_goes_to_its_channel_and_lists_its_whole_bank() {
        let dir = TempDir::new("sources-file");
        bank(&dir);
        let mut s = Sources::default();
        s.open(dir.path().join("bank/Clavinet/C.npno"), Some(3));
        let got = settle(&mut s);
        assert!(matches!(&got[0], Found::Piano(3, i) if i.title == "C"));
        assert_eq!(got[1], Found::Listed);
        assert_eq!(titles(&s), ["A", "C"]);
        assert_eq!(s.paths(), [dir.path().join("bank")]);
    }

    #[test]
    fn a_preset_file_arrives_with_its_pianos_and_a_copy_is_listed_once() {
        let dir = TempDir::new("sources-preset");
        let raw = npno("x", 2, 1, &[StrokeSpec::default()]);
        let night = preset(&[("EP", 1.0, 0)]);
        dir.write("bank/Piano/Electric/EP.npno", &raw);
        let file = dir.write("bank/Piano Preset/Bank 1/Night.ns4n", &night);
        let mut s = Sources::default();
        s.open(file, Some(2));
        let got = settle(&mut s);
        let Some(Found::Piano(2, item)) = got.last() else {
            panic!("{got:?}");
        };
        assert!(item.is_playable() && item.title == "Night");
        let zip = archive(&[
            ("Piano/Electric/EP.npno", &raw),
            ("Piano Preset/Bank 1/Night.ns4n", &night),
        ]);
        s.open(dir.write("copy.ns4b", &zip), None);
        settle(&mut s);
        assert_eq!(titles(&s), ["EP", "Night"]);
        assert_eq!(s.places.len(), 2);
        s.remove(&dir.path().join("bank"));
        assert!(
            s.items.iter().all(PianoItem::is_playable),
            "from the backup"
        );
    }

    #[test]
    fn places_add_up_without_doubles_and_can_be_removed() {
        let dir = TempDir::new("sources-add");
        bank(&dir);
        let raw = npno("x", 0, 1, &[StrokeSpec::default()]);
        dir.write("more/A.npno", &raw);
        dir.write("more/B.npno", &raw);
        let mut s = Sources::default();
        let (inner, all, more) = ("bank/Grand", "bank", "more");
        for place in [inner, all, more] {
            s.open(dir.path().join(place), None);
            settle(&mut s);
        }
        assert_eq!(titles(&s), ["A", "B", "C"]);
        assert_eq!(s.paths(), [all, more].map(|p| dir.path().join(p)));
        s.remove(&dir.path().join(all));
        assert_eq!(titles(&s), ["A", "B"]);
    }

    #[test]
    fn a_cleared_library_is_empty_at_once_and_can_be_filled_again() {
        let dir = TempDir::new("sources-clear");
        bank(&dir);
        dir.write("bank/Synth Preset/Bank 1/Lead.ns4y", b"CBIN");
        let mut s = Sources::default();
        s.open(dir.path().join("bank"), None);
        settle(&mut s);
        assert_eq!((s.items.len(), s.patches.len()), (2, 1));
        s.error = Some("old".into());
        s.open(dir.path().join("bank"), Some(0));
        s.clear();
        assert!(s.items.is_empty() && s.patches.is_empty() && s.paths().is_empty());
        assert!(s.error.is_none() && !s.is_scanning());
        assert!(s.take_cleared() && !s.take_cleared());
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(settle(&mut s), [], "what was still being read stays out");
        assert!(s.items.is_empty());
        s.open(
            dir.path().join("bank/Synth Preset/Bank 1/Lead.ns4y"),
            Some(3),
        );
        let got = settle(&mut s);
        assert!(
            matches!(&got[..], [Found::Patch(p)] if p.title == "Lead"),
            "{got:?}"
        );
        assert_eq!((s.items.len(), s.patches.len()), (2, 1), "the whole bank");
    }

    #[test]
    fn a_bad_place_is_reported_and_only_a_saved_one_is_remembered() {
        let dir = TempDir::new("sources-bad");
        bank(&dir);
        let mut s = Sources::default();
        let (away, good) = (dir.path().join("usb.ns4b"), dir.path().join("bank"));
        s.restore(vec![away.clone(), good.clone()]);
        settle(&mut s);
        assert_eq!((s.items.len(), s.paths()), (2, vec![away, good]));
        s.open(dir.path().join("missing.npno"), Some(0));
        assert_eq!(settle(&mut s), []);
        assert!(s.error.is_some());
        assert_eq!((s.items.len(), s.places.len()), (2, 2));
    }

    #[test]
    fn every_kind_has_its_own_label() {
        let l = SourceKind::ALL.map(SourceKind::label);
        let mut unique = l.to_vec();
        unique.dedup();
        assert_eq!(unique.len(), l.len());
        assert!(SourceKind::ALL.iter().all(|k| !k.tip().is_empty()));
    }

    #[test]
    fn an_sfz_opened_for_a_channel_goes_to_it_and_its_folder_is_listed() {
        let dir = TempDir::new("sources-sfz");
        let pad = dir.write("Pad/Pad.sfz", b"<region> sample=a.wav\n");
        dir.write("Pad/Lead.sfz", b"<region> sample=b.wav\n");
        let mut s = Sources::default();
        s.open(pad, Some(3));
        let found = settle(&mut s);
        let opened = found.iter().find_map(|f| match f {
            Found::Piano(3, item) => Some(item.title.clone()),
            _ => None,
        });
        assert_eq!(opened.as_deref(), Some("Pad"));
        assert_eq!(
            s.items.len(),
            2,
            "the other SFZ of its folder join the list"
        );
    }
}
