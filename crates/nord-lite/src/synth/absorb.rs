//! What a button or dial changed on the shared display goes into the decoded layer, the only
//! place the engine gets its sound from. Values step through the tables of the hardware.

use super::show::{digit, lfo_raw, nearest, CLOCK_STEPS, FILTER_RAW};
use super::{knobs, LayerExtras};
use nord_core::cbin::{SynthLayerDecoded, ENV_ATTACK_MS_TABLE, ENV_DECAY_MS_TABLE};
use nord_core::synth::{EnvKnobs, FilterModel, StripKnobs};
use nord_gui::panel::kb_zone;
use nord_gui::panel::ui_state::{Env, Knob, SynthLayerUi, LFO_DESTS, LFO_SHAPES, VIBRATO_DELAYS};

/// Time ratio of one click of a dial on the shared display (`ui_state::step_time`).
/// VERIFIED: `ENV_STEP` of `nord_gui`, checked by `one_click_is_one_step_of_the_hardware`.
const CLICK: f32 = 1.06;
/// Clicks from which a time counts as set, not turned: the click count is a guess then.
/// ASSUMED: more than one frame of a fast turn makes.
const JUMP: i32 = 40;

/// Moves a time of `table` by the clicks between `was` and `now`, past equal neighbours.
fn step(table: &[f32; 128], at_ms: f32, was: f32, now: f32) -> f32 {
    let clicks = (now / was).ln() / CLICK.ln();
    let (way, clicks) = (clicks.signum() as i32, clicks.abs().round().max(1.0) as i32);
    if clicks > JUMP {
        return table[nearest(table, now * 1000.0)];
    }
    let mut i = nearest(table, at_ms) as i32;
    for _ in 0..clicks {
        let from = table[i as usize];
        while (0..128).contains(&(i + way)) && table[i as usize] == from {
            i += way;
        }
    }
    table[i as usize]
}

fn times(ms: [&mut f32; 3], was: Env, now: Env) {
    let moves = [
        (&ENV_ATTACK_MS_TABLE, was.attack, now.attack),
        (&ENV_DECAY_MS_TABLE, was.decay, now.decay),
        (&ENV_DECAY_MS_TABLE, was.release, now.release),
    ];
    for (ms, (table, was, now)) in ms.into_iter().zip(moves) {
        if was != now {
            *ms = step(table, *ms, was, now);
        }
    }
}

/// The knob positions the engine plays the amp and filter envelopes from.
fn knobs_of(dec: &SynthLayerDecoded) -> StripKnobs {
    let set = |a: f32, d: f32, r: f32| EnvKnobs {
        attack: nearest(&ENV_ATTACK_MS_TABLE, a) as u8,
        decay: nearest(&ENV_DECAY_MS_TABLE, d) as u8,
        release: nearest(&ENV_DECAY_MS_TABLE, r) as u8,
    };
    StripKnobs {
        amp: set(dec.env_attack_ms, dec.env_decay_ms, dec.env_release_ms),
        filter: set(
            dec.filter_env_attack_ms,
            dec.filter_env_decay_ms,
            dec.filter_env_release_ms,
        ),
    }
}

pub fn set_filter(dec: &mut SynthLayerDecoded, index: u8) {
    let raw = FILTER_RAW[usize::from(index) % FILTER_RAW.len()];
    let lfo = lfo_raw(dec);
    let kept = dec.raw.get_or_insert_with(Default::default);
    (kept.filter_type, kept.lfo_rate_idx) = (raw, lfo);
    dec.filter_model = match raw {
        0 | 3 => FilterModel::Lp12,
        1 => FilterModel::Lp24,
        2 => FilterModel::Ladder24,
        4 => FilterModel::BandPass,
        _ => FilterModel::HighPass,
    };
}

/// Stored rate of Master Clock step `n`.
fn raw_of_step(n: u8) -> usize {
    (usize::from(n).min(CLOCK_STEPS - 1) * 128).div_ceil(CLOCK_STEPS)
}

