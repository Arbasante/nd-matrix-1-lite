//! Synthetic `.npno` files and `.ns4b` archives for the tests (no vendor data, D20).

use std::io::Write;
use std::path::{Path, PathBuf};

/// One stroke to encode.
#[derive(Clone)]
pub struct StrokeSpec {
    pub root: u8,
    pub velocity: u8,
    pub order: u8,
    pub bits: u32,
    pub pages: usize,
    pub total_frames: u32,
}

impl Default for StrokeSpec {
    fn default() -> Self {
        Self {
            root: 60,
            velocity: 0,
            order: 2,
            bits: 13,
            pages: 2,
            total_frames: 0,
        }
    }
}

/// Test tone of channel `c` at frame `i` (may be negative: the predictor start values).
fn tone(c: usize, i: i64) -> i32 {
    ((i as f64 * (0.031 + c as f64 * 0.02)).sin() * 1800.0) as i32
}

fn residual(c: usize, i: i64, order: u8) -> i32 {
    let s = |k: i64| tone(c, i - k);
    s(0) - match order {
        0 => 0,
        1 => s(1),
        2 => 2 * s(1) - s(2),
        3 => 3 * s(1) - 3 * s(2) + s(3),
        _ => 4 * s(1) - 6 * s(2) + 4 * s(3) - s(4),
    }
}

fn pages(spec: &StrokeSpec, ch: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut start = 0i64;
    for _ in 0..spec.pages {
        let frames = ((1022 * ch - 2) * 8 / ch / spec.bits as usize) as i64;
        let mut words = vec![0u16; (1022 * ch - 2) / 2];
        let mut bit = 0usize;
        for i in start..start + frames {
            for c in 0..ch {
                let v = residual(c, i, spec.order) as u32 & ((1 << spec.bits) - 1);
                let wide = u64::from(v) << (bit % 16);
                for (k, part) in [wide as u16, (wide >> 16) as u16].into_iter().enumerate() {
                    if part != 0 {
                        words[bit / 16 + k] |= part;
                    }
                }
                bit += spec.bits as usize;
            }
        }
        out.extend([0, spec.order << 5 | spec.bits as u8]);
        out.extend(words.iter().flat_map(|w| w.to_be_bytes()));
        start += frames - 64;
    }
    out
}

/// A complete `.npno` file named `name` of the piano type `category`.
pub fn npno(name: &str, category: u16, channels: u16, strokes: &[StrokeSpec]) -> Vec<u8> {
    let mut sorted = strokes.to_vec();
    sorted.sort_by_key(|s| s.root);
    let mut b = vec![0u8; 0x756 + 0x76 * sorted.len()];
    b[..4].copy_from_slice(b"CBIN");
    b[4] = 1;
    b[8..12].copy_from_slice(b"npno");
    b[12..14].copy_from_slice(&category.to_le_bytes());
    b[0x2C..0x30].copy_from_slice(b"CNSP");
    b[0x48..0x48 + name.len()].copy_from_slice(name.as_bytes());
    b[0x64A..0x64C].copy_from_slice(&channels.to_be_bytes());
    b[0x64C..0x64E].copy_from_slice(&(sorted.len() as u16).to_be_bytes());
    for (key, slot) in b[0xB8..0x138].iter_mut().enumerate() {
        let near = sorted.iter().min_by_key(|s| s.root.abs_diff(key as u8));
        *slot = near.map_or(0xFF, |s| s.root);
    }
    for s in &sorted {
        b[0x64E + 2 * usize::from(s.root) + 1] += 1;
    }
    for (k, s) in sorted.iter().enumerate() {
        let data = pages(s, usize::from(channels));
        let rel = (b.len() - 0x2C) as u32;
        let rec = &mut b[0x756 + 0x76 * k..0x756 + 0x76 * (k + 1)];
        rec[8..12].copy_from_slice(&rel.to_be_bytes());
        rec[13] = s.velocity;
        rec[14..18].copy_from_slice(&s.total_frames.to_be_bytes());
        rec[18..20].copy_from_slice(&(s.pages as u16).to_be_bytes());
        for i in 0..4 {
            for c in 0..2 {
                let v = (tone(c, i as i64 - 4) as i16).to_be_bytes();
                rec[0x14 + 8 * c + 2 * i..][..2].copy_from_slice(&v);
            }
        }
        b.extend(data);
    }
    b
}

/// A `.ns4n` file with the pianos `(file stem, level, octave)`, at most two.
pub fn preset(pianos: &[(&str, f32, i8)]) -> Vec<u8> {
    use nord_core::cbin::{nord_name_hash, PianoLayerDecoded, PianoPresetDecoded, SectionPreset};
    let layer = |i: usize| match pianos.get(i) {
        Some(&(stem, level, octave)) => PianoLayerDecoded {
            level,
            octave,
            name_hash: nord_name_hash(stem),
            ..PianoLayerDecoded::default()
        },
        None => PianoLayerDecoded {
            enabled: false,
            ..PianoLayerDecoded::default()
        },
    };
    let mut p = PianoPresetDecoded::default();
    (p.layer_a, p.layer_b) = (layer(0), layer(1));
    p.fx_a.delay_enabled = true;
    let file = SectionPreset::Piano(Box::new(p)).to_file(0, 0, 21);
    file.expect("a preset file").to_bytes()
}

/// A stored (uncompressed) zip with `files`, the container of a `.ns4b` backup.
pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let at = out.len() as u32;
        let mut common = Vec::new();
        common.extend([20u8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        common.extend(0u32.to_le_bytes());
        common.extend((data.len() as u32).to_le_bytes());
        common.extend((data.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(*data);
        dir.extend(b"PK\x01\x02\x14\x00");
        dir.extend(&common);
        dir.extend([0u8; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let (n, at) = (files.len() as u16, out.len() as u32);
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// A 16-bit stereo WAV at 48 kHz: `left` and `right` as frames.
pub fn wav_stereo(left: &[f32], right: &[f32]) -> Vec<u8> {
    let mut data = Vec::new();
    for (l, r) in left.iter().zip(right) {
        data.extend(((l * 32_767.0) as i16).to_le_bytes());
        data.extend(((r * 32_767.0) as i16).to_le_bytes());
    }
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u8, 0, 2, 0]);
    out.extend(48_000u32.to_le_bytes());
    out.extend((48_000u32 * 4).to_le_bytes());
    out.extend([4u8, 0, 16, 0]);
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// A directory under the system temp folder, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nd-lite-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `bytes` to `name` (may contain folders) and returns the full path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        let mut f = std::fs::File::create(&path).expect("create");
        f.write_all(bytes).expect("write");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fixtures_are_accepted_by_the_core_parsers() {
    let raw = npno("Lite Test", 2, 2, &[StrokeSpec::default()]);
    let sound = nord_core::piano::NpnoSound::from_npno_bytes(&raw).expect("npno");
    assert_eq!(sound.name, "Lite Test");
    let zip = archive(&[("Piano/Electric/Lite Test.npno", &raw)]);
    let dir = nord_core::cbin::Ns4BackupArchive::from_bytes(&zip).expect("archive");
    let mut reader = std::io::Cursor::new(&zip);
    assert_eq!(dir.read_entry(&mut reader, "Lite Test.npno"), Ok(raw));
    let wav = wav_stereo(&[0.5], &[-0.5]);
    let (_, l, r) = nord_core::piano::wav::decode(&wav)
        .expect("wav")
        .into_stereo();
    assert!((l[0] - 0.5).abs() < 1e-3 && (r.expect("right")[0] + 0.5).abs() < 1e-3);
}
