//! Measures what a player hears from the Delay and the Reverb of one effects rack: echo times and
//! levels, tempo changes, and what is left of an old sound after a unit was switched off.

use super::*;

const FS: f32 = 48_000.0;

/// A chain with every unit off.
fn chain() -> LayerFxChain {
    let mut fx = LayerFxChain::new(FS);
    fx.reverb_model = ReverbModel::Off;
    fx
}

/// Left and right output of `fx` for one click of height 1 followed by silence.
fn click(fx: &mut LayerFxChain, seconds: f32) -> Vec<[f32; 2]> {
    (0..(seconds * FS) as usize)
        .map(|n| fx.process_frame([if n == 0 { 1.0 } else { 0.0 }; 2]))
        .collect()
}

/// Frames the amp stage holds the whole signal back.
const LATENCY: usize = 6;

/// `(milliseconds after the click, height)` of every echo on one side.
fn echoes(out: &[[f32; 2]], side: usize) -> Vec<(f32, f32)> {
    out.iter()
        .enumerate()
        .skip(LATENCY + 1)
        .filter(|(_, f)| f[side].abs() > 1e-3)
        .map(|(n, f)| ((n - LATENCY) as f32 * 1000.0 / FS, f[side]))
        .collect()
}

#[test]
fn echoes_come_at_the_set_time_and_fall_by_the_feedback() {
    let mut fx = chain();
    fx.delay_enabled = true;
    fx.delay_time_ms = 300.0;
    fx.delay_feedback = 0.5;
    fx.delay_mix = 0.5;
    let out = click(&mut fx, 1.6);
    let e = echoes(&out, 0);
    println!("echoes {e:?}");
    assert_eq!(e.len(), 5);
    for (k, (ms, height)) in e.iter().enumerate() {
        assert!(
            (ms - 300.0 * (k + 1) as f32).abs() < 0.1,
            "echo {k}: {ms} ms"
        );
        assert!((height / e[0].1 - 0.5f32.powi(k as i32)).abs() < 0.01);
    }
}

#[test]
fn ping_pong_alternates_between_the_sides() {
    let mut fx = chain();
    fx.delay_enabled = true;
    fx.delay_ping_pong = true;
    fx.delay_time_ms = 200.0;
    fx.delay_feedback = 0.6;
    let out = click(&mut fx, 0.9);
    let times = |side| -> Vec<i32> {
        let e = echoes(&out, side);
        e.iter().map(|(ms, _)| ms.round() as i32).collect()
    };
    println!("left {:?} right {:?}", times(0), times(1));
    assert_eq!((times(0), times(1)), (vec![200, 600], vec![400, 800]));
}

/// Largest step between two frames while `change` happens under a steady 220 Hz tone.
fn worst_step(mut fx: LayerFxChain, change: impl Fn(&mut LayerFxChain)) -> f32 {
    let (mut last, mut worst) = (0.0f32, 0.0f32);
    for n in 0..96_000 {
        if n == 48_000 {
            change(&mut fx);
        }
        let x = (n as f32 * 220.0 * TAU / FS).sin() * 0.5;
        let y = fx.process_frame([x; 2])[0];
        if n > 40_000 {
            worst = worst.max((y - last).abs());
        }
        last = y;
    }
    worst
}

#[test]
fn turning_tempo_does_not_click() {
    let mut fx = chain();
    fx.delay_enabled = true;
    fx.delay_mix = 0.5;
    let turned = worst_step(fx.clone(), |fx| fx.delay_time_ms = 372.7);
    // The tone and its echo add up differently at each time: the louder of the two is the measure.
    let before = worst_step(fx.clone(), |_| {});
    fx.delay_time_ms = 372.7;
    let still = before.max(worst_step(fx, |_| {}));
    println!("largest step: still {still:.4}, turned {turned:.4}");
    assert!(turned < still * 1.1, "{still} {turned}");
}

/// Peak of the first second after a unit, off for two seconds, comes on again without any input.
fn ghost(mut fx: LayerFxChain, switch: impl Fn(&mut LayerFxChain, bool)) -> f32 {
    switch(&mut fx, true);
    for n in 0..24_000 {
        let x = (n as f32 * 220.0 * TAU / FS).sin() * 0.5;
        fx.process_frame([x; 2]);
    }
    switch(&mut fx, false);
    for _ in 0..96_000 {
        fx.process_frame([0.0; 2]);
    }
    switch(&mut fx, true);
    (0..48_000).fold(0.0, |m, _| fx.process_frame([0.0; 2])[0].abs().max(m))
}

#[test]
fn no_old_sound_comes_back_when_a_unit_is_switched_on() {
    let delay = ghost(chain(), |fx, on| fx.delay_enabled = on);
    let reverb = ghost(chain(), |fx, on| {
        fx.reverb_model = if on {
            ReverbModel::Hall
        } else {
            ReverbModel::Off
        };
        fx.reverb_mix = 0.5;
    });
    println!("old sound: delay {delay:.4}, reverb {reverb:.4}");
    assert!(delay == 0.0 && reverb == 0.0, "{delay} {reverb}");
}

#[test]
fn larger_rooms_ring_longer() {
    use ReverbModel::*;
    // Time until the tail stays 60 dB below its peak.
    let ring = |model| {
        let mut fx = chain();
        fx.reverb_model = model;
        fx.reverb_mix = 1.0;
        let out = click(&mut fx, 8.0);
        let tail = &out[48..];
        let peak = tail.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
        let last = tail.iter().rposition(|f| f[0].abs() > peak * 1e-3);
        last.unwrap_or(0) as f32 / FS
    };
    let t = [Booth, Room, Stage, Hall, Cathedral].map(ring);
    println!("seconds to -60 dB: {t:?}");
    assert!(t.windows(2).all(|w| w[0] < w[1]), "{t:?}");
    assert!(t[0] > 0.1 && t[4] < 8.0);
}
