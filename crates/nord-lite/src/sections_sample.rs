//! A sample as the whole synth sound, chosen where the synth's own sound is chosen (D321).

use super::Sections;
use crate::patches::{PatchItem, PatchKind};
use nord_core::cbin::SynthLayerDecoded;
use nord_gui::audio::AudioHandle;

/// Amp decay that holds the note while the key is down. EMPIRICAL: 349 of the 370 enabled sample
/// layers of the synth presets in `Nord Stage 4 Factory Restore RevK v1.66.ns4b` store 45000 ms
/// (the engine holds from 44000 ms, `synth_params::HOLD_DECAY_MS`); survey of 2026-12-12 (D322).
const HOLD_MS: f32 = 45_000.0;
/// Amp release. EMPIRICAL: median release of those 370 layers is 467 ms (quartiles 100 and 736).
const RELEASE_MS: f32 = 470.0;
/// Amp attack. EMPIRICAL: the shortest the factory sample layers store (0.5 ms), so the sample
/// starts as recorded.
const ATTACK_MS: f32 = 0.5;

/// A layer that plays its sample as it was recorded: held while the key is down, with the filter
/// off (234 of the 370 factory sample layers have it off), the rest as SOUND INIT leaves it.
pub fn plain_sample(layer: &mut SynthLayerDecoded) {
    layer.env_attack_ms = ATTACK_MS;
    layer.env_decay_ms = HOLD_MS;
    layer.env_release_ms = RELEASE_MS;
    layer.filter_on = false;
}
impl Sections {
    /// The synth starts over as layer A playing `item` alone and plainly ([`plain_sample`]), and
    /// is named after it. Its LIVE fader, GAIN and effects stay; ▲▼ walk through the samples.
    pub fn synth_from_sample(&mut self, item: PatchItem, audio: &AudioHandle) {
        self.empty(PatchKind::Synth, audio);
        self.error = None;
        let s = &mut self.synth.state;
        (s.on, s.focus, s.patch) = (true, 0, Some(item.clone()));
        s.sound.layer_a.enabled = true;
        plain_sample(&mut s.sound.layer_a);
        (s.sound.layer_b.enabled, s.sound.layer_c.enabled) = (false, false);
        self.choose_sample(0, item);
        self.synth.resend(audio);
        self.sync(audio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::TempDir;
    use crate::npno_file::NpnoLocation;
    use crate::sections::Saved;
    use nord_core::synth::SynthOscMode;

    fn sample(dir: &TempDir, name: &str) -> PatchItem {
        dir.write(name, b"");
        let at = NpnoLocation::whole_file(&dir.path().join(name)).expect("file");
        PatchItem::new(name, at).expect("a sample")
    }

    #[test]
    fn a_sample_becomes_the_whole_synth_and_steps_keep_its_name() {
        let dir = TempDir::new("synth-sample");
        let (flute, choir) = (
            sample(&dir, "Samp Lib/Wind/Flute 4.1.nsmp4"),
            sample(&dir, "Samp Lib/Voice/Choir 4.1.nsmp4"),
        );
        let (audio, _rx) = AudioHandle::new();
        let mut s = Sections::new(&Saved::default());
        s.synth.state.volume = 0.6;
        s.synth_from_sample(flute.clone(), &audio);
        let st = &s.synth.state;
        assert!(st.on && st.plays(0) && !st.plays(1) && !st.plays(2));
        assert_eq!(st.layer(0).osc_mode, SynthOscMode::Sample);
        assert!(
            st.layer(0).env_decay_ms >= 44_000.0 && !st.layer(0).filter_on,
            "held, no filter"
        );
        assert_eq!(st.more[0].sample.as_ref(), Some(&flute));
        assert_eq!(s.current(PatchKind::Synth), Some(&flute), "the name plate");
        assert_eq!(st.volume, 0.6, "the LIVE fader stays");
        let trim = crate::synth::SAMPLE_TRIM;
        assert_eq!(st.boost(), trim, "as loud as the sample on a channel");
        s.request(choir.clone());
        assert_eq!(s.current(PatchKind::Synth), Some(&choir));
        assert_eq!(s.synth.state.more[0].sample.as_ref(), Some(&choir));
        // On another layer a sample changes only that layer, not the name.
        s.synth.state.focus = 1;
        s.request(flute.clone());
        assert_eq!(s.current(PatchKind::Synth), Some(&choir));
        // A preset or an empty synth plays without the trim.
        s.empty(PatchKind::Synth, &audio);
        assert_eq!(s.synth.state.boost(), 1.0);
    }

    #[test]
    fn a_blank_switched_off_synth_is_heard_with_the_sample_on_layer_a_only() {
        use crate::patch_loader::{Arrived, Content, Place};
        use crate::sections::tests::Bench;
        use nord_core::synth::SynthSampleSound;
        use std::sync::Arc;
        let dir = TempDir::new("synth-sample-heard");
        let flute = sample(&dir, "Samp Lib/Wind/Flute 4.1.nsmp4");
        let mut b = Bench::new(&Saved::default());
        assert!(!b.s.synth.state.on, "starts blank and off");
        b.s.synth_from_sample(flute.clone(), &b.audio);
        let tone: Vec<f32> = (0..48_000).map(|n| (n as f32 * 0.05).sin()).collect();
        let sound = SynthSampleSound::new_synthetic("Flute", 60, &tone, 48e3, Some((0, 48_000)), 0);
        let arrived = Arrived {
            place: Place::Sample(0),
            item: flute,
            content: Ok(Content::Sample(Arc::new(sound))),
        };
        b.s.arrive(arrived, &b.sources, &mut b.effects, &b.audio);
        b.poll();
        assert_eq!(b.engine.synth_a.loaded_sample_name(), Some("Flute"));
        // Held for two seconds it still sounds: the INIT decay of 300 ms used to fade it out.
        b.peak(2.0);
        let peaks = b.engine.telemetry().layer_peak;
        assert!(peaks[4] > 0.01, "layer A plays: {peaks:?}");
        assert!(
            peaks[5] < 1e-6 && peaks[6] < 1e-6,
            "B and C stay quiet: {peaks:?}"
        );
    }
}
