//! Reads organ and synth presets, programs and samples on a thread of its own (D314). The newest
//! request for a place wins; older ones are dropped, also when they are read already.

use crate::patches::{PatchItem, PatchKind};
use crate::programs;
use crossbeam_channel::{unbounded, Receiver, Sender};
use nord_core::cbin::{ProgramDecoded, SectionPreset};
use nord_core::synth::SynthSampleSound;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Most bytes read of a preset or program. ASSUMED: those of the vendor bank are under 2 KiB; the
/// limit only keeps a wrong file from being read whole.
const MAX_PRESET: usize = 64 << 10;

/// What a patch is loaded into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The organ, the synth, or with a program everything: one after the other.
    Section,
    /// The oscillator of this synth layer.
    Sample(usize),
}

impl Place {
    const COUNT: usize = 4;

    fn index(self) -> usize {
        match self {
            Self::Section => 0,
            Self::Sample(layer) => 1 + layer.min(2),
        }
    }
}

pub enum Content {
    Section(Box<SectionPreset>),
    Program(Box<ProgramDecoded>),
    Sample(Arc<SynthSampleSound>),
}

pub struct Arrived {
    pub place: Place,
    pub item: PatchItem,
    pub content: Result<Content, String>,
}

struct Job {
    place: Place,
    item: PatchItem,
    ticket: u32,
}

/// Reads and decodes the file of `item`.
pub fn read(item: &PatchItem) -> Result<Content, String> {
    let most = match item.kind {
        PatchKind::Sample => usize::MAX,
        _ => MAX_PRESET,
    };
    let bytes = item.location.head(most)?;
    let say = |e: nord_core::cbin::CbinError| format!("{}: {e}", item.title);
    Ok(match item.kind {
        PatchKind::Organ | PatchKind::Synth if programs::is_program(&bytes) => {
            let program = programs::read(&bytes).map_err(say)?;
            let section = programs::section(program, item.kind).expect("a section kind");
            Content::Section(Box::new(section))
        }
        PatchKind::Organ | PatchKind::Synth => {
            Content::Section(Box::new(SectionPreset::from_bytes(&bytes).map_err(say)?))
        }
        PatchKind::Program => Content::Program(Box::new(programs::read(&bytes).map_err(say)?)),
        PatchKind::Sample => {
            let sound = SynthSampleSound::from_nsmp4_bytes(&bytes).map_err(say)?;
            Content::Sample(Arc::new(sound))
        }
    })
}

type Tickets = Arc<[AtomicU32; Place::COUNT]>;

pub struct PatchLoader {
    /// The newest ticket of each place.
    tickets: Tickets,
    jobs: Sender<Job>,
    arrived: Receiver<(u32, Arrived)>,
    waiting: [bool; Place::COUNT],
}

impl Default for PatchLoader {
    fn default() -> Self {
        let (jobs, todo) = unbounded::<Job>();
        let (done, arrived) = unbounded();
        let tickets = Tickets::default();
        let newest = Arc::clone(&tickets);
        let work = move || {
            for Job {
                place,
                item,
                ticket,
            } in todo
            {
                if newest[place.index()].load(Ordering::Relaxed) != ticket {
                    continue;
                }
                let content = read(&item);
                let arrived = Arrived {
                    place,
                    item,
                    content,
                };
                if done.send((ticket, arrived)).is_err() {
                    return;
                }
            }
        };
        let name = std::thread::Builder::new().name("ns4-lite-patches".into());
        if let Err(e) = name.spawn(work) {
            eprintln!("[Lite] presets cannot be read: {e}");
        }
        Self {
            tickets,
            jobs,
            arrived,
            waiting: Default::default(),
        }
    }
}

impl PatchLoader {
    pub fn request(&mut self, place: Place, item: PatchItem) {
        let n = place.index();
        let ticket = self.tickets[n].fetch_add(1, Ordering::Relaxed) + 1;
        let job = Job {
            place,
            item,
            ticket,
        };
        self.waiting[n] = self.jobs.send(job).is_ok();
    }

    /// Drops everything asked for, also what is read already.
    pub fn cancel(&mut self) {
        for newest in self.tickets.iter() {
            newest.fetch_add(1, Ordering::Relaxed);
        }
        self.waiting = Default::default();
    }

    pub fn busy(&self) -> bool {
        self.waiting.contains(&true)
    }

    /// A patch that is ready, the newest of its place.
    pub fn poll(&mut self) -> Option<Arrived> {
        loop {
            let (ticket, arrived) = self.arrived.try_recv().ok()?;
            let n = arrived.place.index();
            if self.tickets[n].load(Ordering::Relaxed) == ticket {
                self.waiting[n] = false;
                return Some(arrived);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::TempDir;
    use crate::npno_file::NpnoLocation;
    use nord_core::cbin::{OrganPresetDecoded, PresetSection};
    use std::time::Duration;

    fn wait(l: &mut PatchLoader) -> Arrived {
        for _ in 0..5000 {
            if let Some(a) = l.poll() {
                return a;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("nothing arrived");
    }

    #[test]
    fn a_preset_arrives_and_a_broken_one_tells_why() {
        let dir = TempDir::new("patch-loader");
        let mut organ = OrganPresetDecoded::default();
        organ.vibrato_type = 3;
        let preset = SectionPreset::Organ(Box::new(organ));
        assert_eq!(preset.section(), PresetSection::Organ);
        let file = preset.to_file(0, 0, 0).map(|f| f.to_bytes());
        dir.write("Organ Preset/A/Gospel.ns4o", &file.expect("bytes"));
        dir.write("Organ Preset/A/Torn.ns4o", b"CBIN");
        let item = |name: &str| {
            let name = format!("Organ Preset/A/{name}.ns4o");
            let at = NpnoLocation::whole_file(&dir.path().join(&name)).expect("file");
            PatchItem::new(&name, at).expect("a patch")
        };
        let mut l = PatchLoader::default();
        l.request(Place::Section, item("Torn"));
        assert!(l.busy());
        let first = wait(&mut l);
        assert!(first.content.err().is_some_and(|e| e.starts_with("Torn")));
        // Only the newest of several.
        for _ in 0..5 {
            l.request(Place::Section, item("Torn"));
        }
        l.request(Place::Section, item("Gospel"));
        let got = wait(&mut l);
        assert_eq!(
            (got.item.title.as_str(), got.place),
            ("Gospel", Place::Section)
        );
        let Ok(Content::Section(got)) = got.content else {
            panic!("no preset");
        };
        assert!(matches!(*got, SectionPreset::Organ(o) if o.vibrato_type == 3));
        assert!(!l.busy() && l.poll().is_none());
        l.request(Place::Section, item("Gospel"));
        l.cancel();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!l.busy() && l.poll().is_none());
    }
}
