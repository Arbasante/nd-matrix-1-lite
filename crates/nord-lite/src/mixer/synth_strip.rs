//! What the channel that holds the synth has besides a piano channel (D324): the GAIN knob beside
//! the pan, the synth's name, its level on the meter and its three effects chains on FX.

use super::column::{Column, PAN, STRIP_W};
use super::widgets::{knob, Canvas};
use crate::effects::focus;
use crate::patches::PatchKind;
use crate::slots::Slot;
use crate::synth::SynthState;
use crate::tabs::Hand;
use nord_gui::style::OLED_FG;

/// `x` of the pan knob in a column: in the middle, or on the left beside the GAIN knob.
pub fn pan_x(synth: bool) -> f32 {
    if synth {
        STRIP_W * 0.5 - PAN.1 - 2.0
    } else {
        (STRIP_W - PAN.1) * 0.5 + 2.0
    }
}

/// `x` of the GAIN knob of the synth channel.
pub fn gain_x() -> f32 {
    STRIP_W * 0.5 + 2.0
}

/// The GAIN knob (D318), on the right of the pan.
pub fn gain_knob(ui: &egui::Ui, c: &Canvas, col: &Column, hand: &mut Hand) {
    let synth = &mut hand.sections.synth;
    let r = col.rect(gain_x(), PAN, PAN.1);
    let mut at = synth.state.gain;
    let db = at * crate::synth::GAIN_DB;
    let tip =
        format!("Synth gain: {db:+.1} dB, after the faders of its layers\nDouble click: 0 dB");
    knob(ui, c, r, col.id("gain"), &mut at).on_hover_text(tip);
    if at != synth.state.gain {
        let before = synth.state.clone();
        synth.state.gain = at;
        synth.send_changes(&before, hand.audio);
    }
}

/// Name of the channel: the synth's sound, with the channel's piano when it has one of its own.
pub fn name(state: &SynthState, slot: &Slot) -> String {
    let synth = state.patch.as_ref().map_or("Synth", |p| p.title.as_str());
    let program = state
        .patch
        .as_ref()
        .is_some_and(|p| p.kind == PatchKind::Program);
    match slot.current() {
        Some(piano) if !program => format!("{synth} + {}", piano.title),
        _ => synth.to_string(),
    }
}

/// Text and colour of the name plate of the synth channel, and its hint.
pub fn plate_text(state: &SynthState, slot: &Slot) -> (String, egui::Color32, String) {
    let text = name(state, slot);
    let tip = format!(
        "{text}\nThis channel plays the synth: the SYNTH tab edits it\n\
         Click to choose another sound or program for this channel"
    );
    (text, OLED_FG, tip)
}

/// Level of the synth channel: the louder of its piano and its synth.
pub fn peak(hand: &Hand, channel: usize) -> f32 {
    let peaks = crate::signal::peaks(hand.audio);
    let synth = crate::signal::loudest(&peaks, crate::signal::SYNTH);
    hand.slots.rack.peak(channel).max(synth)
}

/// The FX button of the channel switches the synth's effects with it.
pub fn set_fx(hand: &mut Hand, on: bool) {
    for n in focus::SYNTH {
        let mut chain = hand.effects.chains[n].clone();
        if chain.all_on != on {
            chain.all_on = on;
            hand.effects.set(n, chain, hand.audio);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patches::PatchItem;

    #[test]
    fn the_synth_channel_is_named_after_its_sound_and_its_own_piano() {
        let mut state = SynthState::default();
        let slot = Slot::default();
        assert_eq!(name(&state, &slot), "Synth");
        let at = crate::npno_file::NpnoLocation {
            path: "Pad.ns4y".into(),
            offset: 0,
            len: 1,
        };
        state.patch = PatchItem::new("Pad.ns4y", at);
        assert_eq!(name(&state, &slot), "Pad");
        let (text, _, tip) = plate_text(&state, &slot);
        assert!(text == "Pad" && tip.contains("SYNTH tab"));
        assert!(pan_x(true) + PAN.1 <= gain_x() && gain_x() + PAN.1 <= STRIP_W);
        assert!(pan_x(false) > pan_x(true));
    }
}
