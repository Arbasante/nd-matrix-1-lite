//! Piano presets (`.ns4n`, D313): up to two pianos that play together, with their settings and
//! their effects. A preset names its pianos by a hash of the file name; the library resolves them.

use crate::npno_file::NpnoLocation;
use crate::preset_fx::chain_of;
use crate::strip::Strip;
use nord_core::cbin::{nord_name_hash_matches, CbinFile, PianoLayerDecoded, PianoPresetDecoded};
use nord_core::engine::RACK_PARTS;
use nord_core::piano::downstream::layer_gain;
use nord_gui::panel::ui_state::fx::ChainUi;
use serde::{Deserialize, Serialize};

/// Most bytes read of a preset file. ASSUMED: a vendor preset is under 1 KiB; the limit only keeps
/// a wrong file from being read whole.
pub const MAX_BYTES: usize = 64 << 10;

/// One piano of a preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetPart {
    /// Name hash of the piano (`nord_name_hash`).
    pub hash: u32,
    /// Where the piano is, once the library has it.
    #[serde(default)]
    pub piano: Option<NpnoLocation>,
    /// Gain against the louder piano of the preset.
    pub trim: f32,
    /// It is switched off on the PIANO tab.
    #[serde(default)]
    pub off: bool,
    /// Touch, timbre, octave and so on; the channel settings in it mean nothing.
    pub voicing: Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// One or two.
    pub parts: Vec<PresetPart>,
    /// It is the piano section of a program.
    #[serde(default)]
    pub of_program: bool,
    /// The effects of its first piano. Not saved: the effects bay has them once it is loaded.
    #[serde(skip)]
    pub effects: ChainUi,
}

fn voicing(layer: &PianoLayerDecoded) -> Strip {
    Strip {
        touch: layer.touch,
        timbre: layer.timbre,
        unison: layer.unison,
        dyn_comp: layer.dyn_comp,
        octave: layer.octave,
        string_res: layer.string_res,
        pedal_noise: layer.pedal_noise,
        soft_release: layer.soft_release,
        ..Strip::default()
    }
}

impl Preset {
    /// The preset in the bytes of a `.ns4n` file, `None` when it is something else.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.get(..4) != Some(b"CBIN") || bytes.get(8..12) != Some(b"ns4n") {
            return None;
        }
        let decoded = CbinFile::parse(bytes).ok()?.decode_piano_preset().ok()?;
        Some(Self::of(&decoded))
    }

    pub fn of(p: &PianoPresetDecoded) -> Self {
        let both = [(&p.layer_a, &p.fx_a), (&p.layer_b, &p.fx_b)];
        let mut on: Vec<_> = both.iter().filter(|(l, _)| l.enabled).collect();
        if on.is_empty() {
            // Stored with both pianos off ("Stereo CP" of the vendor bank): the first one plays.
            on.push(&both[0]);
        }
        let gain = |l: &PianoLayerDecoded| layer_gain(l.level, true);
        let loudest = on.iter().map(|(l, _)| gain(l)).fold(0.0, f32::max);
        let parts = on.iter().map(|(l, _)| PresetPart {
            hash: l.name_hash,
            piano: None,
            trim: if loudest > 0.0 {
                gain(l) / loudest
            } else {
                1.0
            },
            off: false,
            voicing: voicing(l),
        });
        Self {
            parts: parts.take(RACK_PARTS).collect(),
            of_program: false,
            effects: chain_of(on[0].1),
        }
    }

    /// Looks the pianos up among `(file stem, place)`.
    pub fn resolve<'a>(
        &mut self,
        pianos: impl Iterator<Item = (&'a str, &'a NpnoLocation)> + Clone,
    ) {
        for part in &mut self.parts {
            let hit = pianos
                .clone()
                .find(|(stem, _)| nord_name_hash_matches(stem, part.hash));
            part.piano = hit.map(|(_, at)| at.clone());
        }
    }

    pub fn is_complete(&self) -> bool {
        !self.parts.is_empty() && self.parts.iter().all(|p| p.piano.is_some())
    }
}

