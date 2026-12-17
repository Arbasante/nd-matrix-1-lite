//! The whole window driven without a screen or a sound device.

use super::*;
use crate::fixture::{npno, StrokeSpec, TempDir};
use crate::mixer::BankPress;
use nord_gui::audio::output::OutputSetup;

#[test]
fn pianos_from_the_command_line_end_up_on_the_first_channels_and_are_saved() {
    let dir = TempDir::new("app");
    for (name, kind) in [("White Grand", 0), ("Deep EP", 2)] {
        let raw = npno(name, kind, 1, &[StrokeSpec::default()]);
        dir.write(&format!("pianos/{name}.npno"), &raw);
    }
    let cli = Cli {
        source: Some(dir.path().join("pianos")),
        pianos: vec!["white".into(), "EP".into()],
        list: true,
        ..Cli::default()
    };
    let ctx = egui::Context::default();
    let (audio, _rx) = AudioHandle::new();
    audio.meter().set_sample_rate(48_000);
    let saved = dir.path().join("lite.json");
    let fw = FirmwareOptions::default();
    let mut app = None;
    for _ in 0..60_000 {
        let _ = ctx.run(Default::default(), |ctx| {
            let app = app.get_or_insert_with(|| {
                let cli = Cli {
                    source: cli.source.clone(),
                    pianos: cli.pianos.clone(),
                    list: cli.list,
                    ..Cli::default()
                };
                let output = AudioOutput::detached(OutputSetup::default());
                let audio = (audio.clone(), output);
                LiteApp::with_audio(ctx, cli, fw, audio, Some(saved.clone()))
            });
            app.poll(ctx);
            app.draw(ctx);
        });
        let app = app.as_ref().expect("app");
        if app.slots.slots[..2].iter().all(|s| s.loaded.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let mut app = app.expect("app");
    let names: Vec<_> = app.slots.slots[..2]
        .iter()
        .map(|s| s.loaded.as_ref().map(|l| l.title.as_str()))
        .collect();
    assert_eq!(names, [Some("White Grand"), Some("Deep EP")]);
    app.save();
    let file = settings::load(&saved);
    assert_eq!(file.sources, cli.source.into_iter().collect::<Vec<_>>());
    let titles: Vec<_> = file.channels[..3]
        .iter()
        .map(|c| c.piano.as_ref().map(|p| p.title.as_str()))
        .collect();
    assert_eq!(titles, [Some("White Grand"), Some("Deep EP"), None]);
    assert!(!app.panel.organ_a_active && app.panel.fx_focus == 1);
    // Clearing the library takes the sounds off the channels too, also in the saved settings.
    app.sources.clear();
    let _ = ctx.run(Default::default(), |ctx| app.poll(ctx));
    assert!(app.slots.slots.iter().all(|s| s.current().is_none()));
    app.save();
    let file = settings::load(&saved);
    assert!(file.sources.is_empty() && file.channels.iter().all(|c| c.piano.is_none()));
}

/// A window with no settings file, made inside a frame of `ctx`.
fn quiet_app(ctx: &egui::Context) -> LiteApp {
    let mut app = None;
    let _ = ctx.run(Default::default(), |ctx| {
        let output = AudioOutput::detached(OutputSetup::default());
        let audio = (AudioHandle::new().0, output);
        let fw = FirmwareOptions::default();
        app = Some(LiteApp::with_audio(ctx, Cli::default(), fw, audio, None));
    });
    app.expect("app")
}

#[test]
fn a_synth_from_a_channel_takes_its_place_and_a_program_shares_it() {
    let ctx = egui::Context::default();
    let mut app = quiet_app(&ctx);
    let mut strip = app.slots.slots[5].strip;
    strip.level = 0.5;
    app.slots.set_strip(5, strip, &app.audio);
    app.send_to_channel(5, PatchKind::Synth);
    assert_eq!((app.sections.synth_at, app.channel), (Some(5), 5));
    assert_eq!(app.slots.slots[5].strip.level, 0.5, "the strip stays");
    app.send_to_channel(2, PatchKind::Program);
    assert_eq!((app.sections.synth_at, app.channel), (Some(2), 2));
    app.send_to_channel(7, PatchKind::Organ);
    assert_eq!(
        app.sections.synth_at,
        Some(2),
        "an organ goes to the organ column"
    );
}

#[test]
fn a_bank_button_switches_the_channels_and_save_keeps_them() {
    let ctx = egui::Context::default();
    let mut app = quiet_app(&ctx);
    let mut strip = app.slots.slots[1].strip;
    strip.pan = -0.5;
    app.slots.set_strip(1, strip, &app.audio);
    app.press_bank(BankPress::Switch(4));
    assert_eq!(app.banks.current, 4);
    assert_eq!(app.slots.slots[1].strip.pan, 0.0, "bank 5 is empty");
    app.press_bank(BankPress::Switch(0));
    assert_eq!(app.slots.slots[1].strip.pan, -0.5, "bank 1 kept its change");
    app.press_bank(BankPress::Save);
    let now = Bank::of(&app.slots, &app.sections, &app.effects);
    assert!(!app.banks.unsaved(0, &now));
}
