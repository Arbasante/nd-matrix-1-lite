//! The organ bay from the mouse to the engine, control by control.

use super::*;
use crate::bay::desk::{Desk, Work};
use crate::bay::{full_layout, ORGAN};
use crossbeam_channel::Receiver;
use egui::{vec2, Rect, Ui};
use nord_core::engine::Stage4Engine;
use nord_core::organ::ScannerMode;
use nord_gui::audio::apply_audio_command;
use nord_gui::baked::BakedPanelLayout;

struct Bay {
    desk: Desk,
    layout: BakedPanelLayout,
    organ: Organ,
    audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    engine: Stage4Engine,
}

impl Bay {
    fn new() -> Self {
        let (audio, rx) = AudioHandle::new();
        let mut bay = Self {
            desk: Desk::default(),
            layout: full_layout(),
            organ: Organ::default(),
            audio,
            rx,
            engine: Stage4Engine::new(48_000.0),
        };
        bay.organ.resend(&bay.audio);
        bay.run(&mut |desk, show| desk.frame(vec![], show));
        bay
    }

    fn run(&mut self, work: &mut Work<'_>) {
        let (organ, l, audio) = (&mut self.organ, &self.layout, &self.audio);
        let mut show = |ui: &mut Ui, lite: Rect| organ.show(ui, lite, l, false, audio);
        work(&mut self.desk, &mut show);
        for cmd in self.rx.try_iter() {
            apply_audio_command(cmd, &mut self.engine, &mut 1.0);
        }
    }

    fn click(&mut self, button: usize, right: bool) {
        let b = self.layout.buttons.iter().find(|b| b.index == button);
        let at = Desk::spot(ORGAN, b.expect("button").px, 0.0);
        self.run(&mut |desk, show| desk.click(at, right, show));
    }
}

#[test]
fn the_buttons_reach_the_engine() {
    let mut bay = Bay::new();
    bay.click(15, false);
    bay.click(12, false);
    bay.click(13, false);
    bay.click(14, false);
    bay.click(12, true);
    let [on, soft, fast, third] = bay.organ.state.percussion(0);
    let o = &bay.engine.organ_a;
    let heard = [
        o.percussion_enabled,
        o.percussion_soft,
        o.percussion_fast_decay,
        o.percussion_third_harmonic,
    ];
    assert_eq!(heard, [on, soft, fast, third]);
    assert!(o.percussion_poly);

    let vibrato = bay.engine.organ_a.scanner_mode;
    bay.click(11, false);
    assert_ne!(bay.engine.organ_a.scanner_mode, vibrato);
    if bay.engine.organ_a.scanner_mode == ScannerMode::Off {
        bay.click(11, false);
    }
    let mut seen = Vec::new();
    for _ in 0..6 {
        bay.click(10, false);
        let now = bay.engine.organ_a.scanner_mode;
        assert!(!seen.contains(&now), "{now:?} twice");
        seen.push(now);
    }
    for _ in 0..MODELS.len() {
        bay.click(9, false);
        let (model, bass, name) = MODELS[bay.organ.state.model()];
        let o = &bay.engine.organ_a;
        assert_eq!((o.model, o.b3_bass_mode), (model, bass), "{name}");
    }
    bay.click(8, false);
    assert_eq!(bay.engine.organ_a.octave_shift, 1);
    bay.click(7, false);
    bay.click(7, false);
    assert_eq!(bay.engine.organ_a.octave_shift, -1);
    // Layer B is switched on and edited, then off; its settings are its own.
    bay.click(5, false);
    assert!(bay.organ.state.enabled(1) && bay.organ.state.focus == 1);
    bay.click(8, false);
    assert_eq!(bay.engine.organ_b.octave_shift, 1);
    assert_eq!(bay.engine.organ_a.octave_shift, -1);
    bay.click(5, false);
    assert!(!bay.organ.state.enabled(1));
    let pedal = bay.engine.pedals.sustped[1];
    bay.click(4, true);
    assert_ne!(bay.engine.pedals.sustped[1], pedal);
    let stick = bay.engine.pedals.pstick[1];
    bay.click(5, true);
    assert_ne!(bay.engine.pedals.pstick[1], stick);
}

#[test]
fn every_drawbar_and_fader_reaches_the_engine() {
    let mut bay = Bay::new();
    for n in 0..9 {
        let px = bay.layout.drawbars[n].px;
        let rest = bay.organ.state.bars()[n];
        // From the cap to far below and far above the slot.
        let cap = |out: u8| {
            let part = WAY_IN + f32::from(out) / 8.0 * WAY_OUT;
            Desk::spot(ORGAN, px, part - 0.5)
        };
        let from = cap(rest);
        bay.run(&mut |desk, show| desk.drag(from, from + vec2(0.0, 200.0), show));
        assert_eq!(bay.engine.organ_a.drawbars[n], 8, "bar {n} out");
        let from = cap(8);
        bay.run(&mut |desk, show| desk.drag(from, from - vec2(0.0, 30.0), show));
        assert_eq!(bay.engine.organ_a.drawbars[n], 5, "bar {n}, three steps in");
    }
    for n in 0..2 {
        let low = Desk::spot(ORGAN, bay.layout.faders[n].px, 0.4);
        bay.run(&mut |desk, show| desk.click(low, false, show));
        assert!(bay.engine.layer_levels[n].base < 0.02, "fader {n}");
    }
}

const WAY_IN: f32 = 0.20;
const WAY_OUT: f32 = 0.56;

#[test]
fn live_drawbars_play_beside_the_preset_until_they_are_copied() {
    let mut bay = Bay::new();
    let preset = bay.engine.organ_a.drawbars;
    bay.click(6, false);
    assert!(bay.engine.organ_a.drawbar_live);
    let at = Desk::spot(ORGAN, bay.layout.drawbars[8].px, 0.45);
    bay.run(&mut |desk, show| desk.click(at, false, show));
    assert_eq!(bay.engine.organ_a.live_drawbars[8], 8);
    assert_eq!(bay.engine.organ_a.drawbars, preset);
    bay.click(6, true);
    assert_eq!(
        bay.engine.organ_a.drawbars,
        bay.engine.organ_a.live_drawbars
    );
    assert_eq!(bay.engine.organ_b.drawbars[8], 8);
}

#[test]
fn a_preset_replaces_everything_and_is_heard() {
    let mut o = Organ::default();
    (o.state.live, o.state.zones) = (true, [1, 2]);
    let mut sound = OrganPresetDecoded::default();
    (sound.layer_a_enabled, sound.layer_b_enabled) = (false, true);
    sound.model_b = OrganModel::Vox;
    o.load(sound.clone(), None);
    assert!(o.state.on && !o.state.live && o.state.focus == 1);
    assert_eq!(MODELS[o.state.model()].0, OrganModel::Vox);
    assert_eq!([o.state.plays(0), o.state.plays(1)], [false, true]);
    sound.layer_b_enabled = false;
    o.load(sound, None);
    assert!(o.state.plays(0), "both off would be silent");

    // Two models at once survive: the engine gets the preset itself.
    let (audio, rx) = AudioHandle::new();
    o.resend(&audio);
    let mut e = Stage4Engine::new(48_000.0);
    for cmd in rx.try_iter() {
        apply_audio_command(cmd, &mut e, &mut 1.0);
    }
    assert_eq!(e.organ_b.model, OrganModel::Vox);
    assert_ne!(e.organ_a.model, OrganModel::Vox);
}
