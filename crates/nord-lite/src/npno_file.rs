//! Loads one piano from disk with every free core: each worker reads the pages of a stroke and
//! decodes them, so reading and decoding overlap and the whole file is never held in memory.

use crate::decode::{decode_stroke, stroke_bytes, Scratch};
use crate::memory;
use nord_core::cbin::{
    NpnoInstrument, NpnoStroke, NPNO_STROKE_RECORD_SIZE, NPNO_STROKE_TABLE_OFFSET,
};
use nord_core::piano::{LoadedPianoStroke, NpnoSound};
use nord_core::synth::SynthSampleSound;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// Length of the header of a `CBIN` container of version 0, and where the payload of version 1
/// starts: the 20 bytes between are a checksum and zeros, and version 0 has 2 bytes of checksum at
/// its end instead. VERIFIED: `Clavinet D6  5.0.npno` is in a `.ns3fb` (version 0) and in a
/// `.ne6pbundle` (version 1) with the same payload byte for byte (`docs/specs/cbin-and-presets.md`
/// §5.9).
const OLD_HEADER: usize = 0x18;
const NEW_HEADER: usize = 0x2C;
const OLD_TAIL: u64 = 2;

/// Where the bytes of a `.npno` are: a file of its own or a stored entry of a bank. A file in a
/// container of version 0 reads as if it were in one of version 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NpnoLocation {
    pub path: PathBuf,
    pub offset: u64,
    pub len: u64,
}

impl NpnoLocation {
    /// The whole file at `path`.
    pub fn whole_file(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            offset: 0,
            len: meta.len(),
        })
    }

    fn open(&self) -> Result<File, String> {
        File::open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    fn raw(&self, f: &mut File, at: usize, buf: &mut [u8]) -> Result<(), String> {
        f.seek(SeekFrom::Start(self.offset + at as u64))
            .and_then(|_| f.read_exact(buf))
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// `true` for a container of version 0.
    fn is_old(&self, f: &mut File) -> Result<bool, String> {
        let mut head = [0u8; 8];
        if self.len < NEW_HEADER as u64 {
            return Ok(false);
        }
        self.raw(f, 0, &mut head)?;
        Ok(head == *b"CBIN\0\0\0\0")
    }

    /// Number of bytes that can be read.
    fn size(&self, old: bool) -> u64 {
        let more = (NEW_HEADER - OLD_HEADER) as u64 - OLD_TAIL;
        self.len + if old { more } else { 0 }
    }

    /// Bytes `at..at + len` of the piano, read into `buf`.
    fn read(&self, f: &mut File, at: usize, len: usize, buf: &mut Vec<u8>) -> Result<(), String> {
        let old = self.is_old(f)?;
        if at as u64 + len as u64 > self.size(old) {
            return Err("the piano file is truncated".to_string());
        }
        buf.resize(len, 0);
        if !old {
            return self.raw(f, at, buf);
        }
        let mut head = [0u8; NEW_HEADER];
        self.raw(f, 0, &mut head[..OLD_HEADER])?;
        head[4] = 1;
        let in_head = NEW_HEADER.saturating_sub(at).min(len);
        if in_head > 0 {
            buf[..in_head].copy_from_slice(&head[at..at + in_head]);
        }
        let from = (at + in_head).max(NEW_HEADER) - (NEW_HEADER - OLD_HEADER);
        self.raw(f, from, &mut buf[in_head..])
    }

    /// The first `max` bytes (fewer when the piano is shorter).
    pub fn head(&self, max: usize) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        let mut file = self.open()?;
        let size = self.size(self.is_old(&mut file)?);
        self.read(&mut file, 0, (max as u64).min(size) as usize, &mut buf)?;
        Ok(buf)
    }
}

/// Shared with the thread that asked for the load.
#[derive(Default)]
pub struct LoadControl {
    /// Set to abandon the load; workers stop at the next stroke.
    pub cancel: AtomicBool,
    /// Percent decoded.
    pub percent: AtomicU32,
}

/// Worker threads for a load: every core but one, so the audio keeps a core while a piano loads.
pub fn load_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .saturating_sub(1)
        .max(1)
}

