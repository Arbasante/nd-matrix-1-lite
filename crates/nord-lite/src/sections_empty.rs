//! Leaving a section empty: one at a time from the sound list ("No organ", "No synth", "No sample",
//! D320), or all of them with Clear library (D319).

use super::Sections;
use crate::organ::{Organ, OrganState};
use crate::patches::PatchKind;
use crate::synth::{SynthState, LAYERS};
use nord_gui::audio::{AudioCommand, AudioHandle};

impl Sections {
    /// Lets go of every sound of the library: the organ and the synth start blank and switched off.
    /// Their LIVE faders, the synth GAIN and the effects stay.
    pub fn forget(&mut self, audio: &AudioHandle) {
        self.loader.cancel();
        (self.coming, self.error) = (None, None);
        self.asked = Default::default();
        self.empty(PatchKind::Organ, audio);
        self.empty(PatchKind::Synth, audio);
    }

    /// Leaves `kind` empty: the organ or the synth blank and switched off (their LIVE fader, the
    /// synth GAIN and the effects stay), or the synth layer in the hand without its sample. A
    /// program empties nothing.
    pub fn empty(&mut self, kind: PatchKind, audio: &AudioHandle) {
        // A sound of that kind on its way would fill it again.
        if self.coming.as_ref().is_some_and(|c| c.kind == kind) {
            self.loader.cancel();
            self.coming = None;
        }
        match kind {
            PatchKind::Organ => {
                let volume = self.organ.state.volume;
                self.organ = Organ::new(OrganState {
                    volume,
                    ..Default::default()
                });
                self.organ.resend(audio);
            }
            PatchKind::Synth => {
                for layer in 0..LAYERS {
                    self.drop_sample(layer, audio);
                }
                let (volume, gain) = (self.synth.state.volume, self.synth.state.gain);
                self.synth.state = SynthState {
                    volume,
                    gain,
                    ..Default::default()
                };
                self.synth.solo = false;
                self.synth.refresh();
                self.synth.resend(audio);
            }
            PatchKind::Sample => {
                self.drop_sample(self.synth.state.focus, audio);
                self.synth.refresh();
            }
            PatchKind::Program => return,
        }
        self.sync(audio);
    }

    /// Synth layer `layer_idx` no longer has a sample, also in the engine.
    fn drop_sample(&mut self, layer_idx: usize, audio: &AudioHandle) {
        self.synth.state.more[layer_idx].sample = None;
        if self.samples[layer_idx].take().is_some() {
            let sound = None;
            audio.send_command(AudioCommand::LoadSynthSample { layer_idx, sound });
        }
    }

    /// Something of the library is still loaded or on its way.
    pub fn holds_sounds(&self) -> bool {
        let s = &self.synth.state;
        self.coming.is_some()
            || self.organ.state.patch.is_some()
            || s.patch.is_some()
            || s.more.iter().any(|m| m.sample.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::Saved;

    #[test]
    fn a_program_empties_nothing_and_an_empty_section_holds_nothing() {
        let (audio, _rx) = AudioHandle::new();
        let mut s = Sections::new(&Saved::default());
        s.synth.state.volume = 0.4;
        s.organ.state.on = true;
        s.empty(PatchKind::Program, &audio);
        assert!(s.organ.state.on, "a program empties nothing");
        s.empty(PatchKind::Organ, &audio);
        s.empty(PatchKind::Synth, &audio);
        assert!(!s.organ.state.on && !s.holds_sounds());
        assert_eq!(s.synth.state.volume, 0.4, "the LIVE fader stays");
    }
}
