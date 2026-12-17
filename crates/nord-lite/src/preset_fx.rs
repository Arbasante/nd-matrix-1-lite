//! The effects of a preset as settings of the Layer Effects bay (D313).
//!
//! The values follow `Stage4Engine::apply_fx_chain`, what the full application does with the same
//! block. Dropped: what the modulation wheel and pedals would move, which the bay cannot show.

use nord_core::cbin::FxDecoded;
use nord_core::fx::{pump_sync_beats, AmpCabinet, DelayFilterMode, DELAY_SYNC_BEATS};
use nord_gui::panel::ui_state::fx::{ChainUi, Tone};

/// Place of a stored type: two values per light, the odd one its variation.
fn pair(raw: u8) -> (usize, bool) {
    (usize::from(raw / 2).min(5), raw % 2 == 1)
}

/// Step of the MST CLK selector closest to `beats`; 0 is the free time.
fn clock_step(beats: f32) -> usize {
    let off = |b: &f32| (b - beats).abs();
    let steps = DELAY_SYNC_BEATS.iter().enumerate();
    let best = steps.min_by(|a, b| off(a.1).total_cmp(&off(b.1)));
    best.map_or(0, |(i, _)| i + 1)
}

pub fn chain_of(fx: &FxDecoded) -> ChainUi {
    let unit = |x: f32| x.clamp(0.0, 1.0);
    let (mod1_sel, mod1_variation) = pair(fx.mod1_type_raw);
    let (mod2_sel, mod2_variation) = pair(fx.mod2_type_raw);
    let pump = mod1_sel == 5;
    let mode = fx.amp_mode();
    let (delay_fx, delay_fx_variation) = pair(fx.delay_fb_fx_type);
    let (rev_sel, rev_alt) = pair(fx.reverb_type4());
    ChainUi {
        all_on: true,
        mod1_on: fx.mod1_enabled,
        mod1_sel,
        mod1_rate: 0.1 + unit(fx.mod1_rate) * 14.9,
        mod1_amount: unit(fx.mod1_amount),
        mod1_variation,
        mod1_mst: if pump && fx.mod1_clock_sync {
            clock_step(pump_sync_beats((unit(fx.mod1_rate) * 127.0).round() as u32))
        } else {
            0
        },
        mod2_on: fx.mod2_enabled,
        mod2_sel,
        mod2_rate: 0.1 + unit(fx.mod2_rate) * 9.9,
        mod2_amount: unit(fx.mod2_amount),
        mod2_variation,
        amp_on: fx.amp_enabled,
        cabinet: match mode {
            _ if !fx.amp_enabled => AmpCabinet::Off,
            1 | 2 => AmpCabinet::Twin,
            3 | 4 => AmpCabinet::Jc,
            5 | 6 => AmpCabinet::Small,
            7 => AmpCabinet::ToRotary,
            8 => AmpCabinet::LpFilter,
            9 => AmpCabinet::HpFilter,
            _ => AmpCabinet::Off,
        },
        amp_variation: matches!(mode, 2 | 4 | 6),
        drive: unit(fx.amp_drive / 10.0),
        bass: fx.eq_bass_db,
        mid: fx.eq_mid_db,
        mid_freq: fx.eq_mid_freq_hz(),
        treble: fx.eq_treble_db,
        res: unit(fx.amp_filter_res() / 10.0),
        comp_on: fx.comp_enabled,
        comp_amount: unit(fx.comp_amount),
        comp_fast: fx.comp_fast,
        delay_on: fx.delay_enabled,
        tempo_ms: fx.delay_time_ms(),
        mst: if fx.delay_clock_sync {
            clock_step(fx.delay_sync_beats())
        } else {
            0
        },
        feedback: fx.delay_feedback.clamp(0.0, 0.95),
        delay_mix: unit(fx.delay_mix),
        delay_fx,
        delay_filter: match fx.delay_filter_type() {
            1 => DelayFilterMode::Lp,
            2 => DelayFilterMode::Hp,
            3 => DelayFilterMode::Bp,
            _ => DelayFilterMode::Off,
        },
        ping_pong: fx.delay_ping_pong_on(),
        analog: fx.delay_analog_on(),
        delay_fx_variation: delay_fx > 0 && delay_fx_variation,
        reverb_on: fx.reverb_enabled,
        rev_sel,
        rev_tone: match fx.reverb_color {
            1 => Tone::Dark,
            2 => Tone::Bright,
            _ => Tone::Normal,
        },
        rev_alt,
        reverb_mix: unit(fx.reverb_amount),
        ..ChainUi::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_core::engine::Stage4Engine;
    use nord_core::fx::{LayerFxChain, Mod1Type};
    use nord_gui::audio::{apply_audio_command, standalone_engine, AudioCommand};

    /// The bay must bring the engine where the full application's program load brings it.
    #[test]
    fn the_bay_plays_what_a_program_load_plays() {
        for raw in 0..12u8 {
            let mut fx = FxDecoded::default();
            fx.mod1_enabled = true;
            fx.mod1_type_raw = raw;
            fx.mod1_rate = 0.6;
            fx.mod1_amount = 0.7;
            fx.mod2_enabled = true;
            fx.mod2_type_raw = raw.min(7);
            fx.amp_enabled = true;
            fx.amp_type_new = u16::from(raw);
            fx.amp_drive = 4.0;
            fx.eq_bass_db = 3.0;
            fx.eq_treble_db = -2.0;
            fx.comp_enabled = true;
            fx.comp_amount = 0.5;
            fx.delay_enabled = true;
            fx.delay_mix = 0.3;
            fx.delay_feedback = 0.4;
            fx.delay_fb_fx_type = raw;
            fx.reverb_enabled = true;
            fx.reverb_type_raw = raw / 2;
            fx.reverb_amount = 0.35;
            fx.reverb_color = raw % 3;
            let mut want = LayerFxChain::new(48_000.0);
            Stage4Engine::apply_fx_chain(&mut want, &fx);
            let mut e = standalone_engine(48_000.0);
            for edit in chain_of(&fx).all_edits(1) {
                apply_audio_command(AudioCommand::Fx(edit), &mut e, &mut 1.0);
            }
            let got = &e.fx_chains[2];
            let kinds = |c: &LayerFxChain| {
                let amp = (c.amp_cabinet, c.amp_variation);
                let delay = (c.delay_enabled, c.delay_fx, c.delay_fx_variation);
                let reverb = (c.reverb_model, c.reverb_variation);
                format!(
                    "{:?} {:?} {amp:?} {delay:?} {reverb:?}",
                    c.mod1_type, c.delay_filter
                )
            };
            match raw {
                // The program load plays these as Wah and Tremolo; the bay has their own lights.
                6 | 7 => want.mod1_type = Mod1Type::AutoWah,
                10 | 11 => want.mod1_type = Mod1Type::Pump,
                _ => {}
            }
            assert_eq!(kinds(got), kinds(&want), "type {raw}");
            let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} {b}");
            near(got.mod1_rate_hz, want.mod1_rate_hz);
            near(got.mod1_amount, want.mod1_amount);
            near(got.mod2_rate_hz, want.mod2_rate_hz);
            near(got.drive_amount, want.drive_amount);
            near(got.eq_bass_db, want.eq_bass_db);
            near(got.eq_mid_freq_hz, want.eq_mid_freq_hz);
            near(got.eq_treble_db, want.eq_treble_db);
            near(got.comp_amount, want.comp_amount);
            near(got.delay_time_ms, want.delay_time_ms);
            near(got.delay_feedback, want.delay_feedback);
            near(got.delay_mix, want.delay_mix);
            near(got.reverb_mix, want.reverb_mix);
        }
    }

    #[test]
    fn a_clock_step_is_the_closest_division() {
        for (i, beats) in DELAY_SYNC_BEATS.iter().enumerate() {
            assert_eq!(clock_step(*beats), i + 1);
        }
    }
}
