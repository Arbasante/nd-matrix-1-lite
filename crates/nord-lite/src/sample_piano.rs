//! A sample of the library played on a LIVE channel: its key and velocity zones become those of a
//! piano sound, so the channel plays it with its fader, pan, effects and pedals (D322).

use nord_core::piano::{LoadedPianoStroke, NpnoSound, PianoSampleZone};
use nord_core::synth::{LoadedSynthSample, SynthSampleSound};
use std::sync::Arc;

/// CBIN kind of a sample file (`.nsmp4`, `.nsmp3`): bytes 8..12 of the header.
pub const SAMPLE_KIND: &[u8; 4] = b"nsmp";

/// `true` when `head` starts a sample file rather than a piano.
pub fn is_sample(head: &[u8]) -> bool {
    head.get(8..12) == Some(&SAMPLE_KIND[..])
}

fn stroke(z: &LoadedSynthSample) -> LoadedPianoStroke {
    LoadedPianoStroke {
        root_key: z.root_key,
        sample_rate: z.sample_rate,
        pcm: Arc::clone(&z.pcm).into(),
        pcm_right: z.pcm_right.clone().map(Into::into),
        loop_start: z.loop_start,
        loop_end: z.loop_end,
        // The loop holds the note at its level, as in the synth (`synth_sample.rs`).
        loop_decay: 0,
        integer_pcm: false,
    }
}

/// The zones whose key range holds `note`, or the zones of the root nearest to it, as the synth
/// picks them for a key no zone covers (`SynthSampleSound::zone_for`).
fn zones_for(sound: &SynthSampleSound, note: u8) -> Vec<usize> {
    let playable = |z: &&LoadedSynthSample| !z.pcm.is_empty();
    let covering: Vec<usize> = (0..sound.zones.len())
        .filter(|&i| {
            let z = &sound.zones[i];
            playable(&z) && (z.key_low..=z.key_high).contains(&note)
        })
        .collect();
    if !covering.is_empty() {
        return covering;
    }
    let distance = |z: &LoadedSynthSample| (i16::from(z.root_key) - i16::from(note)).unsigned_abs();
    let Some(best) = sound.zones.iter().filter(playable).map(distance).min() else {
        return Vec::new();
    };
    let near = |i: &usize| playable(&&sound.zones[*i]) && distance(&sound.zones[*i]) == best;
    let root = (0..sound.zones.len())
        .find(near)
        .map(|i| sound.zones[i].root_key);
    (0..sound.zones.len())
        .filter(|i| near(i) && Some(sound.zones[*i].root_key) == root)
        .collect()
}

