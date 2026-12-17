//! How many threads render one block.

/// Environment variable with the number of render threads, the audio thread included; `1` turns
/// the workers off.
pub const THREADS_ENV: &str = "NS4_RENDER_THREADS";

/// Most threads a pool uses: one per layer.
pub const MAX_THREADS: usize = super::LAYERS;

/// Threads used without a setting, the audio thread included.
///
/// ASSUMED: 4. The slowest of the seven layers bounds the gain, and a DAW also needs cores for its
/// other tracks. `ns4 bench --threads N` on a processor with more cores would confirm it.
const DEFAULT_MAX: usize = 4;

/// Threads for `setting` (the text of [`THREADS_ENV`]) on a machine with `cores` logical cores.
pub fn threads_from(setting: Option<&str>, cores: usize) -> usize {
    setting
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map_or(cores.min(DEFAULT_MAX), |n| n.min(MAX_THREADS))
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
        assert_eq!(threads_from(None, 32), DEFAULT_MAX);
        assert_eq!(threads_from(Some("1"), 8), 1);
        assert_eq!(threads_from(Some(" 6 "), 8), 6);
        assert_eq!(threads_from(Some("0"), 8), 1);
        assert_eq!(threads_from(Some("99"), 8), MAX_THREADS);
        assert_eq!(threads_from(Some("many"), 8), DEFAULT_MAX);
        assert!((1..=MAX_THREADS).contains(&default_threads()));
    }
}
