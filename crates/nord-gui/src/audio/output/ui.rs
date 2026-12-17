//! Controls for the audio output: driver, device, rate, bits and buffer.

use super::{AudioOutput, Bits, Driver, OutputSetup, OutputView};
use egui::{Color32, ComboBox, Ui};

/// Buffers offered in exclusive mode, in frames. ASSUMED: below 64 no usual driver follows.
const DIRECT: [u32; 8] = [64, 96, 128, 192, 256, 384, 512, 1024];
/// Buffers offered through the mixer. The Windows mixer works in steps of 10 ms and keeps two of
/// them, so a smaller wish changes nothing.
#[cfg(windows)]
const MIXED: [u32; 3] = [1024, 2048, 4096];
#[cfg(not(windows))]
const MIXED: [u32; 7] = [64, 128, 256, 512, 1024, 2048, 4096];
const WIDTH: f32 = 300.0;
/// Secondary text, readable on the dark window.
const NOTE: Color32 = Color32::from_rgb(176, 190, 210);

/// `256 (5.3 ms)`.
fn buffer_label(frames: u32, rate: u32) -> String {
    let ms = 1000.0 * frames as f32 / rate.max(1) as f32;
    format!("{frames} ({ms:.1} ms)")
}

fn rate_label(rate: u32) -> String {
    format!("{:.1} kHz", rate as f32 / 1000.0)
}

/// One line of the table: a drop-down list of `(text, value)`.
fn row<T: PartialEq + Clone>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    shown: &str,
    items: Vec<(String, T)>,
) {
    ui.label(name);
    ComboBox::from_id_salt(("ns4_audio_out", name))
        .selected_text(shown)
        .width(WIDTH)
        .show_ui(ui, |ui| {
            for (text, v) in items {
                ui.selectable_value(value, v, text);
            }
        })
        .response
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.end_row();
}

/// The line that says what plays.
fn summary(v: &OutputView) -> String {
    let Some(p) = &v.playing else {
        return "Opening the output...".into();
    };
    let buffer = match p.frames {
        Some(n) => format!("buffer {}", buffer_label(n, p.rate)),
        None => "buffer set by the driver".into(),
    };
    let rate = rate_label(p.rate);
    format!("{}: {rate}, {}, {buffer}", p.device, p.format)
}

/// Draws the controls; a choice takes effect at once.
pub fn show(ui: &mut Ui, out: &AudioOutput) {
    let v = out.snapshot();
    let mut s = v.setup.clone();
    let rate = v.playing.as_ref().map_or(48_000, |p| p.rate);
    egui::Grid::new("ns4_audio_out")
        .num_columns(2)
        .show(ui, |ui| {
            driver_rows(ui, &v, &mut s);
            format_rows(ui, &v, &mut s, rate);
        });
    if s.driver != v.setup.driver {
        // A buffer of one way makes no sense on the other.
        s.frames = None;
    }
    let mut again = false;
    ui.horizontal(|ui| {
        let tip = "Open the output again and look for devices plugged in meanwhile";
        again = ui.button("Reconnect").on_hover_text(tip).clicked();
        ui.colored_label(NOTE, summary(&v));
    });
    if !v.status.is_empty() {
        let amber = Color32::from_rgb(230, 180, 70);
        ui.add(egui::Label::new(egui::RichText::new(&v.status).color(amber)).wrap());
    }
    if again || s != v.setup {
        out.apply(s);
    }
}

fn driver_rows(ui: &mut Ui, v: &OutputView, s: &mut OutputSetup) {
    let name = |d: Driver| match d {
        Driver::Shared if cfg!(windows) => "Windows mixer (other programs keep their sound)",
        Driver::Shared => "ALSA (PipeWire or the sound card)",
        Driver::Jack => "JACK / PipeWire (lowest latency)",
        Driver::Exclusive => "WASAPI exclusive (lowest latency)",
    };
    let mut ways = vec![Driver::Shared];
    if cfg!(windows) {
        ways.push(Driver::Exclusive);
    }
    if cfg!(target_os = "linux") {
        ways.push(Driver::Jack);
    }
    let items = ways.into_iter().map(|d| (name(d).into(), d)).collect();
    row(ui, "Driver", &mut s.driver, name(v.setup.driver), items);

    let default = "System default".to_string();
    let mut items = vec![(default.clone(), None)];
    items.extend(v.devices.iter().map(|d| (d.clone(), Some(d.clone()))));
    let shown = v.setup.device.clone().unwrap_or(default);
    row(ui, "Output", &mut s.device, &shown, items);
}

