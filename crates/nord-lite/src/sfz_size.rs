//! How many bytes of WAV an SFZ instrument names, to check the memory before it loads.

use std::collections::HashSet;
use std::path::Path;

/// The `sample=` values of `text`, each once. A value runs to the next opcode or the line's end,
/// so names with spaces are read whole.
fn samples(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or_default();
        let mut rest = line;
        while let Some(at) = rest.find("sample=") {
            let value = &rest[at + "sample=".len()..];
            // The next ` name=` or `<header>` ends the value.
            let end = value
                .char_indices()
                .find(|&(i, c)| {
                    c == '<'
                        || c == ' ' && {
                            let word = value[i + 1..].split(' ').next().unwrap_or_default();
                            word.contains('=')
                        }
                })
                .map_or(value.len(), |(i, _)| i);
            out.insert(value[..end].trim().replace('\\', "/"));
            rest = &value[end..];
        }
    }
    out
}

/// Bytes of the WAV files the SFZ at `path` names; files that are missing count nothing.
pub fn wav_bytes(path: &Path) -> u64 {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let text = std::fs::read_to_string(path).unwrap_or_default();
    samples(&text)
        .iter()
        .filter_map(|s| std::fs::metadata(dir.join(s)).ok())
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::TempDir;

    #[test]
    fn names_with_spaces_and_shared_files_are_counted_once() {
        let text = "<region> sample=samples/My Pad 060 v3.wav lokey=58 hikey=62\n\
                    <region> sample=samples\\My Pad 060 v3.wav\n\
                    <region>sample=b.wav<region>sample=c.wav // comment sample=x.wav";
        let got = samples(text);
        let want: HashSet<String> = ["samples/My Pad 060 v3.wav", "b.wav", "c.wav"]
            .map(String::from)
            .into();
        assert_eq!(got, want);
    }

    #[test]
    fn the_bytes_are_those_of_the_files_that_exist() {
        let dir = TempDir::new("sfz-size");
        dir.write("s/a.wav", &[0; 100]);
        dir.write("b.wav", &[0; 20]);
        let sfz = dir.write(
            "Pad.sfz",
            b"<region> sample=s/a.wav\n<region> sample=b.wav\n<region> sample=gone.wav\n",
        );
        assert_eq!(wav_bytes(&sfz), 120);
        assert_eq!(wav_bytes(&dir.path().join("none.sfz")), 0);
    }
}
