//! Buttons and lights of the synth bay, by their numbers in `panel_layout.json`. Which light
//! belongs to which print was read from the plate picture.

use super::{knobs, SynthState};
use crate::split;
use nord_gui::panel::kb_zone;
use nord_gui::panel::ui_state::{Btn, Knob, SynthPage, SynthUi};

pub const ON: usize = 54;
pub const FILTER_ON: usize = 75;

/// The shared function behind a button. The layers and the filter switch have none.
pub fn button(index: usize) -> Option<Btn> {
    Some(match index {
        54 => Btn::On,
        58 => Btn::KbHold,
        59 => Btn::ArpRun,
        60 => Btn::OctaveDown,
        61 => Btn::OctaveUp,
        62 => Btn::Mode,
        63 => Btn::Waveform,
        64 => Btn::ArpMode,
        65 => Btn::ArpMenu,
        66 => Btn::VoiceMode,
        67 => Btn::VibratoSel,
        68 => Btn::VibratoMenu,
        69 => Btn::LfoWaveform,
        70 => Btn::LfoDest,
        71 => Btn::PitchSmp,
        72 => Btn::OscEnvelope,
        73 => Btn::FilterType,
        74 => Btn::FilterEnvelope,
        76 => Btn::AmpEnvelope,
        77 => Btn::Unison,
        _ => return None,
    })
}