/// The piano sound that plays `sound`: one stroke per recording, every key mapped. `None` when the
/// sample has nothing to play.
pub fn piano_of(sound: &SynthSampleSound) -> Option<NpnoSound> {
    let mut strokes: Vec<LoadedPianoStroke> = Vec::new();
    let mut index = vec![0; sound.zones.len()];
    for (i, z) in sound.zones.iter().enumerate() {
        let same = |(_, other): &(usize, &LoadedSynthSample)| {
            Arc::ptr_eq(&other.pcm, &z.pcm) && other.root_key == z.root_key
        };
        index[i] = match sound.zones.iter().enumerate().take(i).find(same) {
            Some((j, _)) => index[j],
            None => {
                strokes.push(stroke(z));
                strokes.len() - 1
            }
        };
    }
    let mut zones = Vec::new();
    let (mut key_map, mut stroke_by_key) = ([60u8; 128], [None; 128]);
    for note in 0..128u8 {
        let mut found = zones_for(sound, note);
        // The loudest layer last, as `NpnoSound` keeps them; a key plays its middle one by default.
        found.sort_by_key(|&i| sound.zones[i].vel_low);
        let Some(&middle) = found.get(found.len() / 2) else {
            continue;
        };
        key_map[usize::from(note)] = sound.zones[middle].root_key;
        stroke_by_key[usize::from(note)] = Some(index[middle]);
        for i in found {
            let z = &sound.zones[i];
            zones.push(PianoSampleZone {
                key_low: note,
                key_high: note,
                vel_low: z.vel_low,
                vel_high: z.vel_high,
                root_key: z.root_key,
                tune_cents: 0,
                trigger_release: false,
                damper_down: false,
                stroke_idx: index[i],
            });
        }
    }
    if strokes.is_empty() {
        return None;
    }
    Some(NpnoSound {
        name: sound.name.clone(),
        key_map,
        tuning_cents: [0; 128],
        stroke_by_key,
        strokes,
        zones,
        firmware_level: None,
        category: None,
        in_phase: Vec::new(),
        // Played as before: a library sample has no recorded tails.
        recorded: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(root: u8, keys: (u8, u8), vel: (u8, u8), pcm: &Arc<[f32]>) -> LoadedSynthSample {
        LoadedSynthSample {
            root_key: root,
            key_low: keys.0,
            key_high: keys.1,
            vel_low: vel.0,
            vel_high: vel.1,
            sample_rate: 44_100.0,
            pcm: Arc::clone(pcm),
            pcm_right: None,
            loop_start: Some(1),
            loop_end: Some(3),
            loop_crossfade: 0,
        }
    }

    #[test]
    fn every_key_plays_the_zone_of_its_key_and_velocity_or_the_nearest_root() {
        let pcm = |level: f32| -> Arc<[f32]> { vec![level; 4].into() };
        let (soft, loud, high) = (pcm(0.1), pcm(0.5), pcm(0.3));
        let sound = SynthSampleSound::from_zones(
            "Strings",
            vec![
                zone(48, (40, 59), (1, 80), &soft),
                zone(48, (40, 59), (81, 127), &loud),
                zone(72, (60, 80), (1, 127), &high),
            ],
        );
        let p = piano_of(&sound).expect("a sound");
        assert_eq!(p.strokes.len(), 3);
        assert_eq!(p.strokes[0].loop_start, Some(1), "loops are kept");
        assert_eq!(p.select_stroke(50, 40, false), Some((0, 0)));
        assert_eq!(p.select_stroke(50, 110, false), Some((1, 0)));
        assert_eq!(p.select_stroke(70, 100, false), Some((2, 0)));
        // Below every zone: the nearest root, 48; above: 72.
        assert_eq!(p.select_stroke(20, 110, false), Some((1, 0)));
        assert_eq!(p.select_stroke(120, 10, false), Some((2, 0)));
        assert_eq!(p.key_map[20], 48);
        assert!(p.stroke_by_key.iter().all(Option::is_some));
        // A recording two zones share is one stroke.
        let shared = SynthSampleSound::from_zones(
            "One",
            vec![
                zone(60, (0, 63), (1, 127), &soft),
                zone(60, (64, 127), (1, 127), &soft),
            ],
        );
        assert_eq!(piano_of(&shared).expect("a sound").strokes.len(), 1);
        assert!(piano_of(&SynthSampleSound::from_zones("none", vec![])).is_none());
    }

    #[test]
    fn a_pluck_without_loop_ends_with_its_recording() {
        // One second that dies away, at 35 kHz, no loop.
        let pcm: Vec<f32> = (0..35_000)
            .map(|n| (n as f32 * 0.07).sin() * (-(n as f32) / 5_000.0).exp())
            .collect();
        let mut z = zone(60, (0, 127), (1, 127), &pcm.into());
        (z.sample_rate, z.loop_start, z.loop_end) = (35_000.0, None, None);
        let sound = SynthSampleSound::from_zones("Pluck", vec![z]);
        let mut piano = nord_core::piano::PianoLayer::new(48_000.0);
        piano.set_sound(Some(Arc::new(piano_of(&sound).expect("a sound"))));
        piano.note_on(60, 100);
        let rms = |piano: &mut nord_core::piano::PianoLayer, n: usize| {
            let sum: f32 = (0..n).map(|_| piano.render_frame()[0].powi(2)).sum();
            (sum / n as f32).sqrt()
        };
        let start = rms(&mut piano, 12_000);
        rms(&mut piano, 60_000);
        let late = rms(&mut piano, 24_000);
        println!("start {start} late {late}");
        assert!(
            late < start * 0.01,
            "held past its end: {start} then {late}"
        );
    }

    #[test]
    fn a_sample_file_is_told_from_a_piano_by_its_header() {
        assert!(is_sample(b"CBIN\x01\0\0\0nsmp\0\0\0\0"));
        assert!(!is_sample(b"CBIN\x01\0\0\0npno\0\0\0\0"));
        assert!(!is_sample(b"CBIN"));
    }
}
