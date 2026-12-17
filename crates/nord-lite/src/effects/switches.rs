//! Buttons and lights of the Layer Effects bay.
//!
//! The numbers are the indices of `assets/baked/panel_layout.json`; which light belongs to which
//! print was read from the plate picture. The type tables come from `nord_gui`, where they follow
//! the manual.

use nord_core::fx::{AmpCabinet, DelayFilterMode};
use nord_gui::panel::ui_state::fx::{ChainUi, TapTempo, Tone, DELAY_FX, MOD1, MOD2, REVERB};

/// The button printed SHIFT / EXIT.
pub const SHIFT: usize = 82;

/// Length of one blink of the TAP light. ASSUMED: short enough to show the longest tempo as a beat.
const BLINK_MS: u32 = 60;

/// Amp types as printed, left column down, then right column down.
const AMPS: [(AmpCabinet, &str); 6] = [
    (AmpCabinet::Small, "SMALL"),
    (AmpCabinet::Jc, "JC"),
    (AmpCabinet::Twin, "TWIN"),
    (AmpCabinet::ToRotary, "TO ROTARY"),
    (AmpCabinet::LpFilter, "LP FILTER"),
    (AmpCabinet::HpFilter, "HP FILTER"),
];

/// Delay filters as printed: none, HP, LP, both lights = BP.
const FILTERS: [(DelayFilterMode, &str); 4] = [
    (DelayFilterMode::Off, "off"),
    (DelayFilterMode::Hp, "HP"),
    (DelayFilterMode::Lp, "LP"),
    (DelayFilterMode::Bp, "BP"),
];

fn amp(c: &ChainUi) -> Option<usize> {
    AMPS.iter().position(|a| a.0 == c.cabinet)
}

fn filter(c: &ChainUi) -> usize {
    let n = FILTERS.iter().position(|f| f.0 == c.delay_filter);
    n.unwrap_or(0)
}

/// Place on the plate (left column down, right column down) of entry `n` of the shared type
/// tables, whose first three run from the bottom of the left column up. Its own inverse.
fn place(n: usize) -> usize {
    if n < 3 {
        2 - n
    } else {
        n
    }
}

/// Next type in the order of the plate.
fn next(n: usize) -> usize {
    place((place(n) + 1) % 6)
}

/// Presses `button`; `alt` is its second function, `now_ms` the time of a tap.
pub fn press(c: &mut ChainUi, button: usize, alt: bool, tap: &mut TapTempo, now_ms: u32) {
    match (button, alt) {
        (78, _) => c.all_on ^= true,
        (83, true) if c.mod1_has_ped() => c.mod1_ped ^= true,
        (83, true) => c.mod1_variation ^= true,
        (83, false) => c.mod1_sel = next(c.mod1_sel),
        (84, _) => c.mod1_on ^= true,
        (85, true) => c.mod2_variation ^= true,
        (85, false) => c.mod2_sel = next(c.mod2_sel),
        (86, _) => c.mod2_on ^= true,
        (87, true) => c.amp_variation ^= true,
        (87, false) => {
            // One step more than types: no model, only drive and EQ.
            let n = amp(c).map_or(0, |n| n + 1);
            c.cabinet = AMPS.get(n).map_or(AmpCabinet::Off, |a| a.0);
        }
        (88, _) => c.amp_on ^= true,
        (89, true) => c.delay_fx_variation ^= true,
        (89, false) => c.delay_fx = (c.delay_fx + 1) % DELAY_FX.len(),
        (90, true) => c.analog ^= true,
        (90, false) => {
            if let Some(ms) = tap.tap(now_ms) {
                let (min, max) = nord_gui::panel::param_hint::table::DELAY_MS;
                c.tempo_ms = ms.clamp(min, max);
                c.mst = 0;
            }
        }
        (91, true) => c.ping_pong ^= true,
        (91, false) => c.delay_filter = FILTERS[(filter(c) + 1) % FILTERS.len()].0,
        (92, _) => c.delay_on ^= true,
        (93, _) => c.comp_on ^= true,
        (94, _) => {
            c.rev_tone = match c.rev_tone {
                Tone::Normal => Tone::Bright,
                Tone::Bright => Tone::Dark,
                Tone::Dark => Tone::Normal,
            }
        }
        (95, true) => c.rev_alt ^= true,
        (95, false) => c.rev_sel = next(c.rev_sel),
        (96, _) => c.reverb_on ^= true,
        _ => {}
    }
}

