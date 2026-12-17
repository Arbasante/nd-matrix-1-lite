//! Buttons and lights of the organ bay and of the rotary speaker, by their numbers in
//! `panel_layout.json`. Which light belongs to which print was read from the plate picture.

use super::{Organ, OrganState, LAYERS, MODELS};
use crate::split;
use nord_core::organ::RotarySpeed;
use nord_gui::panel::kb_zone;

/// Vibrato types in the order of the button, and the place of each in the light matrix.
/// VERIFIED: the stored order `V1, C1, V2, C2, V3, C3` (`OrganPresetDecoded::scanner_mode`); the
/// matrix is printed `C2 V3 C3` over `V2 C1 V1`.
const VIBRATO: [(&str, usize); 6] = [
    ("V1", 5),
    ("C1", 4),
    ("V2", 3),
    ("C2", 0),
    ("V3", 1),
    ("C3", 2),
];

fn vibrato(s: &OrganState) -> usize {
    usize::from(s.sound.vibrato_type).min(5)
}

impl Organ {
    /// Presses button `index`; `second` is the function below it.
    pub fn press(&mut self, index: usize, second: bool) {
        let f = self.state.focus.min(LAYERS - 1);
        let s = &mut self.state;
        match (index, second) {
            (0, false) => s.sound.rotary_enabled ^= true,
            (0, true) => s.close_mic ^= true,
            (1, false) => s.stop ^= true,
            (1, true) => s.wide ^= true,
            (2, _) => {
                s.sound.rotary_speed = match s.sound.rotary_speed {
                    RotarySpeed::Fast => RotarySpeed::Slow,
                    _ => RotarySpeed::Fast,
                }
            }
            (3, false) => {
                s.on ^= true;
                self.solo &= s.on;
            }
            (3, true) => {
                s.on = true;
                self.solo ^= true;
            }
            (4, true) => s.sustain[f] ^= true,
            (5, true) => s.stick[f] ^= true,
            (4 | 5, false) => {
                let i = index - 4;
                if s.focus == i {
                    *s.layer_mut(i).on ^= true;
                } else {
                    s.focus = i;
                    *s.layer_mut(i).on = true;
                }
            }
            (6, false) => s.live ^= true,
            (6, true) => (s.sound.drawbars_a, s.sound.drawbars_b) = (s.live_bars, s.live_bars),
            (7 | 8, false) => {
                let step = if index == 8 { 1 } else { -1 };
                let octave = s.layer_mut(f).octave;
                *octave = (*octave + step).clamp(-2, 2);
            }
            (7 | 8, true) => {
                let points = if self.points.contains(&true) {
                    self.points
                } else {
                    self.wants_split = true;
                    split::MIDDLE_ONLY
                };
                let s = &mut self.state;
                s.zones[f] = split::next_zone(s.zones[f], index == 8, points);
            }
            (9, _) => {
                let (model, bass, _) = MODELS[(s.model() + 1) % MODELS.len()];
                let d = &mut s.sound;
                (d.model, d.model_b) = (model, model);
                (d.b3_bass_a, d.b3_bass_b) = (bass, bass);
            }
            (10, _) => s.sound.vibrato_type = ((vibrato(s) + 1) % 6) as u8,
            (11, _) => *s.layer_mut(f).vibrato ^= true,
            (12, true) => s.poly ^= true,
            (12, false) => *s.layer_mut(f).percussion[1] ^= true,
            (13, _) => *s.layer_mut(f).percussion[2] ^= true,
            (14, _) => *s.layer_mut(f).percussion[3] ^= true,
            (15, _) => *s.layer_mut(f).percussion[0] ^= true,
            _ => {}
        }
    }
}

