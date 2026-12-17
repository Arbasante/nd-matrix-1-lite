//! `--bench-load`: the load path of the full application against this one, on a real file.

use crate::npno_file::{
    header, load, load_threads, needed, sound_bytes, LoadControl, NpnoLocation,
};
use nord_core::piano::NpnoSound;
use std::path::Path;
use std::time::Instant;

/// Loads `path` both ways and reports times, memory and whether the sounds are identical.
pub fn run(path: &Path) -> Result<String, String> {
    let loc = NpnoLocation::whole_file(path)?;
    // Warm the file cache so both ways measure the same disk.
    let mut warm = std::fs::File::open(path).map_err(|e| e.to_string())?;
    std::io::copy(&mut warm, &mut std::io::sink()).map_err(|e| e.to_string())?;

    let t = Instant::now();
    let new = load(&loc, load_threads(), &LoadControl::default())?;
    let lite = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let old = NpnoSound::from_npno_bytes(&bytes)?;
    let full = t.elapsed().as_secs_f64();
    let same = old == new;
    let line = format!(
        "{}: {:.0} MB file, {} strokes, {:.0} MB decoded ({:.0} estimated) | full app {full:.2} s | lite {lite:.2} s \
         ({:.1}x, {} threads) | identical: {same}",
        new.name,
        loc.len as f64 / 1e6,
        new.strokes.len(),
        sound_bytes(&new) as f64 / 1e6,
        needed(&header(&loc)?.1) as f64 / 1e6,
        full / lite.max(1e-9),
        load_threads(),
    );
    if same {
        Ok(line)
    } else {
        Err(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{npno, StrokeSpec, TempDir};

    #[test]
    fn the_report_names_the_piano_and_confirms_identity() {
        let dir = TempDir::new("bench");
        let raw = npno("Bench Me", 0, 2, &[StrokeSpec::default()]);
        let line = run(&dir.write("b.npno", &raw)).expect("bench");
        assert!(line.contains("Bench Me") && line.ends_with("identical: true"));
        assert!(run(&dir.path().join("none.npno")).is_err());
    }
}
