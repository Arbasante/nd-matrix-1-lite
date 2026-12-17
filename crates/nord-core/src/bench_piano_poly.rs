//! Bench workload of a full piano voice pool (`ns4 bench --scenario piano-poly`).
//!
//! The other scenarios play the synthetic start-up piano: one short mono float stroke that takes
//! the `f32` kernel and ends after 1.5 s. A loaded `.npno` sound plays stereo, integer-valued
//! PCM with a sustain loop through the integer SMP kernel (`SmpKernel::interpolate_hw`), so a
//! player who holds many notes pays a cost none of them shows. This workload holds the damper
//! pedal and strikes every key, each on its own stroke, so all [`MAX_PIANO_VOICES`] voices of
//! Piano A sound for the whole run.

use crate::bench::KEY_RANGE;
use crate::engine::{PianoRack, Stage4Engine, RACK_CHANNELS};
use crate::midi::{cc, MidiEvent};
use crate::morph::LayerId;
use crate::piano::{NpnoSound, MAX_PIANO_VOICES};
use std::sync::Arc;

/// Frames of one stroke (0.25 s at 48 kHz). ASSUMED: long enough that the voices read separate
/// memory like a real bank, short enough to build quickly in tests; no effect on the code path.
const STROKE_FRAMES: usize = 12_000;

/// Stereo, looped, integer-valued sound (`y / 8192`, as the `.npno` decoder yields) with one
/// stroke per key of [`KEY_RANGE`].
fn stereo_integer_sound() -> NpnoSound {
    let mut sound = NpnoSound::new_synthetic("Bench Stereo Grand", 60, &[0.0; 1], 48_000.0);
    let template = sound.strokes[0].clone();
    sound.strokes = KEY_RANGE
        .map(|key| {
            let channel = |seed: f32| -> Arc<[f32]> {
                let w = 0.01 + f32::from(key) * 0.0007;
                (0..STROKE_FRAMES)
                    .map(|n| ((n as f32 * w + seed).sin() * 2000.0).round() / 8192.0)
                    .collect()
            };
            let mut stroke = template.clone();
            stroke.root_key = key;
            stroke.pcm = channel(0.0).into();
            stroke.pcm_right = Some(channel(0.7).into());
            stroke.loop_start = Some(STROKE_FRAMES / 4);
            stroke.loop_end = Some(STROKE_FRAMES);
            stroke.integer_pcm = true;
            stroke
        })
        .collect();
    for (i, key) in KEY_RANGE.enumerate() {
        sound.key_map[usize::from(key)] = key;
        sound.stroke_by_key[usize::from(key)] = Some(i);
    }
    sound
}

/// Piano A alone with every voice sounding under the damper pedal, default FX.
pub fn piano_poly_engine(sample_rate: f32) -> Stage4Engine {
    let mut e = Stage4Engine::new(sample_rate);
    e.scene.scene_1_mask = 1 << LayerId::PianoA as u8;
    e.piano_a.set_sound(Some(Arc::new(stereo_integer_sound())));
    hold_every_voice(&mut e);
    e
}

/// The same on each of the eight channels of the piano rack (`--scenario piano-rack`): the most a
/// player of the Lite mixer can ask for. `hifi` takes the high-fidelity engine (`piano-hifi`).
pub fn piano_rack_engine(sample_rate: f32, hifi: bool) -> Stage4Engine {
    let mut e = Stage4Engine::new(sample_rate);
    e.scene.scene_1_mask = 1 << LayerId::PianoA as u8;
    let mut rack = PianoRack::new(&e.piano_a);
    if hifi {
        rack = rack.with_hifi();
    }
    let sound = Arc::new(stereo_integer_sound());
    for i in 0..RACK_CHANNELS {
        rack.replace_sound(i, Some(Arc::clone(&sound)));
    }
    e.install_piano_rack(Box::new(rack));
    hold_every_voice(&mut e);
    e
}

fn hold_every_voice(e: &mut Stage4Engine) {
    e.handle_midi(MidiEvent::ControlChange {
        channel: 0,
        controller: cc::SUSTAIN_PEDAL,
        value: 127,
    });
    for note in KEY_RANGE.take(MAX_PIANO_VOICES) {
        e.handle_midi(MidiEvent::NoteOn {
            channel: 0,
            note,
            velocity: 100,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{run_engine, BenchConfig, Scenario};

    #[test]
    fn the_workload_keeps_the_whole_pool_sounding_through_the_integer_kernel() {
        let mut e = piano_poly_engine(48_000.0);
        assert!(e.piano_a.sound.as_ref().is_some_and(|s| s
            .strokes
            .iter()
            .all(|st| st.integer_pcm && st.pcm_right.is_some())));
        for _ in 0..2 * STROKE_FRAMES {
            e.render_frame();
        }
        assert_eq!(e.piano_a.active_voice_count(), MAX_PIANO_VOICES);
        let r = run_engine(
            BenchConfig {
                scenario: Scenario::PianoPoly,
                warmup_blocks: 1,
                blocks: 4,
                multi_out: false,
            },
            e,
        );
        assert!(r.all_finite && r.peak > 0.0);
    }
}
