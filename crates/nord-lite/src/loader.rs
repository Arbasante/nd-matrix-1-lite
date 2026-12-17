//! Background piano loads for the eight channels.
//!
//! Each channel has two lanes, for the two pianos a preset can have (D313); lane `i + CHANNELS` is
//! the second piano of channel `i`. Each lane wants at most one piano. A newer choice replaces the older one, and a load nobody
//! wants any more stops at the next stroke. One piano loads at a time, on every free core, the
//! latest click first; the same piano asked for on several channels is decoded once and shared.

use crate::cache::SoundCache;
use crate::memory::NO_ROOM;
use crate::npno_file::{load, load_threads, LoadControl, NpnoLocation};
use crossbeam_channel::{unbounded, Receiver, Sender};
use nord_core::engine::{RACK_CHANNELS, RACK_PARTS};
use nord_core::piano::NpnoSound;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Piano channels.
pub const CHANNELS: usize = RACK_CHANNELS;
const LANES: usize = RACK_CHANNELS * RACK_PARTS;

/// A finished load for one lane.
pub struct Loaded {
    pub channel: usize,
    /// 0, or 1 for the second piano of a preset.
    pub part: usize,
    pub sound: Result<Arc<NpnoSound>, String>,
    /// Time from the click to the sound; zero when it was still in memory.
    pub took: Duration,
}

struct Job {
    id: u64,
    key: NpnoLocation,
    ctl: Arc<LoadControl>,
}

type JobResult = (u64, Result<NpnoSound, String>);

/// What a lane waits for.
struct Want {
    key: NpnoLocation,
    since: Instant,
    /// Number of the click; the highest loads first.
    order: u64,
}

pub struct PianoLoader {
    cache: SoundCache,
    wanted: [Option<Want>; LANES],
    job: Option<Job>,
    next_id: u64,
    /// Every piano nobody plays leaves memory as soon as the engine lets go of it (Clear library).
    flush: bool,
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
}

impl Default for PianoLoader {
    fn default() -> Self {
        Self::new(SoundCache::default())
    }
}