pub fn header(loc: &NpnoLocation) -> Result<(Vec<u8>, NpnoInstrument), String> {
    let fixed = loc.head(NPNO_STROKE_TABLE_OFFSET)?;
    let strokes = match fixed.get(0x64C..0x64E) {
        Some(n) => usize::from(u16::from_be_bytes([n[0], n[1]])),
        None => return Err("not a piano file (too short)".to_string()),
    };
    // One record more than the table: the level model (`piano::npno_level`) reads its records
    // 8 bytes later than the stroke parser, and a head that ends with the table loses the model.
    let head = loc.head(NPNO_STROKE_TABLE_OFFSET + (strokes + 1) * NPNO_STROKE_RECORD_SIZE)?;
    let size = loc.size(loc.is_old(&mut loc.open()?)?);
    let inst = NpnoInstrument::parse_prefix(&head, size as usize)?;
    Ok((head, inst))
}

/// Memory the decoded samples will take. A stroke that does not tell its length counts as 4 bits per
/// packed sample. EMPIRICAL: `--bench-load` on vendor pianos shows about 3.6 times the file size.
pub fn needed(inst: &NpnoInstrument) -> u64 {
    let stroke = |s: &NpnoStroke| match s.total_frames {
        0 => 4 * stroke_bytes(s) as u64,
        frames => 2 * frames as u64 * u64::from(s.channels),
    };
    inst.strokes.iter().map(stroke).sum()
}

/// Reads and decodes the piano at `loc` on `threads` threads. The result equals
/// `NpnoSound::from_npno_bytes` on the same bytes.
pub fn load(loc: &NpnoLocation, threads: usize, ctl: &LoadControl) -> Result<NpnoSound, String> {
    if crate::catalog::is_sfz(&loc.path) {
        return load_sfz(loc);
    }
    if crate::sample_piano::is_sample(&loc.head(12)?) {
        return load_sample(loc);
    }
    let (head, inst) = header(loc)?;
    memory::check(needed(&inst), memory::available())?;
    let total = inst.strokes.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, LoadedPianoStroke)>, String> {
        let (mut file, mut data) = (loc.open()?, Vec::new());
        let mut scratch = Scratch::default();
        let mut out = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(s) = inst.strokes.get(i) else {
                return Ok(out);
            };
            if ctl.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            loc.read(&mut file, s.data_offset, stroke_bytes(s), &mut data)?;
            let (left, right) = decode_stroke(s, &data, &mut scratch)?;
            out.push((i, LoadedPianoStroke::from_npno(s, left, right)));
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            ctl.percent
                .store((n * 100 / total.max(1)) as u32, Ordering::Relaxed);
        }
    };
    let parts: Vec<Result<Vec<_>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads.clamp(1, total.max(1)))
            .map(|_| scope.spawn(work))
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("a piano decoding thread failed".to_string()))
            })
            .collect()
    });
    let mut strokes = Vec::with_capacity(total);
    for part in parts {
        strokes.extend(part?);
    }
    strokes.sort_unstable_by_key(|(i, _)| *i);
    let strokes = strokes.into_iter().map(|(_, s)| s).collect();
    NpnoSound::from_npno_parts(&head, inst, strokes)
}

/// A sample of the library as a piano sound for a LIVE channel (D322).
fn load_sample(loc: &NpnoLocation) -> Result<NpnoSound, String> {
    let bytes = loc.head(usize::MAX)?;
    // EMPIRICAL: a decoded sample takes about 4 times its file in f32 samples.
    memory::check(4 * bytes.len() as u64, memory::available())?;
    let sound = SynthSampleSound::from_nsmp4_bytes(&bytes).map_err(|e| e.to_string())?;
    crate::sample_piano::piano_of(&sound).ok_or_else(|| "the sample has nothing to play".into())
}

/// An SFZ instrument and its WAV recordings (for example a VST sampled in a DAW), both channels kept.
fn load_sfz(loc: &NpnoLocation) -> Result<NpnoSound, String> {
    let wavs = crate::sfz_size::wav_bytes(&loc.path);
    // EMPIRICAL: 24-bit WAV decodes to f32, 4/3 of the file; 16-bit to twice.
    memory::check(2 * wavs, memory::available())?;
    NpnoSound::from_sfz_path(&loc.path)
}

