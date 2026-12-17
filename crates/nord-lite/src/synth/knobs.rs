//! The ten knobs of the synth bay. They turn in the 128 steps of the hardware and set the decoded
//! layer; the shared panel sends some of them in other units.

use super::show::{clock_step, lfo_raw, nearest};
use nord_core::cbin::{MorphDeltas, SynthLayerDecoded, FILTER_CUTOFF_HZ_TABLE, LFO_RATE_HZ_TABLE};
use nord_core::synth::arp_rate::arp_bpm_from_raw;
use nord_gui::audio::SynthGroup;
use nord_gui::panel::ui_state::{Knob, DIVISIONS};

/// Place of a knob in the list of the panel picture, see [`knob`].
pub const FIRST: usize = 7;
/// VERIFIED: the order of `panel_layout.json`, checked by eye against the print of the plate
/// picture (`nd-matrix-1-lite --screenshot`).
const ORDER: [Knob; 10] = [
    Knob::ArpRate,
    Knob::ArpRange,
    Knob::Glide,
    Knob::LfoModAmt,
    Knob::LfoRate,
    Knob::OscCtrl,
    Knob::OscEnvAmt,
    Knob::FilterEnvAmt,
    Knob::FilterFreq,
    Knob::FilterRes,
];

pub fn knob(index: usize) -> Option<Knob> {
    ORDER.get(index.checked_sub(FIRST)?).copied()
}

/// The settings group a knob belongs to.
pub fn group(k: Knob) -> Option<SynthGroup> {
    match k {
        Knob::ArpRate | Knob::ArpRange => Some(SynthGroup::Arp),
        Knob::LfoRate | Knob::LfoModAmt => Some(SynthGroup::Lfo),
        Knob::FilterFreq | Knob::FilterRes | Knob::FilterEnvAmt => Some(SynthGroup::Filter),
        Knob::OscCtrl | Knob::OscEnvAmt | Knob::Glide => None,
    }
}

fn cutoff_raw(dec: &SynthLayerDecoded) -> u8 {
    match dec.raw.map(|r| r.cutoff_idx.min(127)) {
        Some(i) if FILTER_CUTOFF_HZ_TABLE[usize::from(i)] == dec.filter_cutoff_hz => i,
        _ => nearest(&FILTER_CUTOFF_HZ_TABLE, dec.filter_cutoff_hz) as u8,
    }
}

/// Place of `k`, `0..=1`.
pub fn place(dec: &SynthLayerDecoded, k: Knob) -> f32 {
    let of127 = |raw: u8| f32::from(raw) / 127.0;
    let at = match k {
        Knob::OscCtrl => dec.detune / 10.0,
        Knob::OscEnvAmt => (dec.osc_env_amount + 1.0) / 2.0,
        Knob::FilterFreq => of127(cutoff_raw(dec)),
        Knob::FilterRes => dec.filter_resonance,
        Knob::FilterEnvAmt => dec.filter_env_amount,
        Knob::LfoRate => of127(lfo_raw(dec)),
        Knob::LfoModAmt => dec.lfo_amount,
        Knob::Glide => dec.glide / 10.0,
        Knob::ArpRate => of127(dec.packed_arp_rate() as u8),
        Knob::ArpRange => of127(dec.arp.range),
    };
    at.clamp(0.0, 1.0)
}

pub fn set(dec: &mut SynthLayerDecoded, k: Knob, at: f32) {
    let raw = (at.clamp(0.0, 1.0) * 127.0).round() as u8;
    let at = f32::from(raw) / 127.0;
    match k {
        Knob::OscCtrl => dec.detune = at * 10.0,
        // The middle is exactly zero.
        Knob::OscEnvAmt => dec.osc_env_amount = ((at * 2.0 - 1.0) * 60.0).round() / 60.0,
        Knob::FilterFreq => {
            let lfo = lfo_raw(dec);
            let kept = dec.raw.get_or_insert_with(Default::default);
            (kept.cutoff_idx, kept.lfo_rate_idx) = (raw, lfo);
            dec.filter_cutoff_hz = FILTER_CUTOFF_HZ_TABLE[usize::from(raw)];
        }
        Knob::FilterRes => dec.filter_resonance = at,
        Knob::FilterEnvAmt => dec.filter_env_amount = at,
        Knob::LfoRate => {
            let cutoff = cutoff_raw(dec);
            let kept = dec.raw.get_or_insert_with(Default::default);
            (kept.cutoff_idx, kept.lfo_rate_idx) = (cutoff, raw);
            dec.lfo_rate_hz = LFO_RATE_HZ_TABLE[usize::from(raw)];
        }
        Knob::LfoModAmt => dec.lfo_amount = at,
        Knob::Glide => dec.glide = at * 10.0,
        Knob::ArpRate => {
            dec.arp_rate_raw = raw;
            dec.arp_bpm = arp_bpm_from_raw(u32::from(raw));
        }
        Knob::ArpRange => dec.arp.range = raw,
    }
}