/// What a button does, and what it does with Shift or the right mouse button.
pub fn tip(s: &OrganState, index: usize) -> String {
    let on = |x: bool| if x { "on" } else { "off" };
    let [perc, soft, fast, third] = s.percussion(s.focus);
    let layer = |n| format!("Layer {n}: click to edit it, again to switch it");
    let (first, second) = match index {
        0 => (
            format!(
                "Organ through the rotary speaker: {}",
                on(s.sound.rotary_enabled)
            ),
            format!("close microphones ({})", on(s.close_mic)),
        ),
        1 => (
            format!("Slow means stop: {}", on(s.stop)),
            format!(
                "distance of the microphones ({})",
                if s.wide { "wide" } else { "narrow" }
            ),
        ),
        2 => {
            let speed = match (s.sound.rotary_speed, s.stop) {
                (RotarySpeed::Fast, _) => "fast",
                (_, true) | (RotarySpeed::Stop, _) => "stop",
                _ => "slow",
            };
            (format!("Rotary speaker: {speed}"), String::new())
        }
        3 => (
            format!("Organ: {}", on(s.on)),
            "solo, only the organ sounds".into(),
        ),
        4 => (layer("A"), "sustain pedal on or off".into()),
        5 => (layer("B"), "pitch stick on or off".into()),
        6 => {
            let now = if s.live {
                "as they stand"
            } else {
                "of the preset"
            };
            (
                format!("Drawbars: {now}"),
                "copy the live drawbars into the preset".into(),
            )
        }
        7 | 8 => (
            format!("Octave: {:+}", s.octave(s.focus)),
            "keyboard zone of the layer".into(),
        ),
        9 => (
            format!("Organ model: {}", MODELS[s.model()].2),
            String::new(),
        ),
        10 => (format!("Vibrato: {}", VIBRATO[vibrato(s)].0), String::new()),
        11 => (
            format!("Vibrato: {}", on(s.vibrato(s.focus))),
            String::new(),
        ),
        12 => (
            format!(
                "Percussion volume: {}",
                if soft { "soft" } else { "normal" }
            ),
            format!("percussion on every note ({})", on(s.poly)),
        ),
        13 => (
            format!("Percussion decay: {}", if fast { "fast" } else { "slow" }),
            String::new(),
        ),
        14 => (
            format!(
                "Percussion harmonic: {}",
                if third { "third" } else { "second" }
            ),
            String::new(),
        ),
        15 => (format!("Percussion: {}", on(perc)), String::new()),
        _ => return String::new(),
    };
    if second.is_empty() {
        first
    } else {
        format!("{first}\nRight click or Shift + click: {second}")
    }
}

/// Whether light `led` is lit. `points`: the split points in force, without one the zones mean
/// nothing. `focus`: the effects bay edits the organ. `None`: a light without a use here.
pub fn led(s: &OrganState, led: usize, points: [bool; 3], focus: bool) -> Option<bool> {
    let f = s.focus.min(LAYERS - 1);
    let [perc, soft, fast, third] = s.percussion(f);
    let runs = s.sound.rotary_speed == RotarySpeed::Fast;
    Some(match led {
        0 => true,
        1 => s.sound.rotary_enabled,
        2 => s.close_mic,
        3 => s.stop,
        4 => !runs && !s.stop && s.sound.rotary_speed != RotarySpeed::Stop,
        5 => runs,
        7 => focus,
        8 => s.on,
        10 => s.enabled(0),
        11 => s.sustain[f],
        13 => s.enabled(1),
        14 => s.stick[f],
        15 => !s.live,
        16..=19 => {
            let zones = kb_zone::lits_of(split::joined(s.zones[f], points));
            kb_zone::shown(zones, points.contains(&true))[led - 16]
        }
        20 => s.vibrato(f),
        21 => soft,
        22 => fast,
        23 => third,
        24 => s.poly,
        25 => perc,
        _ => return None,
    })
}

/// Whether triangle `n` of the light matrix `group` is lit.
pub fn tri(s: &OrganState, group: &str, n: usize) -> bool {
    match group {
        "org-model" => s.model() == n,
        "org-vib" => VIBRATO[vibrato(s)].1 == n,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_button_walks_the_printed_list() {
        let mut o = Organ::default();
        let start = o.state.model();
        for n in 1..=MODELS.len() {
            o.press(9, false);
            assert_eq!(o.state.model(), (start + n) % MODELS.len());
            assert!(tri(&o.state, "org-model", o.state.model()));
        }
    }

    #[test]
    fn the_vibrato_button_lights_each_triangle_once() {
        let mut o = Organ::default();
        let mut seen = Vec::new();
        for _ in 0..6 {
            o.press(10, false);
            let lit: Vec<usize> = (0..6).filter(|n| tri(&o.state, "org-vib", *n)).collect();
            assert_eq!(lit.len(), 1);
            seen.extend(lit);
        }
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn every_button_changes_something_and_tells_it() {
        for index in 0..=15 {
            let mut o = Organ::default();
            (o.state.live_bars[4], o.points) = (5, [true; 3]);
            let before = o.state.clone();
            o.press(index, false);
            assert_ne!(o.state, before, "{index}");
            assert!(!tip(&o.state, index).is_empty());
            let two = tip(&o.state, index).contains("Right click");
            let mut o = Organ::default();
            (o.state.live_bars[4], o.points) = (5, [true; 3]);
            o.press(index, true);
            let lowest = index == 7;
            assert!(
                !two || lowest || o.state != before || o.solo,
                "{index} second"
            );
        }
        assert!(tip(&OrganState::default(), 40).is_empty());
    }

    #[test]
    fn solo_ends_with_the_section() {
        let mut o = Organ::default();
        o.press(3, true);
        assert!(o.state.on && o.solo);
        o.press(3, false);
        assert!(!o.state.on && !o.solo);
    }
}
