//! Keeps the standalone program's memory in RAM (Linux), so a piano's samples or the engine are
//! never swapped out and read back from disk in the middle of an audio block (a click).
//!
//! `mlockall(MCL_CURRENT | MCL_FUTURE | MCL_ONFAULT)`: every page is locked once it is first
//! touched, from now on. `MCL_ONFAULT` (Linux 4.4) locks nothing ahead of use, so mapped but unused
//! memory (GPU driver mappings, thread stacks) costs no RAM.
//!
//! Only when the memory-lock limit is unlimited (`memlock unlimited` in
//! `/etc/security/limits.d/95-nd-matrix-1-lite.conf`, which the packages set for the group
//! `audio`): with `MCL_FUTURE` and a finite limit, allocations past the limit would fail, and
//! loading a large piano would then abort instead of play. The DAW plugin never calls it: the
//! host's memory is the host's business.

/// What [`lock_memory`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryLock {
    /// All memory stays in RAM.
    Locked,
    /// The limit is finite (or unknown): nothing was changed.
    NotAllowed,
    /// The system refused the call (its error number).
    Failed(i32),
    /// Not Linux: nothing was changed.
    Unsupported,
}

impl MemoryLock {
    /// Text for the start log.
    pub fn summary(&self) -> String {
        match self {
            Self::Locked => "memory: locked in RAM".into(),
            Self::NotAllowed => "memory: not locked (memlock limit is not unlimited)".into(),
            Self::Failed(e) => format!("memory: not locked (mlockall error {e})"),
            Self::Unsupported => "memory: n/a".into(),
        }
    }
}

/// `true` when the soft memory-lock limit `current` lets `MCL_FUTURE` lock everything safely.
#[cfg(target_os = "linux")]
fn allowed(current: libc::rlim_t) -> bool {
    current == libc::RLIM_INFINITY
}

/// Locks the program's memory in RAM (see the module docs). Call once at start, before the audio
/// starts; never from the audio thread.
#[cfg(target_os = "linux")]
pub fn lock_memory() -> MemoryLock {
    // SAFETY: `limit` is a live, writable `rlimit` that `getrlimit` fills; `mlockall` takes plain
    // flags and keeps no pointer.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut limit) != 0 || !allowed(limit.rlim_cur) {
            return MemoryLock::NotAllowed;
        }
        if libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT) == 0 {
            MemoryLock::Locked
        } else {
            MemoryLock::Failed(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
        }
    }
}

/// Elsewhere nothing is changed.
#[cfg(not(target_os = "linux"))]
pub fn lock_memory() -> MemoryLock {
    MemoryLock::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outcome_has_a_log_line() {
        for (m, word) in [
            (MemoryLock::Locked, "locked in RAM"),
            (MemoryLock::NotAllowed, "unlimited"),
            (MemoryLock::Failed(12), "error 12"),
            (MemoryLock::Unsupported, "n/a"),
        ] {
            assert!(m.summary().contains(word), "{}", m.summary());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_an_unlimited_limit_allows_locking() {
        assert!(allowed(libc::RLIM_INFINITY));
        assert!(!allowed(0));
        assert!(!allowed(8 << 20));
    }

    /// The result follows the limit the test process has; the lock is undone afterwards.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_locks_exactly_when_the_limit_is_unlimited() {
        // SAFETY: as in `lock_memory`; `munlockall` takes no arguments.
        let unlimited = unsafe {
            let mut limit: libc::rlimit = std::mem::zeroed();
            libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut limit) == 0 && allowed(limit.rlim_cur)
        };
        let got = lock_memory();
        unsafe { libc::munlockall() };
        if unlimited {
            assert!(
                matches!(got, MemoryLock::Locked | MemoryLock::Failed(_)),
                "{got:?}"
            );
        } else {
            assert_eq!(got, MemoryLock::NotAllowed);
        }
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn elsewhere_nothing_changes() {
        assert_eq!(lock_memory(), MemoryLock::Unsupported);
    }
}
