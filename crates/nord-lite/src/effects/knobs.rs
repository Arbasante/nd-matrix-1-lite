//! What each knob of the Layer Effects bay sets, in the units of the engine.

use nord_core::fx::AmpCabinet;
use nord_gui::panel::param_hint::table::{DELAY_MS, EQ_DB, MID_HZ};
use nord_gui::panel::ui_state::fx::{ChainUi, MST_LABELS};

/// Rate ranges (Hz) of the two modulation units. ASSUMED: those of the engine's `FxFloat` clamps.
const MOD1_HZ: (f32, f32) = (0.1, 20.0);
const MOD2_HZ: (f32, f32) = (0.1, 10.0);
/// Share of the whole, and the same with the engine's stability bound for the delay feedback.
const SHARE: (f32, f32) = (0.0, 1.0);
const FEEDBACK: (f32, f32) = (0.0, 0.95);

enum Scale {
    Percent,
    Db,
    /// Logarithmic scales.
    Hz,
    Ms,
}

/// The value behind a knob.
enum Param<'a> {
    Range(&'a mut f32, (f32, f32), Scale),
    /// Division of the Master Clock; 0 = free.
    Clock(&'a mut usize),
    Switch(&'a mut bool),
}

/// Name and value of `knob` (index in the panel layout). `alt` picks the second function.
fn param(c: &mut ChainUi, knob: usize, alt: bool) -> Option<(&'static str, Param<'_>)> {
    use Param::{Clock, Range, Switch};
    use Scale::{Db, Hz, Ms, Percent};
    let filter = matches!(c.cabinet, AmpCabinet::LpFilter | AmpCabinet::HpFilter);
    let clock1 = c.mod1_has_clock() && (alt || c.mod1_mst > 0);
    Some(match knob {
        17 if c.mod1_ped && c.mod1_has_ped() => {
            ("Mod 1 pedal", Range(&mut c.mod1_ped_pos, SHARE, Percent))
        }
        17 if clock1 => ("Mod 1 clock", Clock(&mut c.mod1_mst)),
        17 => ("Mod 1 rate", Range(&mut c.mod1_rate, MOD1_HZ, Hz)),
        18 => ("Mod 1 amount", Range(&mut c.mod1_amount, SHARE, Percent)),
        19 => ("Mod 2 rate", Range(&mut c.mod2_rate, MOD2_HZ, Hz)),
        20 => ("Mod 2 amount", Range(&mut c.mod2_amount, SHARE, Percent)),
        21 => ("Drive", Range(&mut c.drive, SHARE, Percent)),
        22 => ("Frequency", Range(&mut c.mid_freq, MID_HZ, Hz)),
        23 => ("Bass", Range(&mut c.bass, EQ_DB, Db)),
        24 if filter => ("Filter resonance", Range(&mut c.res, SHARE, Percent)),
        24 => ("Mid", Range(&mut c.mid, EQ_DB, Db)),
        25 => ("Treble", Range(&mut c.treble, EQ_DB, Db)),
        26 if alt || c.mst > 0 => ("Delay clock", Clock(&mut c.mst)),
        26 => ("Delay time", Range(&mut c.tempo_ms, DELAY_MS, Ms)),
        27 => ("Delay feedback", Range(&mut c.feedback, FEEDBACK, Percent)),
        28 => ("Delay dry/wet", Range(&mut c.delay_mix, SHARE, Percent)),
        29 if alt => ("Compressor fast", Switch(&mut c.comp_fast)),
        29 => ("Compressor", Range(&mut c.comp_amount, SHARE, Percent)),
        30 => ("Reverb dry/wet", Range(&mut c.reverb_mix, SHARE, Percent)),
        _ => return None,
    })
}

/// Last step of the clock divisions.
fn last_step() -> usize {
    MST_LABELS.len() - 1
}

/// Place of the knob, `0..=1`.
pub fn position(c: &mut ChainUi, knob: usize, alt: bool) -> f32 {
    let at = match param(c, knob, alt) {
        Some((_, Param::Range(v, (lo, hi), Scale::Hz | Scale::Ms))) => {
            (*v / lo).ln() / (hi / lo).ln()
        }
        Some((_, Param::Range(v, (lo, hi), _))) => (*v - lo) / (hi - lo),
        Some((_, Param::Clock(n))) => *n as f32 / last_step() as f32,
        Some((_, Param::Switch(on))) => f32::from(u8::from(*on)),
        None => 0.0,
    };
    at.clamp(0.0, 1.0)
}

/// Turns the knob to `at`, `0..=1`.
pub fn set(c: &mut ChainUi, knob: usize, alt: bool, at: f32) {
    let at = at.clamp(0.0, 1.0);
    match param(c, knob, alt) {
        Some((_, Param::Range(v, (lo, hi), Scale::Hz | Scale::Ms))) => {
            *v = lo * (hi / lo).powf(at);
        }
        Some((_, Param::Range(v, (lo, hi), _))) => *v = lo + at * (hi - lo),
        Some((_, Param::Clock(n))) => *n = (at * last_step() as f32).round() as usize,
        Some((_, Param::Switch(on))) => *on = at > 0.5,
        None => {}
    }
}

/// `Delay time: 375 ms`.
pub fn readout(c: &mut ChainUi, knob: usize, alt: bool) -> String {
    let Some((name, p)) = param(c, knob, alt) else {
        return String::new();
    };
    let value = match p {
        Param::Range(v, _, Scale::Percent) => format!("{:.0} %", *v * 100.0),
        Param::Range(v, _, Scale::Db) => format!("{:+.1} dB", *v),
        Param::Range(v, _, Scale::Ms) => format!("{:.0} ms", *v),
        Param::Range(v, _, Scale::Hz) if *v < 100.0 => format!("{:.2} Hz", *v),
        Param::Range(v, _, Scale::Hz) => format!("{:.0} Hz", *v),
        Param::Clock(n) => MST_LABELS[(*n).min(last_step())].to_string(),
        Param::Switch(on) => if *on { "on" } else { "off" }.to_string(),
    };
    format!("{name}: {value}")
}

/// What Shift + turn does, for the tooltip.
pub fn second(c: &ChainUi, knob: usize) -> Option<&'static str> {
    match knob {
        17 if c.mod1_has_clock() => Some("Shift + turn: follow the Master Clock"),
        26 => Some("Shift + turn: follow the Master Clock"),
        29 => Some("Shift + turn: FAST"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_goes_from_end_to_end() {
        for knob in 17..=30 {
            for alt in [false, true] {
                let mut c = ChainUi::default();
                // Down last: a clock at 0 would hand the knob back to the free value.
                for at in [1.0, 0.0] {
                    set(&mut c, knob, alt, at);
                    let got = position(&mut c, knob, alt);
                    assert!((got - at).abs() < 1e-4, "knob {knob} {alt}: {got}");
                }
                assert!(!readout(&mut c, knob, alt).is_empty());
            }
        }
        assert_eq!(position(&mut ChainUi::default(), 99, false), 0.0);
    }

    #[test]
    fn the_delay_knob_covers_20_ms_to_1500_ms() {
        let mut c = ChainUi::default();
        assert_eq!(readout(&mut c, 26, false), "Delay time: 375 ms");
        set(&mut c, 26, false, 0.0);
        assert!((c.tempo_ms - 20.0).abs() < 0.01);
        set(&mut c, 26, false, 1.0);
        assert!((c.tempo_ms - 1500.0).abs() < 0.1);
    }

    #[test]
    fn tempo_follows_the_clock_until_it_is_turned_fully_back() {
        let mut c = ChainUi::default();
        set(&mut c, 26, true, 5.0 / 17.0);
        assert_eq!(readout(&mut c, 26, false), "Delay clock: 1/4");
        set(&mut c, 26, false, 0.0);
        assert_eq!(c.mst, 0);
        assert_eq!(readout(&mut c, 26, false), "Delay time: 375 ms");
    }

    #[test]
    fn the_mid_knob_is_the_resonance_of_a_filter() {
        let mut c = ChainUi::default();
        set(&mut c, 24, false, 1.0);
        assert_eq!((c.mid, c.res), (16.0, 0.0));
        c.cabinet = AmpCabinet::LpFilter;
        set(&mut c, 24, false, 0.5);
        assert_eq!((c.mid, c.res), (16.0, 0.5));
    }
}
