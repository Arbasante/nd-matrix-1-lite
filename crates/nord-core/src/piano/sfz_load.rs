//! Loads an SFZ instrument (moved out of `piano.rs`): regions to zones, each WAV decoded once, both
//! channels kept, `offset` regions (the recorded tail of a note) cut from the same recording, and
//! the silence after the last sound left out of memory.

use super::{sfz, wav, LoadedPianoStroke, NpnoSound, PianoSampleZone};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Level below which the end of a recording is left out. ASSUMED: -96 dBFS, under the noise of a
/// 16-bit file and far under anything heard on stage; a 24-bit render of a VST fades into it.
const SILENCE: f32 = 1.584_893e-5;
/// Frames kept after the last sound above [`SILENCE`] (10 ms at 48 kHz), so the fade to zero stays
/// whole.
const MARGIN: usize = 480;

/// Stroke cache key: sample path, root key, loop mode and points, offset.
type StrokeKey = (
    String,
    u8,
    Option<sfz::LoopMode>,
    Option<usize>,
    Option<usize>,
    usize,
);

/// A decoded file: rate, left, right.
type Decoded = (f32, Arc<[f32]>, Option<Arc<[f32]>>);

/// Frames up to the last one louder than [`SILENCE`] on either side, plus [`MARGIN`].
fn sounding_len(left: &[f32], right: Option<&[f32]>) -> usize {
    let loud = |x: &[f32]| {
        x.iter()
            .rposition(|s| s.abs() > SILENCE)
            .map_or(0, |i| i + 1)
    };
    let last = loud(left).max(right.map_or(0, loud));
    (last + MARGIN).min(left.len())
}

/// `samples[from..to]`, shared when it is the whole buffer.
fn part(samples: &Arc<[f32]>, from: usize, to: usize) -> Arc<[f32]> {
    if from == 0 && to == samples.len() {
        Arc::clone(samples)
    } else {
        samples[from.min(to)..to].into()
    }
}

impl NpnoSound {
    /// Loads an open SFZ instrument from text and a callback that resolves WAV paths into bytes.
    ///
    /// Supports multi-velocity (`lovel`/`hivel`), key ranges (`lokey`/`hikey`/`key`/
    /// `pitch_keycenter`), fine `tune`, loops (`loop_mode`, `loop_start`/`loop_end`), key-off
    /// samples (`trigger=release`) and `offset`. The sound is [`NpnoSound::recorded`]: its layers and
    /// key-up regions are played as they were recorded.
    pub fn from_sfz_str<F>(name: &str, sfz_text: &str, mut load_sample: F) -> Result<Self, String>
    where
        F: FnMut(&str) -> Result<Vec<u8>, String>,
    {
        let parsed = sfz::parse_sfz_regions(sfz_text);
        if parsed.is_empty() {
            return Err("no SFZ <region> entries found".to_string());
        }

        let mut strokes: Vec<LoadedPianoStroke> = Vec::new();
        let mut zones: Vec<PianoSampleZone> = Vec::new();
        let mut cache: HashMap<StrokeKey, usize> = HashMap::new();
        let mut files: HashMap<String, Decoded> = HashMap::new();
        let mut key_map = [60u8; 128];
        let mut tuning_cents = [0i8; 128];
        let mut stroke_by_key = [None; 128];

        for reg in parsed {
            let Some(sample_rel) = reg.sample.clone() else {
                continue;
            };
            let full_path = format!("{}{}", reg.default_path, sample_rel);
            let key: StrokeKey = (
                full_path.clone(),
                reg.root_key,
                reg.loop_mode,
                reg.loop_start,
                reg.loop_end,
                reg.offset,
            );
            let stroke_idx = match cache.get(&key) {
                Some(&idx) => idx,
                None => {
                    let (rate, left, right) = match files.get(&full_path) {
                        Some(d) => d.clone(),
                        None => {
                            // Both channels of a stereo render are kept (pan and width).
                            let bytes = load_sample(&full_path)?;
                            let (rate, l, r) = wav::decode(&bytes)?.into_stereo();
                            // Both sides the same (a mono instrument rendered in stereo): one is kept.
                            let r = r.filter(|r| *r != l);
                            let d: Decoded = (rate, l.into(), r.map(Into::into));
                            files.insert(full_path.clone(), d.clone());
                            d
                        }
                    };
                    let from = reg.offset.min(left.len());
                    let tail = (
                        &left[from..],
                        right.as_deref().map(|r| &r[from.min(r.len())..]),
                    );
                    let points = reg.loop_points(tail.0.len());
                    // A loop needs its recording up to the loop end; anything else ends in silence.
                    let to = match points {
                        Some((_, end)) => from + end,
                        None => from + sounding_len(tail.0, tail.1),
                    };
                    let idx = strokes.len();
                    strokes.push(LoadedPianoStroke {
                        root_key: reg.root_key,
                        sample_rate: rate,
                        pcm: part(&left, from, to).into(),
                        pcm_right: right
                            .as_ref()
                            .map(|r| part(r, from.min(r.len()), to.min(r.len())).into()),
                        loop_start: points.map(|p| p.0),
                        loop_end: points.map(|p| p.1),
                        loop_decay: 0,
                        integer_pcm: false,
                    });
                    cache.insert(key, idx);
                    idx
                }
            };

            zones.push(PianoSampleZone {
                key_low: reg.key_low,
                key_high: reg.key_high,
                vel_low: reg.vel_low,
                vel_high: reg.vel_high,
                root_key: reg.root_key,
                tune_cents: reg.tune_cents,
                trigger_release: reg.trigger_release,
                damper_down: false,
                stroke_idx,
            });

            if !reg.trigger_release {
                for note in reg.key_low..=reg.key_high {
                    key_map[note as usize] = reg.root_key;
                    tuning_cents[note as usize] = reg.tune_cents;
                    if stroke_by_key[note as usize].is_none() {
                        stroke_by_key[note as usize] = Some(stroke_idx);
                    }
                }
            }
        }

        if strokes.is_empty() {
            return Err("SFZ regions did not load any audio samples".to_string());
        }

        Ok(Self {
            name: name.to_string(),
            key_map,
            tuning_cents,
            stroke_by_key,
            strokes,
            zones,
            firmware_level: None,
            category: None,
            in_phase: Vec::new(),
            recorded: true,
        })
    }