/// Tooltip: what the button is set to and what its second function is.
pub fn tip(c: &ChainUi, button: usize) -> String {
    let on = |name: &str, on: bool| format!("{name}: {}", if on { "on" } else { "off" });
    let alt = |name: &str, value: &str, second: &str| {
        format!("{name}: {value}\nRight click or Shift + click: {second}")
    };
    match button {
        78 => on("All effects", c.all_on),
        SHIFT => "Shift: the next press or turn uses the second function".to_string(),
        83 => {
            let second = if c.mod1_has_ped() {
                "pedal"
            } else {
                "variation"
            };
            alt("Mod 1", MOD1[c.mod1_sel.min(5)].label, second)
        }
        84 => on("Mod 1", c.mod1_on),
        85 => alt("Mod 2", MOD2[c.mod2_sel.min(5)].label, "variation"),
        86 => on("Mod 2", c.mod2_on),
        87 => {
            let name = amp(c).map_or("no model, only drive and EQ", |n| AMPS[n].1);
            alt("Amp", name, "variation")
        }
        88 => on("Amp and EQ", c.amp_on),
        89 => {
            let name = match c.delay_fx {
                0 => "none",
                n => DELAY_FX[n.min(5)].label,
            };
            alt("Effect on the repeats", name, "variation")
        }
        90 => alt("Tap", "click in the tempo of the song", "analog"),
        91 => alt("Filter on the repeats", FILTERS[filter(c)].1, "ping pong"),
        92 => on("Delay", c.delay_on),
        93 => on("Compressor", c.comp_on),
        94 => format!("Reverb tone: {:?}", c.rev_tone),
        95 => {
            let name = REVERB[c.rev_sel.min(5)].label;
            alt("Reverb", name, "variation or chorale")
        }
        96 => on("Reverb", c.reverb_on),
        _ => String::new(),
    }
}

/// Whether light `led` is lit. `None`: a light the Lite app has no use for (morph, GLOBAL).
pub fn led(c: &ChainUi, led: usize, now_ms: u32) -> Option<bool> {
    let filter = |m| c.delay_filter == m || c.delay_filter == DelayFilterMode::Bp;
    // FLAM is printed between CHOR and VIBE, SPACE between VIBE and ENS: both neighbours light.
    let repeats = |names: &[&str]| names.contains(&DELAY_FX[c.delay_fx.min(5)].label);
    Some(match led {
        142 => c.all_on,
        150 => c.mod1_mst > 0 && c.mod1_has_clock(),
        152 if c.mod1_has_ped() => c.mod1_ped,
        152 => c.mod1_variation,
        153 => c.mod1_on,
        156 => c.mod2_variation,
        157 => c.mod2_on,
        158 => c.amp_on && c.drive > 0.0,
        160 => c.amp_variation,
        161 => c.amp_on,
        163 => c.mst > 0,
        164 => repeats(&["CHOR", "FLAM"]),
        165 => repeats(&["VIBE", "FLAM", "SPACE"]),
        166 => repeats(&["ENS", "SPACE"]),
        167 => c.delay_fx_variation,
        // Blinks with the repeats.
        169 => c.delay_on && c.mst == 0 && now_ms % (c.tempo_ms.max(20.0) as u32) < BLINK_MS,
        170 => c.analog,
        172 => filter(DelayFilterMode::Hp),
        173 => filter(DelayFilterMode::Lp),
        174 => c.ping_pong,
        175 => c.delay_on,
        177 => c.comp_on && c.comp_amount > 0.0,
        178 => c.comp_fast,
        179 => c.comp_on,
        181 => c.rev_tone == Tone::Bright,
        182 => c.rev_tone == Tone::Dark,
        183 => c.rev_alt,
        185 => c.reverb_on,
        _ => return None,
    })
}

