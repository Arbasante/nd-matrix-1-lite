//! Buttons and lights of the piano bay, by their numbers in `panel_layout.json`. Which light
//! belongs to which print was read from the plate picture.

use super::PianoBay;
use crate::split::{joined, next_zone, part as zone_name};
use crate::tabs::Hand;
use nord_core::piano::{PianoCategory, PianoTimbre, VelocityTouch};

/// Steps of TIMBRE as printed, from the bottom up. The DYNO ones exist on the electric pianos only
/// (`nord_gui::panel::piano_logic::timbre_steps`).
const TIMBRES: [(PianoTimbre, &str); 6] = [
    (PianoTimbre::Off, "off"),
    (PianoTimbre::Soft, "soft"),
    (PianoTimbre::Mid, "mid"),
    (PianoTimbre::Bright, "bright"),
    (PianoTimbre::Dyno1, "dyno 1"),
    (PianoTimbre::Dyno2, "dyno 2"),
];

/// Type of piano `part` of the channel in the hand.
fn category(hand: &Hand, part: usize) -> Option<PianoCategory> {
    let slot = &hand.slots.slots[*hand.channel];
    slot.pianos[part].as_ref().and_then(|p| p.1)
}

fn timbre_steps(kind: Option<PianoCategory>) -> &'static [(PianoTimbre, &'static str)] {
    match kind {
        Some(PianoCategory::Electric) => &TIMBRES,
        _ => &TIMBRES[..4],
    }
}

/// Only grand and upright pianos have strings that resonate. EMPIRICAL: on 13 pianos of the
/// factory bank (`every_piano_control_works_with_every_piano_of_a_real_bank`, D326) string
/// resonance changed the sound of the 5 grands and uprights and of none of the electric pianos,
/// harpsichord, synth piano and marimba. An unknown type is taken as one with strings.
fn has_strings(kind: Option<PianoCategory>) -> bool {
    matches!(
        kind,
        None | Some(PianoCategory::Grand | PianoCategory::Upright)
    )
}

/// Whether piano `part` sounds when its channel does.
pub fn part_on(hand: &Hand, part: usize) -> bool {
    let channel = *hand.channel;
    match hand.slots.balance(channel, part) {
        Some((_, on)) => on,
        None => part == 0 && !hand.slots.slots[channel].strip.muted(),
    }
}

/// The next type the library has; its first piano goes to the channel.
fn next_type(hand: &mut Hand, part: usize) {
    let now = category(hand, part).map_or(5, PianoCategory::index);
    let items = &hand.sources.items;
    let first = |kind: usize| {
        items
            .iter()
            .find(|i| i.preset.is_none() && i.category.map(PianoCategory::index) == Some(kind))
    };
    if let Some(item) = (1..=6).find_map(|n| first((now + n) % 6)) {
        hand.slots.request(*hand.channel, item);
    }
}

impl PianoBay {
    /// Presses button `index`; `second` is the function below it.
    pub fn press(&mut self, index: usize, second: bool, hand: &mut Hand) {
        let (channel, part) = (*hand.channel, self.part);
        let mut strip = hand.slots.slots[channel].strip;
        let mut v = hand.slots.voicing(channel, part);
        let pedals = &mut hand.sections.pedals;
        match (index, second) {
            (16, false) => strip.mute ^= true,
            (16, true) => strip.solo ^= true,
            (17, true) => pedals.sustain ^= true,
            (18, true) => pedals.stick ^= true,
            (17 | 18, false) => {
                let which = index - 17;
                match hand.slots.balance(channel, which) {
                    Some((at, on)) => {
                        // The first click takes it in the hand, the next one switches it.
                        let on = std::mem::replace(&mut self.part, which) != which || !on;
                        hand.slots.set_balance(channel, which, (at, on), hand.audio);
                    }
                    None => strip.mute ^= which == 0,
                }
            }
            (19, _) => {
                let steps = timbre_steps(category(hand, part));
                let now = steps.iter().position(|t| t.0 == v.timbre);
                v.timbre = steps[now.map_or(0, |n| (n + 1) % steps.len())].0;
            }
            (20 | 21, false) => {
                let by = if index == 21 { 1 } else { -1 };
                v.octave = (v.octave + by).clamp(-2, 2);
            }
            (20 | 21, true) => {
                let split = &mut hand.sections.split;
                if split.ensure_on() {
                    split.piano = crate::synth::ALL_ZONES;
                }
                split.piano = next_zone(split.piano, index == 21, split.active());
            }
            (22, true) => v.pedal_noise ^= true,
            (22, false) => {
                (v.soft_release, v.string_res) = match (v.soft_release, v.string_res) {
                    (false, false) => (true, false),
                    (true, false) => (false, true),
                    (false, true) => (true, true),
                    (true, true) => (false, false),
                };
            }
            (23, _) => v.unison = (v.unison + 1) % 4,
            (24, _) => {
                v.touch = match v.touch {
                    VelocityTouch::Heavy => VelocityTouch::Medium,
                    VelocityTouch::Medium => VelocityTouch::Light,
                    VelocityTouch::Light => VelocityTouch::Heavy,
                }
            }
            (25, _) => v.dyn_comp = (v.dyn_comp + 1) % 4,
            (26, false) => return next_type(hand, part),
            (26, true) => hand.sources.show_pianos = true,
            _ => {}
        }
        hand.slots.set_strip(channel, strip, hand.audio);
        if (19..=25).contains(&index) {
            hand.slots.set_voicing(channel, part, v, hand.audio);
        }
    }
}