    /// Loads an SFZ file and its referenced WAV multisamples from disk into RAM.
    pub fn from_sfz_path(sfz_path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(sfz_path)
            .map_err(|e| format!("failed to read SFZ {}: {e}", sfz_path.display()))?;
        let base_dir = sfz_path.parent().unwrap_or_else(|| Path::new("."));
        let name = sfz_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("SFZ Piano");
        Self::from_sfz_str(name, &text, |rel| {
            let normalized = rel.replace('\\', "/");
            let full = base_dir.join(normalized);
            std::fs::read(&full).map_err(|e| format!("failed to read WAV {}: {e}", full.display()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::wav::tests::wav;
    use super::*;

    /// One second of tone at 0.5, then one second of silence, stereo.
    fn note_then_silence() -> Vec<u8> {
        let frames: Vec<Vec<f64>> = (0..96_000)
            .map(|n| {
                let v = if n < 48_000 {
                    0.5 * (n as f64 * 0.05).sin()
                } else {
                    0.0
                };
                vec![v, -v]
            })
            .collect();
        wav(3, 32, &frames, false)
    }

    #[test]
    fn the_silence_after_the_sound_is_left_out_and_stereo_kept() {
        let file = note_then_silence();
        let sfz = "<region> sample=a.wav";
        let s = NpnoSound::from_sfz_str("T", sfz, |_| Ok(file.clone())).expect("SFZ");
        let len = s.strokes[0].pcm.len();
        assert!(
            (48_000..48_000 + 2 * MARGIN).contains(&len),
            "{len} frames kept"
        );
        assert_eq!(s.strokes[0].pcm_right.as_ref().map(|r| r.len()), Some(len));
        assert!(s.recorded);
    }

    #[test]
    fn a_mono_instrument_rendered_in_stereo_keeps_one_side() {
        let frames: Vec<Vec<f64>> = (0..4_800)
            .map(|n| vec![(n as f64 * 0.05).sin() * 0.5; 2])
            .collect();
        let file = wav(3, 32, &frames, false);
        let s = NpnoSound::from_sfz_str("T", "<region> sample=a.wav", |_| Ok(file.clone()))
            .expect("SFZ");
        assert!(s.strokes[0].pcm_right.is_none(), "half the memory");
        assert!((s.strokes[0].pcm.get(100) - (5.0f32).sin() * 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_key_up_region_with_an_offset_is_the_tail_of_the_same_file_read_once() {
        let file = note_then_silence();
        let mut reads = 0;
        let sfz = "<region> sample=a.wav\n<region> sample=a.wav trigger=release offset=24000";
        let s = NpnoSound::from_sfz_str("T", sfz, |_| {
            reads += 1;
            Ok(file.clone())
        })
        .expect("SFZ");
        assert_eq!(reads, 1, "the file is decoded once");
        assert_eq!(s.strokes.len(), 2);
        let (main, tail) = (&s.strokes[0], &s.strokes[1]);
        assert_eq!(
            tail.pcm.get(0),
            main.pcm.get(24_000),
            "starts at the offset"
        );
        assert!(tail.pcm.len() < 24_000 + 2 * MARGIN);
        assert_eq!(s.select_stroke(60, 100, true).map(|z| z.0), Some(1));
    }

    #[test]
    fn a_looped_region_keeps_its_recording_up_to_the_loop_end() {
        let file = note_then_silence();
        let sfz = "<region> sample=a.wav loop_mode=loop_continuous loop_start=100 loop_end=89999";
        let s = NpnoSound::from_sfz_str("T", sfz, |_| Ok(file.clone())).expect("SFZ");
        assert_eq!(s.strokes[0].pcm.len(), 90_000);
        assert_eq!(s.strokes[0].loop_end, Some(90_000));
    }
}