/// What a channel plays: a piano or a preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub title: String,
    /// The file that was chosen.
    pub location: NpnoLocation,
    #[serde(default)]
    pub preset: Option<Preset>,
}

impl Choice {
    /// The pianos to load, the first part first. `None` when one is missing.
    pub fn pianos(&self) -> Option<Vec<NpnoLocation>> {
        match &self.preset {
            None => Some(vec![self.location.clone()]),
            Some(p) if p.is_complete() => {
                Some(p.parts.iter().flat_map(|x| x.piano.clone()).collect())
            }
            Some(_) => None,
        }
    }

    /// Pianos it plays.
    pub fn parts(&self) -> usize {
        self.preset.as_ref().map_or(1, |p| p.parts.len())
    }

    /// Gain of part `i` in front of the fader.
    pub fn trim(&self, i: usize) -> f32 {
        let part = self.preset.as_ref().and_then(|p| p.parts.get(i));
        part.map_or(1.0, |p| if p.off { 0.0 } else { p.trim })
    }

    /// Piano `i` of a layered preset; `None` when the choice is a single piano.
    pub fn layered(&self, i: usize) -> Option<&PresetPart> {
        let parts = &self.preset.as_ref()?.parts;
        parts.get(i).filter(|_| parts.len() > 1)
    }

    pub fn layered_mut(&mut self, i: usize) -> Option<&mut PresetPart> {
        let parts = &mut self.preset.as_mut()?.parts;
        let more = parts.len() > 1;
        parts.get_mut(i).filter(|_| more)
    }

    /// The second piano.
    pub fn second(&self) -> Option<&PresetPart> {
        self.preset.as_ref()?.parts.get(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::preset;
    use nord_core::cbin::nord_name_hash;

    fn at(path: &str) -> NpnoLocation {
        NpnoLocation {
            path: path.into(),
            offset: 0,
            len: 1,
        }
    }

    #[test]
    fn a_layered_preset_keeps_its_balance_and_settings() {
        let raw = preset(&[("Soft  EP", 1.0, 0), ("Bell", 0.5, 1)]);
        let mut p = Preset::read(&raw).expect("a preset");
        assert_eq!(p.parts.len(), 2);
        assert_eq!(p.parts[0].trim, 1.0);
        assert!((p.parts[1].trim - 0.25).abs() < 0.01, "{}", p.parts[1].trim);
        assert_eq!(p.parts[1].voicing.octave, 1);
        assert!(!p.is_complete());
        let (ep, bell) = (at("ep"), at("bell"));
        let pianos = [("Soft  EP", &ep), ("Bell", &bell)];
        p.resolve(pianos[..1].iter().copied());
        assert!(!p.is_complete(), "one is missing");
        p.resolve(pianos.iter().copied());
        let choice = Choice {
            title: "Both".into(),
            location: at("file"),
            preset: Some(p),
        };
        assert_eq!(choice.pianos(), Some(vec![ep, bell]));
        assert_eq!((choice.trim(0), choice.second().is_some()), (1.0, true));
    }

    #[test]
    fn a_preset_with_both_pianos_off_plays_the_first() {
        let mut p = PianoPresetDecoded::default();
        p.layer_a.enabled = false;
        p.layer_a.name_hash = nord_name_hash("CP");
        let p = Preset::of(&p);
        assert_eq!((p.parts.len(), p.parts[0].trim), (1, 1.0));
        assert_eq!(p.parts[0].hash, nord_name_hash("CP"));
    }

    #[test]
    fn other_files_are_no_presets() {
        assert!(Preset::read(b"").is_none());
        assert!(Preset::read(b"CBIN\x01\0\0\0ns4p and more").is_none());
        assert!(Preset::read(b"CBIN\x01\0\0\0ns4n cut").is_none());
    }
}