fn put(word: &mut u32, n: usize, value: u32) {
    *word = (*word & !(3 << (2 * n))) | (value << (2 * n));
}

/// Gates from a rest to a step tied to the next one, as stored.
const GATES: [u32; 4] = [3, 1, 0, 2];

fn gate_place(eighths: u8, tie: bool) -> i32 {
    i32::from(eighths) + i32::from(tie)
}

fn pattern(dec: &mut SynthLayerDecoded, was: &SynthLayerUi, now: &SynthLayerUi) {
    let p = &mut dec.pattern;
    p.enabled = now.pattern_on;
    let grid = |u: &SynthLayerUi| {
        (
            u.pattern_len,
            u.step_gate,
            u.step_tie,
            u.step_accent,
            u.step_pan,
            u.pattern_preset,
        )
    };
    if grid(was) == grid(now) {
        return;
    }
    let chosen = was.pattern_preset != now.pattern_preset;
    let fresh = chosen || !p.is_stored() || (p.gate, p.steps) == (0, 2);
    p.steps = now.pattern_len.clamp(2, 16);
    for n in 0..16 {
        let (a, b) = (
            gate_place(was.step_gate[n], was.step_tie[n]),
            gate_place(now.step_gate[n], now.step_tie[n]),
        );
        let place = if fresh || a == b {
            match (now.step_gate[n], now.step_tie[n]) {
                (0, _) => 0,
                (1..=5, _) => 1,
                (_, false) => 2,
                (_, true) => 3,
            }
        } else {
            // One click of the dial is an eighth, the instrument only stores four lengths.
            let at = GATES.iter().position(|g| *g == digit(p.gate, n));
            (at.unwrap_or(0) as i32 + b - a).clamp(0, 3) as usize
        };
        put(&mut p.gate, n, GATES[place]);
        put(&mut p.accent, n, u32::from(now.step_accent[n]));
        let pan = match now.step_pan[n] {
            0 => 1,
            1 => 0,
            _ => 2,
        };
        put(&mut p.pan, n, pan);
    }
}