/// Memory the samples of `sound` take.
pub fn sound_bytes(sound: &NpnoSound) -> usize {
    let bytes =
        |s: &LoadedPianoStroke| s.pcm.bytes() + s.pcm_right.as_ref().map_or(0, |r| r.bytes());
    sound.strokes.iter().map(bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{npno, StrokeSpec, TempDir};

    fn strokes() -> Vec<StrokeSpec> {
        (0..24)
            .map(|i| StrokeSpec {
                root: 40 + i / 2 * 3,
                velocity: (i % 2) * 64,
                order: i % 5,
                pages: 1 + usize::from(i) % 3,
                ..StrokeSpec::default()
            })
            .collect()
    }

    #[test]
    fn parallel_load_equals_the_serial_reference() {
        let dir = TempDir::new("load");
        let raw = npno("Parallel", 1, 2, &strokes());
        let reference = NpnoSound::from_npno_bytes(&raw).expect("reference");
        assert!(
            reference.firmware_level.is_some(),
            "the level model is compared too"
        );
        let path = dir.write("p.npno", &raw);
        // The same bytes inside a bigger file, as a stored archive entry.
        let inside = dir.write("a.bin", &[&[9u8; 777][..], &raw, &[7; 99]].concat());
        let entry = NpnoLocation {
            path: inside,
            offset: 777,
            len: raw.len() as u64,
        };
        for loc in [NpnoLocation::whole_file(&path).expect("meta"), entry] {
            for threads in [1, 3, 64] {
                let ctl = LoadControl::default();
                assert_eq!(load(&loc, threads, &ctl).as_ref(), Ok(&reference));
                assert_eq!(ctl.percent.load(Ordering::Relaxed), 100);
            }
        }
        let ctl = LoadControl::default();
        let loc = NpnoLocation::whole_file(&path).expect("meta");
        let sound = load(&loc, 2, &ctl).expect("sound");
        assert_eq!(2 * sound_bytes(&sound), sound_bytes(&reference));
        let (_, inst) = header(&loc).expect("header");
        assert!(needed(&inst) as usize >= sound_bytes(&sound));
    }

    #[test]
    fn a_container_of_version_0_is_the_same_piano() {
        let dir = TempDir::new("old");
        let raw = npno("Old", 1, 2, &strokes());
        let reference = NpnoSound::from_npno_bytes(&raw).expect("reference");
        let mut old = [&raw[..OLD_HEADER], &raw[NEW_HEADER..], &[0xA7, 0x8E]].concat();
        old[4] = 0;
        let loc = NpnoLocation::whole_file(&dir.write("old.npno", &old)).expect("meta");
        assert_eq!(loc.head(usize::MAX), Ok(raw.clone()));
        assert_eq!(loc.head(30).as_deref(), Ok(&raw[..30]));
        assert_eq!(load(&loc, 2, &LoadControl::default()), Ok(reference));
    }

    #[test]
    fn a_cancelled_a_truncated_and_a_foreign_file_are_errors() {
        let dir = TempDir::new("bad");
        let raw = npno("Bad", 1, 1, &strokes());
        let path = dir.write("p.npno", &raw);
        let loc = NpnoLocation::whole_file(&path).expect("meta");
        let ctl = LoadControl::default();
        ctl.cancel.store(true, Ordering::Relaxed);
        assert_eq!(load(&loc, 2, &ctl), Err("cancelled".to_string()));
        for bytes in [&raw[..raw.len() - 10], &raw[..100], b"hello", b""] {
            let loc = NpnoLocation::whole_file(&dir.write("x.npno", bytes)).expect("meta");
            assert!(load(&loc, 2, &LoadControl::default()).is_err());
        }
        assert!(NpnoLocation::whole_file(&dir.path().join("none.npno")).is_err());
        assert!(load_threads() >= 1);
    }

    #[test]
    fn a_sample_file_goes_to_the_sample_reader_not_the_piano_one() {
        let dir = crate::fixture::TempDir::new("npno-sample");
        let path = dir.write("Flute.nsmp4", b"CBIN\x01\0\0\0nsmp\0\0\0\0broken");
        let loc = NpnoLocation::whole_file(&path).expect("file");
        let e = load(&loc, 1, &LoadControl::default()).expect_err("a broken sample");
        assert!(!e.contains("not a piano file"), "{e}");
    }

    #[test]
    fn an_sfz_loads_its_stereo_recordings_by_velocity() {
        use crate::fixture::wav_stereo;
        let dir = TempDir::new("npno-sfz");
        let tone =
            |a: f32| -> Vec<f32> { (0..4_800).map(|n| a * (n as f32 * 0.05).sin()).collect() };
        dir.write("Pad/samples/soft.wav", &wav_stereo(&tone(0.2), &tone(-0.1)));
        dir.write("Pad/samples/loud.wav", &wav_stereo(&tone(0.8), &tone(0.4)));
        let sfz = dir.write(
            "Pad/My Pad.sfz",
            b"<region> sample=samples/soft.wav lokey=0 hikey=127 pitch_keycenter=60 lovel=1 hivel=64\n\
              <region> sample=samples/loud.wav lokey=0 hikey=127 pitch_keycenter=60 lovel=65 hivel=127\n",
        );
        let loc = NpnoLocation::whole_file(&sfz).expect("file");
        let sound = load(&loc, 1, &LoadControl::default()).expect("an SFZ");
        assert_eq!(sound.name, "My Pad");
        assert_eq!(sound.strokes.len(), 2);
        assert!(
            sound.strokes.iter().all(|s| s.pcm_right.is_some()),
            "stereo kept"
        );
        assert_eq!(sound.select_stroke(60, 30, false), Some((0, 0)));
        assert_eq!(sound.select_stroke(60, 120, false), Some((1, 0)));
        // A recording that is missing is an error, not a silent channel.
        std::fs::remove_file(dir.path().join("Pad/samples/loud.wav")).expect("remove");
        assert!(load(&loc, 1, &LoadControl::default()).is_err());
    }

    /// The file `herramientas/ND Lite - Samplear VST.lua` writes: names with spaces, comments,
    /// each root up to halfway to the next, each velocity from the one below + 1.
    #[test]
    fn the_layout_of_the_reaper_script_loads() {
        use crate::fixture::wav_stereo;
        let dir = TempDir::new("npno-reaper");
        let mut sfz = String::from("// Mi Sonido - grabado en REAPER\n// 2 alturas\n");
        let tone: Vec<f32> = (0..2_400).map(|n| 0.3 * (n as f32 * 0.03).sin()).collect();
        for (root, keys) in [(36, (0, 37)), (39, (38, 127))] {
            for (vel, vels) in [(40, (1, 40)), (127, (41, 127))] {
                let file = format!("Mi Sonido {root:03} v{vel:03}.wav");
                dir.write(&format!("Mi Sonido/{file}"), &wav_stereo(&tone, &tone));
                sfz += &format!(
                    "<region> sample={file} lokey={} hikey={} pitch_keycenter={root} lovel={} hivel={}\n",
                    keys.0, keys.1, vels.0, vels.1
                );
                // The tail of the same take, from where the key went up (hold 0.03 s at 48 kHz).
                sfz += &format!(
                    "<region> sample={file} lokey={} hikey={} pitch_keycenter={root} lovel={} hivel={} trigger=release offset=1440\n",
                    keys.0, keys.1, vels.0, vels.1
                );
            }
        }
        let path = dir.write("Mi Sonido/Mi Sonido.sfz", sfz.as_bytes());
        let loc = NpnoLocation::whole_file(&path).expect("file");
        let sound = load(&loc, 1, &LoadControl::default()).expect("the script's SFZ");
        assert!(sound.recorded);
        assert_eq!(sound.strokes.len(), 8, "each take: the note and its tail");
        assert_eq!(sound.key_map[37], 36);
        assert_eq!(sound.key_map[38], 39);
        assert_eq!(sound.select_stroke(38, 127, false), Some((6, 0)));
        assert_eq!(sound.select_stroke(38, 127, true), Some((7, 0)));
        assert_eq!(sound.strokes[7].pcm.len(), 2_400 - 1_440);
        assert_eq!(sound.select_stroke(20, 10, false), Some((0, 0)));
    }
}