/// Whether triangle `n` of the type matrix `group` is lit.
pub fn tri(c: &ChainUi, group: &str, n: usize) -> bool {
    match group {
        "fx-mod1" => place(c.mod1_sel) == n,
        "fx-mod2" => place(c.mod2_sel) == n,
        "fx-amp" => amp(c) == Some(n),
        "fx-rev" => place(c.rev_sel) == n,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(c: &mut ChainUi, button: usize, alt: bool) {
        press(c, button, alt, &mut TapTempo::default(), 0);
    }

    /// Names of the types the button steps through, in the order of their triangles.
    fn types(button: usize, group: &str) -> Vec<String> {
        let mut c = ChainUi::default();
        let mut seen = Vec::new();
        for _ in 0..6 {
            push(&mut c, button, false);
            let lit: Vec<usize> = (0..6).filter(|n| tri(&c, group, *n)).collect();
            assert_eq!(lit.len(), 1, "{group}");
            let tip = tip(&c, button);
            let line = tip.lines().next().unwrap_or_default();
            let name = line.split(": ").nth(1).unwrap_or_default();
            seen.push((lit[0], name.to_string()));
        }
        seen.sort();
        seen.into_iter().map(|x| x.1).collect()
    }

    #[test]
    fn every_type_lights_the_triangle_beside_its_print() {
        for (button, group, want) in [
            (
                83,
                "fx-mod1",
                ["RM", "TREM", "A-PAN", "A-WAH", "WAH", "PUMP"],
            ),
            (
                85,
                "fx-mod2",
                ["CHOR", "FLANG", "PHAS", "VIBE", "ENS", "SPIN"],
            ),
            (87, "fx-amp", AMPS.map(|a| a.1)),
            (
                95,
                "fx-rev",
                ["ROOM", "BOOTH", "SPRING", "STAGE", "HALL", "CATH"],
            ),
        ] {
            assert_eq!(types(button, group), want);
        }
    }

    #[test]
    fn on_buttons_and_their_lights_agree() {
        let pairs = [
            (78, 142),
            (84, 153),
            (86, 157),
            (88, 161),
            (92, 175),
            (93, 179),
            (96, 185),
        ];
        for (button, light) in pairs {
            let mut c = ChainUi::default();
            let before = led(&c, light, 0).expect("light");
            push(&mut c, button, false);
            assert_eq!(led(&c, light, 0), Some(!before), "button {button}");
            assert_eq!(tip(&c, button).ends_with("on"), !before);
        }
    }

    #[test]
    fn second_functions_light_their_own_lamp() {
        let pairs = [
            (83, 152),
            (85, 156),
            (87, 160),
            (89, 167),
            (90, 170),
            (91, 174),
            (95, 183),
        ];
        for (button, light) in pairs {
            let mut c = ChainUi::default();
            push(&mut c, button, true);
            assert_eq!(led(&c, light, 0), Some(true), "button {button}");
        }
    }

    #[test]
    fn delay_effects_and_filters_show_as_printed() {
        let mut c = ChainUi::default();
        let want = [
            ("ENS", [false, false, true]),
            ("VIBE", [false, true, false]),
            ("CHOR", [true, false, false]),
            ("FLAM", [true, true, false]),
            ("SPACE", [false, true, true]),
            ("BYP", [false, false, false]),
        ];
        for (name, lights) in want {
            push(&mut c, 89, false);
            assert_eq!(DELAY_FX[c.delay_fx].label, name);
            assert_eq!([164, 165, 166].map(|l| led(&c, l, 0)), lights.map(Some));
        }
        for lights in [[true, false], [false, true], [true, true], [false, false]] {
            push(&mut c, 91, false);
            assert_eq!([172, 173].map(|l| led(&c, l, 0)), lights.map(Some));
        }
    }

    #[test]
    fn two_taps_set_the_delay_time_and_leave_the_clock() {
        let mut c = ChainUi {
            mst: 5,
            ..ChainUi::default()
        };
        let mut tap = TapTempo::default();
        press(&mut c, 90, false, &mut tap, 1000);
        assert_eq!((c.mst, c.tempo_ms), (5, 375.0));
        press(&mut c, 90, false, &mut tap, 1500);
        assert_eq!((c.mst, c.tempo_ms), (0, 500.0));
    }
}