/// Puts everything that differs between `was` and `now` into `dec` and `more`.
pub fn absorb(
    dec: &mut SynthLayerDecoded,
    more: &mut LayerExtras,
    was: &SynthLayerUi,
    now: &SynthLayerUi,
) {
    if was == now {
        return;
    }
    /// Runs the block when a field differs.
    macro_rules! changed {
        ($($field:ident),+ => $do:expr) => {
            if ($(&was.$field,)+) != ($(&now.$field,)+) {
                $do;
            }
        };
    }
    changed!(sample_mode, wave_type, wave_cat, wave_idx, fm_algo => {
        let fm = matches!(now.wave_type, 1 | 2);
        let category = if fm { now.fm_algo } else { now.wave_cat };
        dec.select_wave(now.sample_mode, now.wave_type, category, now.wave_idx);
    });
    changed!(osc_ctrl => dec.detune = now.osc_ctrl * 10.0);
    changed!(pitch_semi => dec.pitch_coarse_semi = now.pitch_semi);
    changed!(fine_cents => dec.pitch_fine_cents = now.fine_cents);
    changed!(sample_bright => more.bright = now.sample_bright);
    changed!(sample_dyn => more.dynamics = now.sample_dyn);
    times(
        [
            &mut dec.osc_env_attack_ms,
            &mut dec.osc_env_decay_ms,
            &mut dec.osc_env_release_ms,
        ],
        was.osc_env,
        now.osc_env,
    );
    changed!(osc_env_amt => dec.osc_env_amount = now.osc_env_amt);
    changed!(env_to_pitch => dec.osc_env_to_pitch = now.env_to_pitch);
    changed!(osc_vel => dec.osc_env_velocity = now.osc_vel);
    changed!(filter_type => set_filter(dec, now.filter_type));
    changed!(kb_track => dec.kb_track = now.kb_track);
    changed!(drive => dec.filter_drive = now.drive_value());
    changed!(cutoff_hz => dec.filter_cutoff_hz = now.cutoff_hz);
    changed!(resonance => dec.filter_resonance = now.resonance);
    changed!(filter_env_amt => dec.filter_env_amount = now.filter_env_amt.max(0.0));
    changed!(filter_env => {
        dec.filter_env_dedicated = true;
        let ms = [
            &mut dec.filter_env_attack_ms,
            &mut dec.filter_env_decay_ms,
            &mut dec.filter_env_release_ms,
        ];
        times(ms, was.filter_env, now.filter_env);
    });
    changed!(amp_env => {
        let ms = [
            &mut dec.env_attack_ms,
            &mut dec.env_decay_ms,
            &mut dec.env_release_ms,
        ];
        times(ms, was.amp_env, now.amp_env);
    });
    changed!(filter_env, amp_env => {
        if dec.knobs.is_some() {
            dec.knobs = Some(knobs_of(dec));
        }
    });
    changed!(filter_vel => dec.filter_velocity = now.filter_vel);
    changed!(amp_vel => dec.amp_velocity = now.amp_vel);
    changed!(lfo_shape => dec.lfo_shape = LFO_SHAPES[usize::from(now.lfo_shape) % 5].1);
    changed!(lfo_dest => dec.lfo_dest = LFO_DESTS[usize::from(now.lfo_dest) % 4].1);
    changed!(lfo_rate_hz => dec.lfo_rate_hz = now.lfo_rate_hz);
    changed!(lfo_amt => dec.lfo_amount = now.lfo_amt);
    changed!(lfo_sync => dec.lfo_mst_clk = now.lfo_sync);
    changed!(lfo_div => {
        knobs::set(dec, Knob::LfoRate, raw_of_step(now.lfo_div) as f32 / 127.0);
    });
    changed!(voice => (dec.mono, dec.legato) = (now.voice == 1, now.voice == 2));
    changed!(priority => dec.voice_priority = now.priority);
    changed!(unison => dec.unison = now.unison);
    changed!(vib_mode => dec.vibrato_mode = now.vib_mode);
    changed!(vib_rate => dec.vibrato_rate_hz = now.vib_rate);
    changed!(vib_amount => dec.vibrato_amount = now.vib_amount);
    changed!(vib_delay =>
        dec.vibrato_delay_sec = VIBRATO_DELAYS[usize::from(now.vib_delay) % VIBRATO_DELAYS.len()]);
    changed!(arp_run => dec.arp_enabled = now.arp_run);
    changed!(arp_kind => dec.arp.mode = now.arp_kind);
    changed!(arp_dir => dec.arp.direction = now.arp_dir);
    changed!(zigzag => dec.arp.zigzag = now.zigzag);
    changed!(kb_sync => dec.arp.kb_sync = now.kb_sync);
    changed!(arp_sync => dec.arp.mst_clk = now.arp_sync);
    changed!(arp_div => {
        knobs::set(dec, Knob::ArpRate, raw_of_step(now.arp_div) as f32 / 127.0);
    });
    changed!(kb_hold_exclude => more.hold_exclude = now.kb_hold_exclude);
    changed!(pattern_preset => more.pattern_preset = now.pattern_preset);
    changed!(octave => dec.octave = now.octave);
    changed!(kb_zone => more.zone = kb_zone::leds(now.kb_zone));
    pattern(dec, was, now);
}

#[cfg(test)]
#[path = "absorb_tests.rs"]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn two_bit_fields_clock_steps_and_gate_places() {
        let mut w = u32::MAX;
        put(&mut w, 3, 1);
        assert_eq!(w, !(2 << 6));
        assert_eq!(raw_of_step(0), 0);
        assert!(raw_of_step(255) <= 128);
        assert!((1..CLOCK_STEPS as u8).all(|n| raw_of_step(n) > raw_of_step(n - 1)));
        assert_eq!(gate_place(2, true), 3);
        assert_eq!(GATES.len(), 4);
    }
}
