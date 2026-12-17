//! The values of a decoded synth layer as the shared display and buttons of `nord_gui` keep them
//! (`SynthLayerUi`). `absorb.rs` is the way back.

use super::LayerExtras;
use nord_core::cbin::SynthLayerDecoded;
use nord_core::cbin::LFO_RATE_HZ_TABLE;
use nord_gui::panel::kb_zone;
use nord_gui::panel::ui_state::{
    Env, SynthLayerUi, GLIDE_MAX, LFO_DESTS, LFO_SHAPES, VIBRATO_DELAYS,
};

/// Raw filter types in the order of the display (`FILTER_TYPES`: LP M, LP 24, LP 12, LP+HP, HP, BP).
/// VERIFIED: stored order `0` LP12, `1` LP24, `2` LP M, `3` LP+HP, `4` BP, `5` HP of
/// `cbin::synth_raw::SynthLayerRaw::filter_type`, checked by `every_filter_type_goes_there_and_back`.
pub const FILTER_RAW: [u8; 6] = [2, 1, 0, 3, 5, 4];
/// Master Clock steps of a stored rate, see `nord_core::synth_params_arp`.
pub const CLOCK_STEPS: usize = 9;

/// Entry of `table` closest to `value`, the first of equal ones.
pub fn nearest(table: &[f32], value: f32) -> usize {
    let off = |x: f32| (x.max(1e-3).ln() - value.max(1e-3).ln()).abs();
    let all = table.iter().enumerate();
    let best = all.min_by(|a, b| off(*a.1).total_cmp(&off(*b.1)));
    best.map_or(0, |(i, _)| i)
}

/// Stored LFO rate, `0..=127`.
pub fn lfo_raw(dec: &SynthLayerDecoded) -> u8 {
    let kept = dec.raw.map(|r| r.lfo_rate_idx.min(127));
    match kept {
        Some(i) if LFO_RATE_HZ_TABLE[usize::from(i)] == dec.lfo_rate_hz => i,
        _ => nearest(&LFO_RATE_HZ_TABLE, dec.lfo_rate_hz) as u8,
    }
}

/// Master Clock step of a stored rate.
pub fn clock_step(raw: u8) -> u8 {
    (CLOCK_STEPS * usize::from(raw.min(127)) / 128) as u8
}

pub fn filter_index(dec: &SynthLayerDecoded) -> u8 {
    use nord_core::synth::FilterModel as M;
    let raw = match (dec.filter_model, dec.raw) {
        (M::Lp12, Some(r)) if r.filter_type == 3 => 3,
        (M::Lp12, _) => 0,
        (M::Lp24, _) => 1,
        (M::Ladder24, _) => 2,
        (M::BandPass, _) => 4,
        (M::HighPass, _) => 5,
    };
    FILTER_RAW.iter().position(|f| *f == raw).unwrap_or(0) as u8
}

fn env(attack: f32, decay: f32, release: f32) -> Env {
    Env {
        attack: attack / 1000.0,
        decay: decay / 1000.0,
        release: release / 1000.0,
    }
}

/// Two bits of step `n`.
pub fn digit(word: u32, n: usize) -> u32 {
    (word >> (2 * n)) & 3
}

fn pattern(dec: &SynthLayerDecoded, out: &mut SynthLayerUi) {
    let p = &dec.pattern;
    out.pattern_on = p.enabled;
    if !p.is_stored() {
        return;
    }
    out.pattern_len = p.steps.clamp(2, 16);
    out.pattern_cursor = out.pattern_cursor.min(out.pattern_len - 1);
    for n in 0..16 {
        (out.step_gate[n], out.step_tie[n]) = match digit(p.gate, n) {
            0 => (8, false),
            1 => (4, false),
            2 => (8, true),
            _ => (0, false),
        };
        out.step_accent[n] = digit(p.accent, n) == 1;
        out.step_pan[n] = match digit(p.pan, n) {
            1 => 0,
            2 => 2,
            _ => 1,
        };
    }
}