/// What a button does, and what it does with Shift or the right mouse button.
pub fn tip(hand: &Hand, part: usize, index: usize) -> String {
    let on = |x: bool| if x { "on" } else { "off" };
    let amount = |name: &str, n: u8| match n {
        0 => format!("{name}: off"),
        n => format!("{name}: {n}"),
    };
    let channel = *hand.channel;
    let strip = hand.slots.slots[channel].strip;
    let v = hand.slots.voicing(channel, part);
    let (pedals, split) = (hand.sections.pedals, &hand.sections.split);
    let layer = |n: usize, name| match hand.slots.balance(channel, n) {
        Some(_) => format!("Piano {name}: click to edit it, again to switch it"),
        None if n == 0 => format!("The piano of the channel: {}", on(!strip.muted())),
        None => "Piano B: only layered sounds have a second piano".to_string(),
    };
    let first = match index {
        16 => format!("Channel {}: {}", channel + 1, on(!strip.muted())),
        17 => layer(0, "A"),
        18 => layer(1, "B"),
        19 => {
            let name = TIMBRES.iter().find(|t| t.0 == v.timbre);
            format!("Timbre: {}", name.map_or("off", |t| t.1))
        }
        20 | 21 => format!("Octave: {:+}", v.octave),
        22 => {
            let (soft, strings) = (on(v.soft_release), on(v.string_res));
            let note = if has_strings(category(hand, part)) {
                ""
            } else {
                " (heard on grand and upright pianos only)"
            };
            format!("Soft release {soft}, string resonance {strings}{note}")
        }
        23 => amount("Unison", v.unison),
        24 => match v.touch {
            VelocityTouch::Heavy => "Keyboard touch: heavy".into(),
            VelocityTouch::Medium => "Keyboard touch: medium".into(),
            VelocityTouch::Light => "Keyboard touch: light".into(),
        },
        25 => amount("Dynamic compression", v.dyn_comp),
        _ => "The next type of piano".into(),
    };
    let second = match index {
        16 => format!("solo, only this channel sounds ({})", on(strip.solo)),
        17 => format!("sustain pedal for all pianos ({})", on(pedals.sustain)),
        18 => format!("pitch stick for all pianos ({})", on(pedals.stick)),
        20 | 21 => {
            let zone = zone_name(split.piano, split.active()).to_lowercase();
            format!("part of the split keyboard for all pianos ({zone})")
        }
        22 => format!("pedal noise ({})", on(v.pedal_noise)),
        26 => "the list".into(),
        _ => return first,
    };
    format!("{first}\nRight click or Shift + click: {second}")
}

/// Whether light `index` is lit.
pub fn led(hand: &Hand, part: usize, index: usize) -> bool {
    let strip = hand.slots.slots[*hand.channel].strip;
    let v = hand.slots.voicing(*hand.channel, part);
    let (pedals, split) = (hand.sections.pedals, &hand.sections.split);
    let timbre = |all: &[PianoTimbre]| all.contains(&v.timbre);
    match index {
        // The effects bay edits the pianos while this tab is open.
        26 => true,
        27 => !strip.muted(),
        29 => part_on(hand, 0),
        32 => part_on(hand, 1),
        30 => pedals.sustain,
        33 => pedals.stick,
        // DYNO is printed between two lights: both are lit.
        34 => timbre(&[PianoTimbre::Bright, PianoTimbre::Dyno1]),
        35 => timbre(&[PianoTimbre::Mid, PianoTimbre::Dyno1, PianoTimbre::Dyno2]),
        36 => timbre(&[PianoTimbre::Soft, PianoTimbre::Dyno2]),
        37..=40 => joined(split.piano, split.active()) & (1 << (index - 37)) != 0,
        41 => v.soft_release,
        42 => v.string_res,
        43 => v.pedal_noise,
        // Two lights for three steps: both are the third.
        44 => v.unison & 2 != 0,
        45 => v.unison & 1 != 0,
        46 => v.touch != VelocityTouch::Heavy,
        47 => v.touch != VelocityTouch::Medium,
        48 => v.dyn_comp & 2 != 0,
        49 => v.dyn_comp & 1 != 0,
        // Aux KB: one keyboard is all there is here.
        _ => false,
    }
}

/// Place of the type of piano `part` in the light matrix, printed `ELECTRIC UPRIGHT GRAND` on the
/// left and `CLAV DIGITAL MISC` on the right.
pub fn type_light(hand: &Hand, part: usize) -> Option<usize> {
    let kind = category(hand, part)?.index();
    [2, 1, 0, 3, 4, 5].get(kind).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_electric_pianos_have_the_dyno_timbres() {
        assert_eq!(timbre_steps(Some(PianoCategory::Electric)).len(), 6);
        let grand = timbre_steps(Some(PianoCategory::Grand));
        assert_eq!(grand.last().map(|t| t.1), Some("bright"));
    }

    #[test]
    fn only_grands_and_uprights_have_strings_that_resonate() {
        assert!(has_strings(Some(PianoCategory::Grand)) && has_strings(None));
        assert!(!has_strings(Some(PianoCategory::Electric)));
    }
}