fn hertz(hz: f32) -> String {
    match hz {
        h if h >= 1000.0 => format!("{:.1} kHz", h / 1000.0),
        h if h >= 10.0 => format!("{h:.0} Hz"),
        h => format!("{h:.2} Hz"),
    }
}

/// What the knob is set to, for its hint.
pub fn text(dec: &SynthLayerDecoded, k: Knob) -> String {
    let of10 = |x: f32| format!("{:.1}", x * 10.0);
    let step = |raw: u8| DIVISIONS[usize::from(clock_step(raw))].to_string();
    match k {
        Knob::OscCtrl => format!("Osc ctrl: {:.1}", dec.detune),
        Knob::OscEnvAmt => format!("Osc envelope amount: {:+.1}", dec.osc_env_amount * 10.0),
        Knob::FilterFreq => format!("Filter frequency: {}", hertz(dec.filter_cutoff_hz)),
        Knob::FilterRes => format!("Filter resonance: {}", of10(dec.filter_resonance)),
        Knob::FilterEnvAmt => format!("Filter envelope amount: {}", of10(dec.filter_env_amount)),
        Knob::LfoRate if dec.lfo_mst_clk => format!("LFO rate: {}", step(lfo_raw(dec))),
        Knob::LfoRate => format!("LFO rate: {}", hertz(dec.lfo_rate_hz)),
        Knob::LfoModAmt => format!("LFO amount: {}", of10(dec.lfo_amount)),
        Knob::Glide => format!("Glide: {:.1}", dec.glide),
        Knob::ArpRate if dec.arp.mst_clk => {
            format!("Arpeggiator rate: {}", step(dec.packed_arp_rate() as u8))
        }
        Knob::ArpRate => format!("Arpeggiator rate: {:.0} BPM", dec.arp_bpm),
        Knob::ArpRange if dec.arp.mode == 2 => {
            format!("Gate envelope: {}", of10(dec.arp.gate_env()))
        }
        Knob::ArpRange => {
            let octaves = 1.0 + f32::from(dec.arp.range_thirds()) / 3.0;
            format!("Arpeggiator range: {octaves:.1} octaves")
        }
    }
}

/// Whether the modulation wheel or a pedal moves the knob (the light beside its name).
pub fn is_morphed(dec: &SynthLayerDecoded, k: Knob) -> bool {
    let m: Option<&MorphDeltas> = match k {
        Knob::OscCtrl => Some(&dec.osc_ctrl_morph),
        Knob::OscEnvAmt => Some(&dec.osc_env_amount_morph),
        Knob::FilterFreq => Some(&dec.filter_cutoff_morph),
        Knob::FilterRes => Some(&dec.filter_resonance_morph),
        Knob::FilterEnvAmt => Some(&dec.filter_env_amount_morph),
        Knob::LfoRate => Some(&dec.lfo_rate_morph),
        Knob::LfoModAmt => Some(&dec.lfo_amount_morph),
        Knob::Glide | Knob::ArpRate | Knob::ArpRange => None,
    };
    m.is_some_and(|m| *m != MorphDeltas::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_keeps_each_of_its_steps() {
        for k in Knob::ALL {
            for raw in 0..=127u8 {
                let mut dec = SynthLayerDecoded::default();
                let at = f32::from(raw) / 127.0;
                set(&mut dec, k, at);
                let back = place(&dec, k);
                // The bipolar knob has 121 steps, the arpeggiator shows some tempos twice.
                assert!((back - at).abs() < 0.009, "{k:?} {raw}: {back}");
                assert!(!text(&dec, k).is_empty());
            }
        }
    }

    #[test]
    fn a_knob_leaves_the_others_alone() {
        for k in Knob::ALL {
            let mut dec = SynthLayerDecoded::default();
            let before = Knob::ALL.map(|o| place(&dec, o));
            set(&mut dec, k, 1.0);
            for (o, was) in Knob::ALL.into_iter().zip(before) {
                assert!(o == k || place(&dec, o) == was, "{k:?} moved {o:?}");
            }
        }
    }

    #[test]
    fn the_list_of_the_picture_holds_every_knob_once() {
        let all: Vec<Knob> = (0..40).filter_map(knob).collect();
        assert_eq!(all.len(), 10);
        assert!(Knob::ALL.iter().all(|k| all.contains(k)));
        assert_eq!(group(Knob::FilterRes), Some(SynthGroup::Filter));
    }

    #[test]
    fn rates_read_as_note_values_on_the_clock() {
        let mut dec = SynthLayerDecoded {
            lfo_mst_clk: true,
            ..Default::default()
        };
        set(&mut dec, Knob::LfoRate, 0.0);
        assert_eq!(text(&dec, Knob::LfoRate), "LFO rate: 1/2");
        assert!(!is_morphed(&dec, Knob::FilterFreq));
        dec.filter_cutoff_morph.wheel = 0.5;
        assert!(is_morphed(&dec, Knob::FilterFreq));
    }
}