impl PianoLoader {
    pub fn new(cache: SoundCache) -> Self {
        let (tx, rx) = unbounded();
        Self {
            cache,
            wanted: Default::default(),
            job: None,
            next_id: 0,
            flush: false,
            tx,
            rx,
        }
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Asks for the piano at `key` on `channel`; [`Self::poll`] delivers it.
    pub fn request(&mut self, channel: usize, key: NpnoLocation) {
        self.request_all(channel, vec![key]);
    }

    /// Asks for the pianos `keys` on the lanes of `channel` in the place of what they wait for.
    pub fn request_all(&mut self, channel: usize, keys: Vec<NpnoLocation>) {
        self.flush &= keys.is_empty();
        let mut keys = keys.into_iter();
        for lane in (channel..LANES).step_by(CHANNELS) {
            let key = keys.next();
            self.want(lane, key);
        }
        self.update_job();
    }

    fn want(&mut self, lane: usize, key: Option<NpnoLocation>) {
        self.wanted[lane] = key.map(|key| Want {
            key,
            since: Instant::now(),
            order: self.new_id(),
        });
    }

    /// `channel` no longer waits for a piano.
    pub fn cancel(&mut self, channel: usize) {
        self.request_all(channel, Vec::new());
    }

    /// Stops a load nobody wants and starts the next one.
    fn update_job(&mut self) {
        let wants = |k: &NpnoLocation| self.wanted.iter().flatten().any(|w| w.key == *k);
        if let Some(job) = self.job.take_if(|j| !wants(&j.key)) {
            job.ctl.cancel.store(true, Ordering::Relaxed);
        }
        if self.job.is_some() {
            return;
        }
        let waiting = self.wanted.iter().flatten();
        let next = waiting
            .filter(|w| !self.cache.contains(&w.key))
            .max_by_key(|w| w.order);
        let Some(key) = next.map(|w| w.key.clone()) else {
            return;
        };
        let (id, ctl) = (self.new_id(), Arc::new(LoadControl::default()));
        self.job = Some(Job {
            id,
            key: key.clone(),
            ctl: Arc::clone(&ctl),
        });
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("ns4-lite-piano".into())
            .spawn(move || {
                let _ = tx.send((id, load(&key, load_threads(), &ctl)));
            });
        if let Err(e) = spawned {
            let failed = Err(format!("cannot start the load: {e}"));
            let _ = self.tx.send((id, failed));
        }
    }

    /// Percent decoded of the `pianos` that `channel` asked for; zero while it waits for its turn.
    pub fn progress(&self, channel: usize, pianos: usize) -> Option<u32> {
        let lanes = self.wanted[channel..].iter().step_by(CHANNELS);
        let left = lanes.flatten().map(|want| {
            let job = self.job.as_ref().filter(|j| j.key == want.key);
            100 - job.map_or(0, |j| j.ctl.percent.load(Ordering::Relaxed).min(100))
        });
        let left: Vec<u32> = left.collect();
        let all = 100 * pianos.max(left.len()).max(1) as u32;
        (!left.is_empty()).then(|| 100 * (all - left.iter().sum::<u32>()) / all)
    }

    /// `true` while a channel waits for its piano.
    pub fn busy(&self) -> bool {
        self.wanted.iter().any(Option::is_some)
    }

    /// Lets go of every piano: the ones no channel plays leave memory from the next [`Self::poll`]
    /// on, the others once the engine no longer holds them. A new request stops it.
    pub fn forget_all(&mut self) {
        for lane in 0..LANES {
            self.want(lane, None);
        }
        self.update_job();
        self.flush = true;
    }

    /// Memory the pianos take.
    pub fn bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Frees the pianos no channel plays; `false` when there are none. Waits until they are gone:
    /// the next load looks at the free memory.
    fn make_room(&mut self) -> bool {
        !self.cache.trim_to(0).is_empty()
    }

    /// Finished loads since the last call. Never blocks.
    pub fn poll(&mut self) -> Vec<Loaded> {
        let mut out = Vec::new();
        while let Ok((id, result)) = self.rx.try_recv() {
            // The result of a cancelled load is dropped.
            let Some(job) = self.job.take_if(|j| j.id == id) else {
                continue;
            };
            match result {
                Ok(sound) => self.cache.insert(job.key, Arc::new(sound)),
                // The recent pianos nobody plays make room, and the load starts again.
                Err(e) if e.starts_with(NO_ROOM) && self.make_room() => {}
                Err(e) => {
                    for (lane, wanted) in self.wanted.iter_mut().enumerate() {
                        if let Some(w) = wanted.take_if(|w| w.key == job.key) {
                            out.push(Loaded {
                                channel: lane % CHANNELS,
                                part: lane / CHANNELS,
                                sound: Err(e.clone()),
                                took: w.since.elapsed(),
                            });
                        }
                    }
                }
            }
        }
        for (lane, wanted) in self.wanted.iter_mut().enumerate() {
            let sound = wanted.as_ref().and_then(|w| self.cache.get(&w.key));
            let Some(sound) = sound else { continue };
            if let Some(w) = wanted.take() {
                out.push(Loaded {
                    channel: lane % CHANNELS,
                    part: lane / CHANNELS,
                    sound: Ok(sound),
                    took: w.since.elapsed(),
                });
            }
        }
        self.update_job();
        // Trimmed only when nothing was handed out just now: the engine must hold it first.
        let old = if out.is_empty() && self.flush {
            self.flush = self.cache.bytes() > 0;
            self.cache.trim_to(0)
        } else if out.is_empty() {
            self.cache.trim()
        } else {
            Vec::new()
        };
        if !old.is_empty() {
            // Freeing hundreds of megabytes takes a while: not on the UI thread.
            let _ = std::thread::Builder::new()
                .name("ns4-lite-free".into())
                .spawn(move || drop(old));
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{npno, StrokeSpec, TempDir};

    fn wait(l: &mut PianoLoader, n: usize) -> Vec<Loaded> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut out = Vec::new();
        while out.len() < n && Instant::now() < end {
            out.extend(l.poll());
            std::thread::sleep(Duration::from_millis(1));
        }
        out
    }

    fn piano(dir: &TempDir, name: &str) -> NpnoLocation {
        let raw = npno(name, 0, 1, &vec![StrokeSpec::default(); 40]);
        NpnoLocation::whole_file(&dir.write(&format!("{name}.npno"), &raw)).expect("meta")
    }

    #[test]
    fn the_latest_choice_of_a_channel_wins_and_the_others_still_load() {
        let dir = TempDir::new("latest");
        let (x, y, z) = (piano(&dir, "X"), piano(&dir, "Y"), piano(&dir, "Z"));
        let mut l = PianoLoader::default();
        l.request(7, z);
        l.request(0, x);
        l.request(0, y);
        assert!(l.busy() && l.progress(0, 1).is_some());
        let mut got: Vec<(usize, String)> = wait(&mut l, 2)
            .into_iter()
            .map(|d| (d.channel, d.sound.expect("sound").name.clone()))
            .collect();
        got.sort();
        assert_eq!(got, [(0, "Y".to_string()), (7, "Z".to_string())]);
        assert!(!l.busy() && l.progress(0, 1).is_none());
        std::thread::sleep(Duration::from_millis(50));
        assert!(l.poll().is_empty(), "X never arrives");
    }

    #[test]
    fn two_channels_share_one_copy_and_a_recent_piano_needs_no_file() {
        let dir = TempDir::new("share");
        let x = piano(&dir, "X");
        let mut l = PianoLoader::default();
        l.request(0, x.clone());
        l.request(1, x.clone());
        let got = wait(&mut l, 2);
        let s: Vec<_> = got.iter().map(|d| d.sound.as_ref().expect("ok")).collect();
        assert!(Arc::ptr_eq(s[0], s[1]));
        std::fs::remove_file(&x.path).expect("remove");
        l.request(0, x);
        let again = l.poll();
        assert!(Arc::ptr_eq(again[0].sound.as_ref().expect("cached"), s[0]));
    }

    #[test]
    fn forgetting_all_empties_the_memory_once_nobody_plays_the_pianos() {
        let dir = TempDir::new("forget");
        let (x, y) = (piano(&dir, "X"), piano(&dir, "Y"));
        let mut l = PianoLoader::default();
        l.request(0, x);
        let played = wait(&mut l, 1).remove(0).sound.expect("sound");
        l.request(1, y.clone());
        drop(wait(&mut l, 1));
        assert!(l.bytes() > 0);
        l.forget_all();
        assert!(!l.busy());
        l.poll();
        assert!(l.bytes() > 0, "the engine still plays X");
        drop(played);
        l.poll();
        assert_eq!(l.bytes(), 0, "both left memory, under the budget too");
        assert!(!l.flush || l.poll().is_empty());
        // A new piano after that is kept as usual.
        l.request(2, y);
        let again = wait(&mut l, 1);
        assert!(again[0].sound.is_ok() && !l.flush);
        drop(again);
        l.poll();
        assert!(l.bytes() > 0, "an idle piano within the budget stays");
    }

    #[test]
    fn the_two_pianos_of_a_preset_arrive_on_their_own_lanes() {
        let dir = TempDir::new("lanes");
        let keys = vec![piano(&dir, "X"), piano(&dir, "Y")];
        let mut l = PianoLoader::default();
        l.request_all(3, keys.clone());
        assert!(l.progress(3, 2).expect("waiting") < 100);
        let mut got: Vec<_> = wait(&mut l, 2)
            .into_iter()
            .map(|d| (d.channel, d.part, d.sound.expect("sound").name.clone()))
            .collect();
        got.sort();
        assert_eq!(got, [(3, 0, "X".to_string()), (3, 1, "Y".to_string())]);
        l.request_all(3, keys);
        l.request(3, piano(&dir, "Z"));
        assert_eq!(wait(&mut l, 1)[0].part, 0);
        assert!(!l.busy(), "the second lane was given up");
    }

    #[test]
    fn short_memory_frees_the_pianos_nobody_plays_once() {
        let dir = TempDir::new("room");
        let mut l = PianoLoader::default();
        l.request(0, piano(&dir, "X"));
        let played = wait(&mut l, 1);
        assert!(!l.make_room(), "a played one stays");
        drop(played);
        assert!(l.make_room() && l.bytes() == 0);
        assert!(!l.make_room(), "so a second failure is final");
    }

    #[test]
    fn a_broken_file_reports_its_error_and_the_channel_stops_waiting() {
        let dir = TempDir::new("broken");
        let bad = NpnoLocation::whole_file(&dir.write("b.npno", b"nope")).expect("meta");
        let mut l = PianoLoader::default();
        l.request(1, bad);
        let got = wait(&mut l, 1);
        assert_eq!(got[0].channel, 1);
        assert!(got[0].sound.is_err() && !l.busy());
    }

    #[test]
    fn a_cancelled_channel_gets_nothing_and_the_queue_goes_on() {
        let dir = TempDir::new("cancel");
        let mut l = PianoLoader::default();
        for (i, name) in ["P", "Q", "R"].into_iter().enumerate() {
            l.request(i, piano(&dir, name));
        }
        assert_eq!(l.progress(1, 1), Some(0), "waits for its turn");
        l.cancel(1);
        let mut got: Vec<usize> = wait(&mut l, 2).iter().map(|d| d.channel).collect();
        got.sort_unstable();
        assert_eq!(got, [0, 2]);
        assert!(!l.busy() && l.bytes() > 0);
    }
}
