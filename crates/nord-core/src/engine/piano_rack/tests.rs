//! The rack in the engine: notes, mix, effects send, pedals, pool and meters.

use super::*;
use crate::midi::{cc, MidiEvent};

const FS: f32 = 48_000.0;

fn tone(freq: f32) -> Option<Arc<NpnoSound>> {
    let pcm: Vec<f32> = (0..48_000)
        .map(|n| (n as f32 * freq * std::f32::consts::TAU / FS).sin() * 0.3)
        .collect();
    let mut s = NpnoSound::new_synthetic("tone", 60, &pcm, FS);
    s.strokes[0].loop_start = Some(0);
    s.strokes[0].loop_end = Some(48_000);
    Some(Arc::new(s))
}

/// Engine with only Piano A active and a rack whose first `n` channels have a sound.
fn engine(n: usize) -> Stage4Engine {
    engine_with(n, false)
}

pub(super) fn engine_with(n: usize, hifi: bool) -> Stage4Engine {
    let mut e = Stage4Engine::new(FS);
    e.scene.scene_1_mask = 1 << crate::morph::LayerId::PianoA as u8;
    let mut rack = PianoRack::new(&e.piano_a);
    if hifi {
        rack = rack.with_hifi();
    }
    for i in 0..n {
        rack.replace_sound(i, tone(220.0 * (i + 1) as f32));
    }
    assert!(e.install_piano_rack(Box::new(rack)).is_none());
    e
}

pub(super) fn note(e: &mut Stage4Engine, note: u8, on: bool) {
    let (channel, velocity) = (0, 100);
    e.handle_midi(if on {
        MidiEvent::NoteOn {
            channel,
            note,
            velocity,
        }
    } else {
        MidiEvent::NoteOff {
            channel,
            note,
            velocity,
        }
    });
}

pub(super) fn level(e: &mut Stage4Engine, frames: usize) -> [f32; 2] {
    (0..frames).fold([0.0f32; 2], |m, _| {
        let f = e.render_frame();
        [m[0].max(f[0].abs()), m[1].max(f[1].abs())]
    })
}

fn edit(e: &mut Stage4Engine, i: usize, x: RackEdit) {
    e.piano_rack_mut().expect("rack").edit(i, x);
    level(e, 4800);
}

fn voices(e: &mut Stage4Engine) -> Vec<usize> {
    let rack = e.piano_rack_mut().expect("rack");
    let all = rack.channels.iter();
    all.map(|c| c.layers.iter().map(|l| l.active_voice_count()).sum())
        .collect()
}

#[test]
fn a_key_plays_every_channel_with_a_sound_and_nothing_else() {
    let mut e = engine(3);
    note(&mut e, 60, true);
    assert_eq!(voices(&mut e), [1, 1, 1, 0, 0, 0, 0, 0]);
    assert_eq!(e.piano_a.active_voice_count(), 0);
    assert!(level(&mut e, 4800)[0] > 0.01);
    assert_eq!(engine(0).render_frame(), [0.0; 2]);
}

#[test]
fn level_pan_mute_and_solo_shape_the_mix() {
    let mut e = engine(2);
    note(&mut e, 60, true);
    let rack = e.piano_rack_mut().expect("rack");
    // The mix before the layer effects, after the gains have settled.
    let mut after = |i: usize, x: RackEdit| {
        rack.edit(i, x);
        for _ in 0..4800 {
            rack.render_frame();
        }
        (0..4800).fold([0.0f32; 2], |m, _| {
            let f = rack.render_frame().fx;
            [m[0].max(f[0].abs()), m[1].max(f[1].abs())]
        })
    };
    let full = after(1, RackEdit::Mute(true))[0];
    let half = after(0, RackEdit::Level(0.45))[0];
    assert!((half / full - 0.25).abs() < 0.02, "squared law: {half}");
    let [l, r] = after(0, RackEdit::Pan(1.0));
    assert!(l < 1e-6 && r > 0.01, "{l} {r}");
    assert!(after(0, RackEdit::Mute(true))[1] < 1e-6);
    assert!(after(1, RackEdit::Mute(false))[0] > 0.01);
    after(0, RackEdit::Mute(false));
    let [l, r] = after(0, RackEdit::Solo(true));
    assert!(l < 1e-6 && r > 0.01, "only channel 0: {l} {r}");
}
#[test]
fn silent_channels_start_no_voices() {
    let mut e = engine(3);
    edit(&mut e, 1, RackEdit::Mute(true));
    note(&mut e, 60, true);
    assert_eq!(voices(&mut e)[..3], [1, 0, 1]);
}

