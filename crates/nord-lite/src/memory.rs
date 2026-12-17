//! Free memory of the computer, so a piano that does not fit is refused instead of making Windows
//! swap (which stops the sound of every piano already loaded).

/// Memory that stays free for Windows and the other programs after a load.
/// ASSUMED: 400 MB, the margin a 6 GB computer needs to stay responsive; confirm with user reports.
const RESERVE: u64 = 400_000_000;

/// Physical memory that can be used without swapping; `None` where it cannot be read.
#[cfg(windows)]
pub fn available() -> Option<u64> {
    /// `MEMORYSTATUSEX` of the Windows API (`sysinfoapi.h`).
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        rest: [u64; 5],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut s = Status {
        length: std::mem::size_of::<Status>() as u32,
        ..Status::default()
    };
    // SAFETY: `s` is a live, writable `MEMORYSTATUSEX` whose `length` field holds its size, the
    // only conditions the call has.
    let ok = unsafe { GlobalMemoryStatusEx(&mut s) } != 0;
    ok.then_some(s.avail_phys)
}

/// On Linux `MemAvailable`: free memory and the file cache the system gives back.
#[cfg(target_os = "linux")]
pub fn available() -> Option<u64> {
    from_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

/// The line `MemAvailable:  12345 kB` of `/proc/meminfo`, in bytes.
#[cfg(any(target_os = "linux", test))]
fn from_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    let kb: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kb * 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn available() -> Option<u64> {
    None
}

/// A piano below this size is always loaded: the estimate of the free memory is coarser than that.
/// ASSUMED: 32 MB.
const SMALL: u64 = 32_000_000;

/// Start of the error text of [`check`].
pub const NO_ROOM: &str = "not enough memory";

/// An error text when `needed` bytes do not fit into `available`.
pub fn check(needed: u64, available: Option<u64>) -> Result<(), String> {
    match available {
        Some(free) if needed > SMALL && needed + RESERVE > free => Err(format!(
            "{NO_ROOM}: needs {} MB, {} MB free",
            needed / 1_000_000,
            free.saturating_sub(RESERVE) / 1_000_000
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piano_that_leaves_no_reserve_is_refused() {
        assert!(check(100_000_000, Some(600_000_000)).is_ok());
        let e = check(300_000_000, Some(600_000_000)).expect_err("too big");
        assert_eq!(e, "not enough memory: needs 300 MB, 200 MB free");
        assert!(check(1, Some(0)).is_ok(), "small ones always load");
        assert!(check(u64::MAX / 2, None).is_ok(), "unknown: try it");
    }

    #[test]
    fn the_free_memory_of_linux_is_read_in_bytes() {
        let text = "MemTotal:  16000000 kB\nMemFree:  100 kB\nMemAvailable:    2048 kB\n";
        assert_eq!(from_meminfo(text), Some(2 << 20));
        assert_eq!(from_meminfo("MemTotal: 1 kB\n"), None);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn the_system_reports_a_plausible_amount() {
        let free = available().expect("status");
        assert!((1 << 20..1 << 46).contains(&free), "{free}");
    }
}
