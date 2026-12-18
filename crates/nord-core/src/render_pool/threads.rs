//! How many threads render one block.

/// Environment variable with the number of render threads, the audio thread included; `1` turns
/// the workers off.
pub const THREADS_ENV: &str = "NS4_RENDER_THREADS";

/// Most threads a pool uses: one per layer.
pub const MAX_THREADS: usize = super::LAYERS;

/// Threads used without a setting on any machine with at least this many logical cores.
/// ASSUMED: 4, as before the voices of one piano were split (a DAW needs cores for its other
/// tracks too).
const DEFAULT_MIN: usize = 4;

/// Most threads used without a setting.
/// EMPIRICAL: since the voices of a high-fidelity piano spread over the pool, one physical core
/// per thread pays: two layered pianos with the pedal (192 voices, 128 frames, i5-10500T with
/// 6 cores and 12 threads) load a block 100 % with 4 threads and 84 % with 6, same output bits
/// (`docs/research/linux-release-profile.md`). Two threads of one core share its arithmetic, so
/// the default stays at half the logical cores.
const DEFAULT_MAX: usize = 6;

/// Threads for `setting` (the text of [`THREADS_ENV`]) on a machine with `cores` logical cores.
/// Without a setting: half the logical cores (one per physical core where each has two), at
/// least `min(cores, 4)`, at most [`DEFAULT_MAX`].
pub fn threads_from(setting: Option<&str>, cores: usize) -> usize {
    let default = (cores / 2).max(cores.min(DEFAULT_MIN)).min(DEFAULT_MAX);
    setting
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(default, |n| n.min(MAX_THREADS))
        .max(1)
}

/// [`threads_from`] for this machine and environment.
pub fn default_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    threads_from(std::env::var(THREADS_ENV).ok().as_deref(), cores)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_wins_and_the_default_follows_the_cores() {
        assert_eq!(threads_from(None, 1), 1);
        assert_eq!(threads_from(None, 2), 2);
        assert_eq!(threads_from(None, 4), 4);
        assert_eq!(threads_from(None, 8), 4, "four cores with two threads each");
        assert_eq!(threads_from(None, 12), 6, "six cores with two threads each");
        assert_eq!(threads_from(None, 32), DEFAULT_MAX);
        assert_eq!(threads_from(Some("1"), 8), 1);
        assert_eq!(threads_from(Some(" 6 "), 8), 6);
        assert_eq!(threads_from(Some("0"), 8), 1);
        assert_eq!(threads_from(Some("99"), 8), MAX_THREADS);
        assert_eq!(threads_from(Some("many"), 8), 4);
        assert_eq!(threads_from(Some("many"), 12), 6);
        assert!((1..=MAX_THREADS).contains(&default_threads()));
    }
}