/// `dec` for the display. What a layer does not hold (the cursor of the pattern pages) comes
/// from `shown`.
pub fn shown(dec: &SynthLayerDecoded, more: &LayerExtras, shown: &SynthLayerUi) -> SynthLayerUi {
    let mut out = shown.clone();
    let fm = matches!(dec.osc_type, 1 | 2);
    out.sample_mode = dec.osc_mode == nord_core::synth::SynthOscMode::Sample;
    out.wave_type = dec.osc_type.min(3);
    (out.fm_algo, out.wave_cat) = if fm {
        (dec.osc_category.min(4), out.wave_cat)
    } else {
        (out.fm_algo, dec.osc_category)
    };
    out.wave_idx = dec.osc_wave;
    out.osc_ctrl = (dec.detune / 10.0).clamp(0.0, 1.0);
    out.pitch_semi = dec.pitch_coarse_semi;
    out.fine_cents = dec.pitch_fine_cents;
    out.sample_bright = more.bright;
    out.sample_dyn = more.dynamics;
    out.osc_env = env(
        dec.osc_env_attack_ms,
        dec.osc_env_decay_ms,
        dec.osc_env_release_ms,
    );
    out.osc_env_amt = dec.osc_env_amount;
    out.env_to_pitch = dec.osc_env_to_pitch;
    out.osc_vel = dec.osc_env_velocity;
    out.filter_type = filter_index(dec);
    out.kb_track = dec.kb_track.min(3);
    out.drive = (dec.filter_drive * 3.0).round().clamp(0.0, 3.0) as u8;
    out.cutoff_hz = dec.filter_cutoff_hz;
    out.resonance = dec.filter_resonance;
    out.filter_env_amt = dec.filter_env_amount;
    out.filter_env = env(
        dec.filter_env_attack_ms,
        dec.filter_env_decay_ms,
        dec.filter_env_release_ms,
    );
    out.filter_vel = dec.filter_velocity;
    out.amp_env = env(dec.env_attack_ms, dec.env_decay_ms, dec.env_release_ms);
    out.amp_vel = dec.amp_velocity.min(3);
    let shape = LFO_SHAPES.iter().position(|s| s.1 == dec.lfo_shape);
    out.lfo_shape = shape.unwrap_or(0) as u8;
    let dest = LFO_DESTS.iter().position(|d| d.1 == dec.lfo_dest);
    out.lfo_dest = dest.unwrap_or(0) as u8;
    out.lfo_rate_hz = dec.lfo_rate_hz;
    out.lfo_amt = dec.lfo_amount;
    out.lfo_sync = dec.lfo_mst_clk;
    out.lfo_div = clock_step(lfo_raw(dec));
    out.voice = match (dec.mono, dec.legato) {
        (_, true) => 2,
        (true, false) => 1,
        (false, false) => 0,
    };
    out.priority = dec.voice_priority.min(2);
    out.glide = GLIDE_MAX * (dec.glide / 10.0).powi(2);
    out.unison = dec.unison.min(3);
    out.vib_mode = dec.vibrato_mode.min(5);
    out.vib_rate = dec.vibrato_rate_hz;
    out.vib_amount = dec.vibrato_amount;
    out.vib_delay = nearest(&VIBRATO_DELAYS, dec.vibrato_delay_sec) as u8;
    out.arp_run = dec.arp_enabled;
    out.arp_kind = dec.arp.mode.min(2);
    out.arp_dir = dec.arp.direction.min(3);
    out.zigzag = dec.arp.zigzag;
    out.arp_range = 1.0 + f32::from(dec.arp.range_thirds()) / 3.0;
    out.gate_env = dec.arp.gate_env();
    out.arp_rate = dec.arp_bpm;
    out.arp_sync = dec.arp.mst_clk;
    out.arp_div = clock_step(dec.packed_arp_rate() as u8);
    out.kb_sync = dec.arp.kb_sync;
    out.kb_hold_exclude = more.hold_exclude;
    out.pattern_preset = more.pattern_preset;
    out.octave = dec.octave;
    out.kb_zone = kb_zone::position_of(more.zone);
    pattern(dec, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_core::cbin::synth_pattern::SynthPatternDecoded;

    fn show(dec: &SynthLayerDecoded) -> SynthLayerUi {
        shown(dec, &LayerExtras::default(), &SynthLayerUi::default())
    }

    #[test]
    fn the_display_gets_the_values_of_the_sound() {
        let mut dec = SynthLayerDecoded {
            glide: 5.0,
            detune: 4.0,
            legato: true,
            lfo_mst_clk: true,
            lfo_rate_hz: LFO_RATE_HZ_TABLE[127],
            env_attack_ms: 250.0,
            ..Default::default()
        };
        dec.select_wave(false, 3, 2, 4);
        let ui = show(&dec);
        assert_eq!((ui.wave_type, ui.wave_cat, ui.wave_idx), (3, 2, 4));
        assert_eq!((ui.voice, ui.lfo_div), (2, 8));
        assert!((ui.glide / GLIDE_MAX - 0.25).abs() < 1e-6);
        assert!((ui.osc_ctrl - 0.4).abs() < 1e-6 && (ui.amp_env.attack - 0.25).abs() < 1e-6);
        dec.select_wave(true, 3, 2, 4);
        assert!(show(&dec).sample_mode);
    }

    #[test]
    fn a_stored_pattern_fills_the_grid_and_a_blank_one_leaves_it() {
        let mut dec = SynthLayerDecoded::default();
        assert_eq!(show(&dec).pattern_len, SynthLayerUi::default().pattern_len);
        dec.pattern = SynthPatternDecoded {
            enabled: true,
            steps: 4,
            accent: 0b01,
            gate: 0b11_10_01_00,
            pan: 0b10_01,
        };
        let ui = show(&dec);
        assert_eq!(ui.step_gate[..4], [8, 4, 8, 0]);
        assert_eq!(ui.step_tie[..4], [false, false, true, false]);
        assert!(ui.pattern_on && ui.step_accent[0] && !ui.step_accent[1]);
        assert_eq!(ui.step_pan[..3], [0, 2, 1]);
    }

    #[test]
    fn rates_find_their_place_and_clock_step() {
        assert_eq!(nearest(&LFO_RATE_HZ_TABLE, 1.0), 46);
        assert_eq!((clock_step(0), clock_step(14), clock_step(15)), (0, 0, 1));
        assert_eq!(clock_step(200), 8);
    }
}