/// Peak of the echo alone: one click on channels 0 and 1, whose sends are `sends`.
fn echo(sends: [bool; 2]) -> f32 {
    let mut e = engine(2);
    let fx = &mut e.fx_chains[2];
    fx.reverb_model = crate::fx::ReverbModel::Off;
    (fx.delay_enabled, fx.delay_time_ms) = (true, 600.0);
    for (i, on) in sends.into_iter().enumerate() {
        edit(&mut e, i, RackEdit::Fx(on));
    }
    note(&mut e, 60, true);
    level(&mut e, 4800);
    let rack = e.piano_rack_mut().expect("rack");
    (0..2).for_each(|i| rack.edit(i, RackEdit::Mute(true)));
    // Past the fade of the mute, up to the second echo.
    level(&mut e, 9600);
    level(&mut e, 24_000)[0]
}

#[test]
fn only_channels_with_the_send_on_reach_the_effects() {
    let [both, first, none] = [[true, true], [true, false], [false, false]].map(echo);
    assert!(first > 0.01 && both > first * 1.3, "{both} {first}");
    assert!(none < 1e-5, "{none}");
}

#[test]
fn a_channel_past_the_effects_keeps_its_level() {
    let peak = |on| {
        let mut e = engine(1);
        e.fx_chains[2].reverb_model = crate::fx::ReverbModel::Off;
        edit(&mut e, 0, RackEdit::Fx(on));
        note(&mut e, 60, true);
        level(&mut e, 9600)[0]
    };
    let (through, past) = (peak(true), peak(false));
    assert!((through / past - 1.0).abs() < 0.02, "{through} {past}");
}

#[test]
fn pedals_bend_and_settings_reach_the_channels() {
    let mut e = engine(2);
    let cc = |e: &mut Stage4Engine, controller, value| {
        e.handle_midi(MidiEvent::ControlChange {
            channel: 0,
            controller,
            value,
        });
    };
    cc(&mut e, cc::SUSTAIN_PEDAL, 127);
    note(&mut e, 60, true);
    note(&mut e, 60, false);
    level(&mut e, 24_000);
    assert_eq!(voices(&mut e)[..2], [1, 1], "the damper pedal holds");
    cc(&mut e, cc::SUSTAIN_PEDAL, 0);
    level(&mut e, 48_000);
    assert_eq!(voices(&mut e)[..2], [0, 0]);

    cc(&mut e, cc::SOFT_PEDAL, 127);
    e.pedals.pstick[2] = true;
    e.handle_midi(MidiEvent::PitchBend {
        channel: 0,
        value: 16_383,
    });
    let mut s = e.global_settings();
    s.fine_tune_cents = 12.0;
    e.set_global_settings(s);
    for l in e.piano_rack_mut().expect("rack").layers_mut() {
        assert!(l.soft_pedal_down && l.bend_cents() > 190.0);
        assert_eq!(l.master_tune_cents, 12.0);
    }
    e.panic();
    let mut layers = e.piano_rack_mut().expect("rack").layers_mut();
    assert!(layers.all(|l| !l.soft_pedal_down));
}

#[test]
fn the_pool_renders_the_same_bits() {
    [false, true].into_iter().for_each(same_bits);
}

fn same_bits(hifi: bool) {
    let mut a = engine_with(5, hifi);
    a.piano_rack_mut()
        .expect("rack")
        .edit(2, RackEdit::Pan(0.4));
    a.piano_rack_mut()
        .expect("rack")
        .edit(1, RackEdit::Fx(false));
    [48, 60, 67].into_iter().for_each(|n| note(&mut a, n, true));
    let mut b = a.clone();
    for threads in [2, 4] {
        let mut pool = RenderPool::new(threads, || {});
        for frames in [128usize, 5, 300, 64] {
            b.render_frames(&mut pool, frames, |_, f| {
                assert_eq!(
                    f.map(f32::to_bits),
                    a.render_frame_multi().map(f32::to_bits)
                );
            });
        }
    }
}

