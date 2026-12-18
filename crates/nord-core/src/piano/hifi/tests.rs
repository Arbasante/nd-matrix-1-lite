//! The high-fidelity engine in a layer: notes, pedal, levels and block sizes.

use crate::piano::npno_level::{test_image, NpnoLevel};
use crate::piano::{LoadedPianoStroke, NpnoSound, PianoCategory, PianoLayer, PianoSampleZone};
use std::sync::Arc;

const FS: f32 = 48_000.0;
const LEN: usize = 30_000;

/// Stroke whose left side is a sine of `left` cycles per 1000 samples, the right side of `right`.
fn stroke(left: f32, right: f32, level: f32) -> LoadedPianoStroke {
    let tone = |c: f32| -> Arc<[i16]> {
        (0..LEN)
            .map(|n| {
                let x = n as f32 * c * std::f32::consts::TAU / 1000.0;
                (x.sin() * level * 8192.0).round() as i16
            })
            .collect()
    };
    let mut s = NpnoSound::new_synthetic("s", 60, &[0.0], 35_000.0)
        .strokes
        .remove(0);
    s.pcm = tone(left).into();
    s.pcm_right = Some(tone(right).into());
    (s.loop_start, s.loop_end) = (Some(10_000), Some(30_000));
    s.integer_pcm = true;
    s
}

/// A grand with one root: two strengths with the dampers on (10 cycles) and two with them lifted
/// (20 cycles), and a key-up stroke.
fn grand() -> Arc<NpnoSound> {
    let records = [(0, 0, 0), (0, 0, 60), (1, 0, 0), (1, 0, 60)];
    let mut image = test_image(60, &records, 0);
    image[0x44] = 5;
    let mut s = NpnoSound::new_synthetic("grand", 60, &[0.0], 35_000.0);
    s.strokes = vec![
        stroke(10.0, 10.0, 0.5),
        stroke(10.0, 10.0, 0.5),
        stroke(20.0, 20.0, 0.5),
        stroke(20.0, 20.0, 0.5),
    ];
    let model = NpnoLevel::parse(&image).expect("model");
    s.in_phase = super::phase::in_phase(&model, &s.strokes);
    assert_eq!(s.in_phase, [true, false, true, false]);
    s.firmware_level = Some(Arc::new(model));
    Arc::new(s)
}

pub(super) fn layer(hifi: bool) -> PianoLayer {
    let mut p = PianoLayer::new(FS);
    p.string_resonance_enabled = false;
    p.pedal_noise_enabled = false;
    p.set_sound(Some(grand()));
    if hifi {
        p.prepare_hifi();
    }
    p
}

fn render(p: &mut PianoLayer, frames: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; frames];
    p.render_block(&mut out);
    out
}

/// Amplitude of the tone with `cycles` per 1000 stroke samples on the left side.
fn amount(out: &[[f32; 2]], cycles: f32) -> f32 {
    let w = cycles * std::f32::consts::TAU / 1000.0 * 35.0 / 48.0;
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for (n, f) in out.iter().enumerate() {
        a += f[0] * (n as f32 * w).sin();
        b += f[0] * (n as f32 * w).cos();
    }
    2.0 * a.hypot(b) / out.len() as f32
}

#[test]
fn blocks_of_any_size_give_the_same_bits_as_single_frames() {
    let play = |sizes: &[usize]| {
        let mut p = layer(true);
        (p.unison, p.timbre) = (2, crate::piano::PianoTimbre::Bright);
        p.string_resonance_enabled = true;
        p.note_on(48, 1);
        let mut out = Vec::new();
        let mut step = 0;
        for part in 0..8 {
            match part {
                0 => p.note_on(60, 90),
                2 => p.set_damper_pedal(true, 100),
                3 => p.note_off(60),
                4 => p.note_on(60, 40),
                5 => p.note_off(60),
                6 => p.set_damper_pedal(false, 100),
                _ => {}
            }
            let mut left = 3000;
            while left > 0 {
                let n = sizes[step % sizes.len()].min(left);
                out.extend(render(&mut p, n));
                left -= n;
                step += 1;
            }
        }
        out
    };
    let want = play(&[1]);
    assert!(want.iter().any(|f| f[0].abs() > 0.1));
    for sizes in [&[256][..], &[1000], &[7, 64, 1, 333]] {
        assert!(play(sizes) == want, "{sizes:?}");
    }
}