fn format_rows(ui: &mut Ui, v: &OutputView, s: &mut OutputSetup, rate: u32) {
    let exclusive = v.setup.driver == Driver::Exclusive;
    if exclusive {
        let mut rates: Vec<u32> = v.formats.iter().map(|f| f.0).collect();
        rates.dedup();
        let mut items = vec![("As Windows".to_string(), None)];
        items.extend(rates.into_iter().map(|r| (rate_label(r), Some(r))));
        let shown = v.setup.rate.map_or("As Windows".into(), rate_label);
        row(ui, "Sample rate", &mut s.rate, &shown, items);

        let fits = |b: &Bits| v.formats.iter().any(|f| f.1 == *b);
        let bits = Bits::ALL.into_iter().filter(fits);
        let items = bits.map(|b| (b.label().into(), b)).collect();
        row(ui, "Bits", &mut s.bits, v.setup.bits.label(), items);
    } else {
        let tip = if cfg!(windows) {
            "Windows sets rate and bits here: choose the exclusive driver to set them yourself"
        } else {
            "The system sets rate and bits"
        };
        for (name, text) in [
            ("Sample rate", rate_label(rate)),
            ("Bits", "set by the mixer".to_string()),
        ] {
            ui.label(name);
            ui.colored_label(NOTE, text).on_hover_text(tip);
            ui.end_row();
        }
    }
    if v.setup.driver == Driver::Jack {
        ui.label("Latency (buffer)");
        let text = "set by PipeWire or JACK";
        let tip = "With PipeWire, in a terminal: pw-metadata -n settings 0 clock.force-quantum 64";
        ui.colored_label(NOTE, text).on_hover_text(tip);
        ui.end_row();
        return;
    }
    let sizes = if exclusive { &DIRECT[..] } else { &MIXED[..] };
    let default = if cfg!(target_os = "linux") {
        "Standard (256)"
    } else {
        "Driver default"
    };
    let mut items = vec![(default.to_string(), None)];
    items.extend(sizes.iter().map(|n| (buffer_label(*n, rate), Some(*n))));
    let shown = v
        .setup
        .frames
        .map_or(default.into(), |n| buffer_label(n, rate));
    row(ui, "Latency (buffer)", &mut s.frames, &shown, items);
}

#[cfg(test)]
mod tests {
    use super::super::Playing;
    use super::*;

    fn draw(out: &AudioOutput) {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| show(ui, out));
        });
    }

    #[test]
    fn drawing_changes_nothing_in_either_mode() {
        for driver in [Driver::Shared, Driver::Exclusive, Driver::Jack] {
            let setup = OutputSetup {
                driver,
                device: Some("Gone".into()),
                frames: Some(256),
                ..OutputSetup::default()
            };
            let out = AudioOutput::detached(setup.clone());
            out.edit(|v| {
                v.devices = vec!["Speakers".into()];
                v.formats = vec![(48_000, Bits::B16), (48_000, Bits::B24)];
                v.status = "Not possible".into();
            });
            draw(&out);
            assert_eq!(out.snapshot().setup, setup);
        }
    }

    #[test]
    fn the_summary_tells_rate_bits_and_milliseconds() {
        let mut v = OutputView::default();
        assert_eq!(summary(&v), "Opening the output...");
        v.playing = Some(Playing {
            device: "Speakers".into(),
            driver: Driver::Exclusive,
            rate: 48_000,
            format: "24 bit".into(),
            frames: Some(128),
        });
        let want = "Speakers: 48.0 kHz, 24 bit, buffer 128 (2.7 ms)";
        assert_eq!(summary(&v), want);
    }
}
