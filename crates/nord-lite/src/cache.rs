//! Decoded pianos kept in memory: the ones a channel plays, plus recent ones up to a budget.
//!
//! A decoded concert grand takes several hundred megabytes, so keeping every piano that was ever
//! opened (as the full application does) exhausts a small computer.

use crate::npno_file::{sound_bytes, NpnoLocation};
use nord_core::piano::NpnoSound;
use std::sync::Arc;

/// Memory recent pianos that no channel plays may keep.
///
/// ASSUMED: 384 MiB, a small share of a 6 to 8 GB computer, enough for several electric pianos or
/// one medium grand to come back at once. Confirm with user feedback on reload waits.
pub const IDLE_BUDGET: usize = 384 << 20;

struct Entry {
    key: NpnoLocation,
    sound: Arc<NpnoSound>,
    bytes: usize,
}

/// Least recently used first.
pub struct SoundCache {
    entries: Vec<Entry>,
    budget: usize,
}

impl Default for SoundCache {
    fn default() -> Self {
        Self::with_budget(IDLE_BUDGET)
    }
}

impl SoundCache {
    pub fn with_budget(budget: usize) -> Self {
        Self {
            entries: Vec::new(),
            budget,
        }
    }

    pub fn contains(&self, key: &NpnoLocation) -> bool {
        self.entries.iter().any(|e| e.key == *key)
    }

    /// Memory of every piano held, played or not.
    pub fn bytes(&self) -> usize {
        self.entries.iter().map(|e| e.bytes).sum()
    }

    /// The piano at `key`, marked as just used.
    pub fn get(&mut self, key: &NpnoLocation) -> Option<Arc<NpnoSound>> {
        let i = self.entries.iter().position(|e| e.key == *key)?;
        let e = self.entries.remove(i);
        let sound = Arc::clone(&e.sound);
        self.entries.push(e);
        Some(sound)
    }

    pub fn insert(&mut self, key: NpnoLocation, sound: Arc<NpnoSound>) {
        self.entries.retain(|e| e.key != key);
        let bytes = sound_bytes(&sound);
        self.entries.push(Entry { key, sound, bytes });
    }

    /// Takes the oldest pianos nobody else holds out of the cache until the rest fit the budget.
    /// The caller frees them (a big block: not on the UI thread).
    pub fn trim(&mut self) -> Vec<Arc<NpnoSound>> {
        self.trim_to(self.budget)
    }

    /// [`Self::trim`] with another budget for this time.
    pub fn trim_to(&mut self, budget: usize) -> Vec<Arc<NpnoSound>> {
        let idle = |e: &Entry| Arc::strong_count(&e.sound) == 1;
        let mut held: usize = self
            .entries
            .iter()
            .filter(|e| idle(e))
            .map(|e| e.bytes)
            .sum();
        let mut out = Vec::new();
        while held > budget {
            let Some(i) = self.entries.iter().position(idle) else {
                break;
            };
            let e = self.entries.remove(i);
            held -= e.bytes;
            out.push(e.sound);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{npno, StrokeSpec};

    fn key(n: u64) -> NpnoLocation {
        NpnoLocation {
            path: "x".into(),
            offset: n,
            len: 1,
        }
    }

    #[test]
    fn idle_pianos_leave_oldest_first_and_played_ones_stay() {
        let raw = npno("C", 0, 1, &[StrokeSpec::default()]);
        let sound = || Arc::new(NpnoSound::from_npno_bytes(&raw).expect("npno"));
        let one = sound_bytes(&sound());
        let mut c = SoundCache::with_budget(2 * one);
        let played = sound();
        c.insert(key(0), Arc::clone(&played));
        for n in 1..=3 {
            c.insert(key(n), sound());
        }
        assert_eq!((c.bytes(), c.contains(&key(3))), (4 * one, true));
        assert!(c.get(&key(1)).is_some(), "1 becomes the most recent");
        assert_eq!(c.trim().len(), 1);
        assert!(c.get(&key(2)).is_none(), "2 was the oldest idle one");
        assert!(c.get(&key(0)).is_some() && c.get(&key(1)).is_some());
        drop(played);
        assert_eq!(c.trim().len(), 1, "no longer played: counts again");
        c.insert(key(1), sound());
        assert!(c.trim().is_empty(), "replacing a key keeps one copy");
    }
}