#[test]
fn the_pedal_opens_the_strings_of_a_note_that_already_sounds() {
    let mut p = layer(true);
    p.note_on(60, 100);
    let dry = render(&mut p, 9600);
    assert!(amount(&dry, 10.0) > 0.1 && amount(&dry, 20.0) < 0.005);
    p.set_damper_pedal(true, 100);
    render(&mut p, 24_000);
    let open = render(&mut p, 9600);
    assert!(amount(&open, 20.0) > 0.1 && amount(&open, 10.0) < 0.005);
}

#[test]
fn a_note_takes_one_voice_and_is_as_loud_as_the_two_of_the_default_engine() {
    let peak = |hifi: bool, velocity: u8| {
        let mut p = layer(hifi);
        p.note_on(60, velocity);
        let voices = p.active_voice_count();
        let out = render(&mut p, 4800);
        (voices, amount(&out, 10.0) + amount(&out, 20.0))
    };
    for velocity in [20, 64, 127] {
        let (a, b) = (peak(false, velocity), peak(true, velocity));
        assert_eq!((a.0, b.0), (2, 1));
        // The receiver path of the hardware against the older scale.
        let want = crate::piano::downstream::receiver_path_sample_scale() / 0.55;
        let got = b.1 / a.1;
        assert!((got - want).abs() < 0.05, "velocity {velocity}: {got}");
    }
}

#[test]
fn louder_strikes_are_always_louder() {
    let mut last = 0.0;
    for velocity in 1..=120 {
        let mut p = layer(true);
        p.note_on(60, velocity);
        let now = amount(&render(&mut p, 4800), 10.0);
        assert!(
            now >= last * 0.999,
            "velocity {velocity}: {now} after {last}"
        );
        last = now;
    }
}

#[test]
fn keys_without_a_recording_are_silent_and_the_switch_fades_notes_out() {
    let mut p = layer(true);
    let mut bare = NpnoSound::clone(&grand());
    bare.firmware_level = None;
    bare.stroke_by_key = [None; 128];
    p.set_sound(Some(Arc::new(bare)));
    p.note_on(60, 100);
    assert_eq!(p.active_voice_count(), 0);

    let mut p = layer(true);
    p.note_on(60, 120);
    let last = render(&mut p, 500)[499];
    p.set_hifi(false);
    assert!(!p.hifi_on() && p.active_voice_count() == 0);
    let next = p.render_frame();
    assert!((next[0] - last[0]).abs() < 0.02, "{next:?} after {last:?}");
    p.set_hifi(true);
    assert!(p.hifi_on());
    let mut never = layer(false);
    never.set_hifi(true);
    assert!(!never.hifi_on(), "not prepared");
}

#[test]
fn a_held_key_rings_with_the_notes_of_the_others_on_acoustic_pianos_only() {
    // What is left of a short note on a silently held F3: the test tone (350 Hz) is its octave.
    let left = |held: bool, resonance: bool, category: PianoCategory| {
        let mut p = layer(true);
        p.string_resonance_enabled = resonance;
        p.category = category;
        if held {
            p.note_on(53, 1);
            // Its own tone is over, the key stays down.
            p.fade_voices();
            render(&mut p, 4800);
        }
        p.note_on(60, 120);
        render(&mut p, 24_000);
        p.note_off(60);
        render(&mut p, 48_000);
        let out = render(&mut p, 9600);
        out.iter().fold(0.0f32, |m, f| m.max(f[0].abs()))
    };
    let ring = left(true, true, PianoCategory::Grand);
    assert!(ring > 1e-3, "{ring}");
    assert_eq!(left(false, true, PianoCategory::Grand), 0.0);
    assert_eq!(left(true, false, PianoCategory::Grand), 0.0);
    assert_eq!(left(true, true, PianoCategory::Electric), 0.0);
}

#[test]
fn the_top_keys_have_no_damper() {
    let left = |top: u8| {
        let mut sound = NpnoSound::clone(&grand());
        sound.zones.push(PianoSampleZone {
            key_low: 0,
            key_high: top,
            vel_low: 1,
            vel_high: 127,
            root_key: 60,
            tune_cents: 0,
            trigger_release: true,
            damper_down: false,
            stroke_idx: 0,
        });
        // A key-up stroke without a sound of its own.
        sound.strokes.push(stroke(10.0, 10.0, 0.0));
        sound.zones[0].stroke_idx = sound.strokes.len() - 1;
        let mut p = layer(true);
        p.set_sound(Some(Arc::new(sound)));
        p.note_on(60, 100);
        render(&mut p, 4800);
        p.note_off(60);
        render(&mut p, 24_000);
        amount(&render(&mut p, 4800), 10.0)
    };
    assert!(left(59) > 0.05, "no damper: {}", left(59));
    assert!(left(60) < 1e-3, "damped: {}", left(60));
}