#[test]
fn a_channel_plays_two_pianos_under_one_fader() {
    for hifi in [false, true] {
        let mut e = engine_with(1, hifi);
        let second = RACK_CHANNELS;
        let rack = e.piano_rack_mut().expect("rack");
        assert!(rack.replace_sound(second, tone(440.0)).is_none());
        rack.edit(second, RackEdit::Octave(1));
        rack.edit(second, RackEdit::Trim(0.5));
        // Not a setting of one piano.
        rack.edit(second, RackEdit::Mute(true));
        let octaves = |e: &mut Stage4Engine| {
            let c = &e.piano_rack_mut().expect("rack").channels[0];
            c.layers.each_ref().map(|l| l.octave_shift)
        };
        assert_eq!(octaves(&mut e), [0, 1]);
        note(&mut e, 60, true);
        assert_eq!(voices(&mut e)[..2], [2, 0]);
        let both = level(&mut e, 4800)[0];
        edit(&mut e, second, RackEdit::Trim(0.0));
        let first = level(&mut e, 4800)[0];
        assert!(both > 1.2 * first && first > 0.01, "{both} {first}");
        edit(&mut e, 0, RackEdit::Mute(true));
        edit(&mut e, second, RackEdit::Trim(1.0));
        assert!(level(&mut e, 4800)[0] < 0.1 * first, "the fader rules both");
        let rack = e.piano_rack_mut().expect("rack");
        assert!(rack.replace_sound(second, None).is_some());
        assert!(rack.replace_sound(2 * second, tone(1.0)).is_some());
        note(&mut e, 64, true);
        assert_eq!(voices(&mut e)[0], 1, "only the first piano still rings");
    }
}

#[test]
fn loud_chords_in_high_fidelity_never_reach_the_clamp() {
    let loudest = |hifi| {
        let mut e = engine_with(8, hifi);
        (40..70).for_each(|n| note(&mut e, n, true));
        (level(&mut e, 9600)[0], e.master_bus.clamped_frames)
    };
    assert!(loudest(false).1 > 0);
    let (peak, clamped) = loudest(true);
    assert!(clamped == 0 && peak > 0.5 && peak < 1.0, "{peak} {clamped}");
}

#[test]
fn meters_follow_the_channel_and_out_of_range_is_ignored() {
    let mut e = engine(1);
    let meters = e.piano_rack_mut().expect("rack").meters();
    note(&mut e, 60, true);
    level(&mut e, 2400);
    e.publish_telemetry();
    let read = |i: usize| f32::from_bits(meters[i].load(Ordering::Relaxed));
    assert!(read(0) > 0.01 && read(1) == 0.0);
    let rack = e.piano_rack_mut().expect("rack");
    rack.edit(99, RackEdit::Mute(true));
    rack.edit(2 * RACK_CHANNELS, RackEdit::Trim(0.0));
    assert!(rack.replace_sound(99, tone(1.0)).is_some());
}

#[test]
fn the_voices_of_one_pedalled_piano_spread_over_the_pool_with_the_same_bits() {
    let mut a = engine_with(2, true);
    a.handle_midi(MidiEvent::ControlChange {
        channel: 0,
        controller: cc::SUSTAIN_PEDAL,
        value: 127,
    });
    (30..80).for_each(|n| note(&mut a, n, true));
    let sounding = a.piano_rack_mut().expect("rack").active_voice_count();
    assert!(
        sounding > 2 * VOICES_PER_ITEM,
        "{sounding} voices make several groups"
    );
    let mut b = a.clone();
    let mut pool = RenderPool::new(4, || {});
    for frames in [256usize, 17, 512, 100] {
        b.render_frames(&mut pool, frames, |_, f| {
            assert_eq!(
                f.map(f32::to_bits),
                a.render_frame_multi().map(f32::to_bits)
            );
        });
    }
    let rack = |e: &mut Stage4Engine| e.piano_rack_mut().expect("rack").active_voice_count();
    assert_eq!(rack(&mut a), rack(&mut b));
}