/// What a button does, and what it does with Shift or the right mouse button.
pub fn tip(s: &SynthState, ui: &SynthUi, index: usize) -> String {
    let on = |x: bool| if x { "on" } else { "off" };
    let l = ui.layer();
    let dec = s.layer(s.focus);
    let pick = |names: &[&'static str], n: u8| names[usize::from(n) % names.len()];
    let (first, second) = match index {
        ON => (
            format!("Synth: {}", on(s.on)),
            "solo, only the synth sounds",
        ),
        55 => (
            "Layer A: click to edit it, again to switch it".into(),
            "sustain pedal on or off",
        ),
        56 => (
            "Layer B: click to edit it, again to switch it".into(),
            "pitch stick on or off; Shift + wheel: its range",
        ),
        57 => ("Layer C: click to edit it, again to switch it".into(), ""),
        58 => (
            format!("Keyboard hold: {}", on(s.hold)),
            "exclude this layer",
        ),
        59 => (
            format!("Arpeggiator: {}", on(l.arp_run)),
            "start again with each new chord",
        ),
        60 | 61 => (
            format!("Octave: {:+}", dec.octave),
            "keyboard zone of the layer",
        ),
        62 => (
            format!(
                "Oscillator: {}",
                if l.sample_mode { "samples" } else { "analog" }
            ),
            "",
        ),
        63 => (
            "Waveform on the display".into(),
            "start the sound over, keep the wave",
        ),
        64 => (
            format!(
                "Arpeggiator mode: {}",
                pick(&["arpeggio", "chords", "gate"], l.arp_kind)
            ),
            "pattern on or off",
        ),
        65 => (
            "Arpeggiator menu on the display".into(),
            "same settings for all layers",
        ),
        66 => (
            format!("Voices: {}", pick(&["poly", "mono", "legato"], l.voice)),
            "which note wins: last, low, high",
        ),
        67 => (
            format!(
                "Vibrato: {}",
                pick(
                    &["off", "on", "delayed", "wheel", "aftertouch", "pedal"],
                    l.vib_mode
                )
            ),
            "",
        ),
        68 => ("Vibrato menu on the display".into(), ""),
        69 => ("LFO wave on the display".into(), "same LFO for all layers"),
        70 => (
            format!(
                "LFO moves: {}",
                pick(&["filter", "pitch", "osc ctrl", "nothing"], l.lfo_dest)
            ),
            "",
        ),
        71 => ("Pitch on the display".into(), "envelope moves the pitch"),
        72 => (
            "Oscillator envelope on the display".into(),
            "envelope follows the velocity",
        ),
        73 => (
            "Filter type on the display".into(),
            "same filter for all layers",
        ),
        74 => (
            "Filter envelope on the display".into(),
            "envelope follows the velocity",
        ),
        FILTER_ON => (format!("Filter: {}", on(dec.filter_on)), ""),
        76 => (
            "Volume envelope on the display".into(),
            "how much the velocity does",
        ),
        77 => (format!("Unison: {}", l.unison), ""),
        _ => return String::new(),
    };
    if second.is_empty() {
        first
    } else {
        format!("{first}\nRight click or Shift + click: {second}")
    }
}

/// Whether light `led` is lit. `None`: a light the Lite app has no use for (aux keyboard).
/// `points`: the split points in force, without one the zones mean nothing.
pub fn led(s: &SynthState, ui: &SynthUi, led: usize, points: [bool; 3]) -> Option<bool> {
    let (l, dec) = (ui.layer(), s.layer(s.focus));
    let page = |p: SynthPage| ui.page == p;
    let morph = |k: Knob| knobs::is_morphed(dec, k);
    Some(match led {
        79 => s.on,
        81 => s.layer(0).enabled,
        84 => s.layer(1).enabled,
        87 => s.layer(2).enabled,
        82 => s.sustain,
        85 => s.stick,
        88 => s.hold,
        89 => l.kb_hold_exclude,
        90 => l.arp_run,
        91 => l.kb_sync,
        92..=95 => {
            let zones = kb_zone::lits_of(split::joined(s.more[s.focus].zone, points));
            kb_zone::shown(zones, points.contains(&true))[led - 92]
        }
        96 => l.sample_mode,
        97 => !l.sample_mode,
        // KEEP EDITS: another sample never changes the rest of the sound here.
        99 => l.sample_mode,
        101 => l.arp_sync,
        // Both lights: GATE.
        102 => l.arp_kind != 0,
        103 => l.arp_kind != 1,
        105 => matches!(ui.page, SynthPage::Arp(_)),
        106 => ui.group_arp.is_active(),
        107 => l.voice == 1,
        108 => l.voice == 2,
        109 => l.priority == 1,
        110 => l.priority == 2,
        // A.T. is printed between WHL and DLY, PED between DLY and ON.
        112 => matches!(l.vib_mode, 3 | 4),
        113 => matches!(l.vib_mode, 2 | 4 | 5),
        114 => matches!(l.vib_mode, 1 | 5),
        115 => page(SynthPage::Vibrato),
        116 => page(SynthPage::LfoWave),
        117 => ui.group_lfo.is_active(),
        118 => morph(Knob::LfoModAmt),
        119 => morph(Knob::LfoRate),
        120 => l.lfo_sync,
        // FILTER is printed between OSC PITCH and OSC CTRL.
        121 => matches!(l.lfo_dest, 0 | 1),
        122 => matches!(l.lfo_dest, 0 | 2),
        123 => page(SynthPage::PitchSmp),
        124 => l.env_to_pitch,
        125 => page(SynthPage::EnvOsc),
        126 => l.osc_vel,
        127 => morph(Knob::OscCtrl),
        128 => morph(Knob::OscEnvAmt),
        129 => page(SynthPage::FilterType),
        130 => ui.group_filter.is_active(),
        131 => page(SynthPage::EnvFilter),
        132 => l.filter_vel,
        133 => morph(Knob::FilterEnvAmt),
        134 => morph(Knob::FilterFreq),
        135 => morph(Knob::FilterRes),
        136 => dec.filter_on,
        137 => page(SynthPage::EnvAmp),
        138 => matches!(l.amp_vel, 1 | 3),
        139 => matches!(l.amp_vel, 2 | 3),
        140 => matches!(l.unison, 2 | 3),
        141 => matches!(l.unison, 1 | 3),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_has_a_hint_and_one_function() {
        let (s, ui) = (SynthState::default(), SynthUi::new());
        let mut seen: Vec<Btn> = (ON..=77).filter_map(button).collect();
        assert_eq!(seen.len(), Btn::ALL.len());
        seen.dedup();
        assert_eq!(seen.len(), Btn::ALL.len());
        for index in ON..=77 {
            assert!(!tip(&s, &ui, index).is_empty(), "{index}");
            let special = (55..=57).contains(&index) || index == FILTER_ON;
            assert_eq!(button(index).is_none(), special, "{index}");
        }
    }

    #[test]
    fn zones_only_light_on_a_split_keyboard() {
        let (mut s, ui) = (SynthState::default(), SynthUi::new());
        s.more[0].zone = 0b0011;
        let lit = |p| (92..=95).map(|n| led(&s, &ui, n, p)).collect::<Vec<_>>();
        assert_eq!(lit([false; 3]), [Some(false); 4]);
        assert_eq!(
            lit([true; 3]),
            [Some(true), Some(true), Some(false), Some(false)]
        );
        assert_eq!(led(&s, &ui, 80, [true; 3]), None);
    }
}
