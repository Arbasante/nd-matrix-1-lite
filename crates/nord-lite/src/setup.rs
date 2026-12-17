//! The MIDI / AUDIO window: MIDI keyboard, audio driver, rate, bits and latency (D310).

use egui::{Context, RichText, Ui};
use nord_gui::audio::midi_ports::{self, MidiPortsView};
use nord_gui::audio::output::{self, AudioOutput};
use nord_gui::audio::{meter_ui, AudioHandle};
use std::time::{Duration, Instant};

use crate::slots::Slots;

/// Time between two looks for MIDI keyboards plugged in or out. ASSUMED: soon enough to feel
/// automatic; a look takes well under a millisecond on its own thread.
const RESCAN: Duration = Duration::from_secs(3);

pub struct Setup {
    pub open: bool,
    scanned: Instant,
}

impl Setup {
    pub fn new(open: bool) -> Self {
        let scanned = Instant::now();
        Self { open, scanned }
    }

    /// Per-frame step: finds keyboards that come and go, with the window closed too.
    pub fn poll(&mut self, audio: &AudioHandle) {
        if self.scanned.elapsed() > RESCAN {
            self.scanned = Instant::now();
            if let Some(ports) = audio.midi_ports() {
                ports.rescan();
            }
        }
    }

    /// Draws the window while it is open. `ports`: the audio output and the MIDI notes held now;
    /// `None` in a host, which has both.
    pub fn show(
        &mut self,
        ctx: &Context,
        audio: &AudioHandle,
        ports: Option<(&AudioOutput, &[bool])>,
        slots: &mut Slots,
    ) {
        let title = if ports.is_some() {
            "MIDI and audio"
        } else {
            "Engine"
        };
        egui::Window::new(title)
            .open(&mut self.open)
            .collapsible(false)
            .resizable(false)
            .default_pos([90.0, 60.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                let Some((out, keys)) = ports else {
                    engine_choice(ui, slots, audio);
                    return;
                };
                ui.strong("MIDI keyboard");
                if let Some(ports) = audio.midi_ports() {
                    midi_ports::show(ui, ports);
                    midi_state(ui, &ports.snapshot(), keys);
                }
                ui.separator();
                ui.strong("Audio output");
                output::ui::show(ui, out);
                ui.separator();
                engine_choice(ui, slots, audio);
                ui.separator();
                meter_ui::show(ui, audio.meter());
                let hint = "Crackles or late blocks: take a larger buffer. \
                            Late response to the keys: take a smaller one.";
                ui.colored_label(egui::Color32::from_rgb(176, 190, 210), hint);
            });
    }
}

/// Which engine plays the pianos; the change is heard from the next note on.
fn engine_choice(ui: &mut Ui, slots: &mut Slots, audio: &AudioHandle) {
    ui.strong("Piano engine");
    let mut classic = slots.classic;
    ui.horizontal(|ui| {
        let tip = "Cleaner sound, smooth dynamics, full level, twice the notes";
        ui.radio_value(&mut classic, false, "High fidelity")
            .on_hover_text(tip);
        ui.radio_value(&mut classic, true, "As the hardware")
            .on_hover_text("Reads the recordings with the steps and rounding of the keyboard");
    });
    slots.set_classic(classic, audio);
}

/// `C4` for note 60.
fn note_name(note: usize) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[note % 12], note as i32 / 12 - 1)
}

/// Connection and the keys that arrive, to see at once whether the keyboard works.
fn state_text(v: &MidiPortsView, keys: &[bool]) -> String {
    let Some(name) = &v.connected else {
        return "Not connected. A keyboard is taken as soon as it is plugged in.".into();
    };
    let held = keys.iter().enumerate().filter(|k| *k.1);
    let held: Vec<String> = held.map(|k| note_name(k.0)).collect();
    if held.is_empty() {
        format!("Connected to {name}. Press a key to test it.")
    } else {
        format!("Receiving: {}", held.join(" "))
    }
}

fn midi_state(ui: &mut Ui, v: &MidiPortsView, keys: &[bool]) {
    let color = if v.connected.is_some() {
        egui::Color32::from_rgb(140, 200, 140)
    } else {
        egui::Color32::from_rgb(230, 180, 70)
    };
    ui.label(RichText::new(state_text(v, keys)).color(color));
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_core::render_opts::FirmwareOptions;
    use nord_gui::audio::midi_ports::{midi_ports as ports, MidiChoice, MidiCtl};
    use nord_gui::audio::output::OutputSetup;

    #[test]
    fn the_midi_line_tells_the_connection_and_the_keys() {
        let mut v = MidiPortsView::default();
        let mut keys = [false; 128];
        assert!(state_text(&v, &keys).starts_with("Not connected"));
        v.connected = Some("Keys".into());
        assert!(state_text(&v, &keys).starts_with("Connected to Keys"));
        (keys[60], keys[67]) = (true, true);
        assert_eq!(state_text(&v, &keys), "Receiving: C4 G4");
        assert_eq!((note_name(21), note_name(0)), ("A0".into(), "C-1".into()));
    }

    #[test]
    fn the_window_draws_and_keyboards_are_looked_for_again() {
        let (mut audio, _rx) = AudioHandle::new();
        let (gui, worker) = ports();
        worker.publish(vec!["K".into()], MidiChoice::First, None, String::new());
        audio.set_midi_ports(gui);
        let out = AudioOutput::detached(OutputSetup::default());
        let mut setup = Setup::new(true);
        let mut slots = Slots::new(FirmwareOptions::default());
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            setup.show(ctx, &audio, Some((&out, &[false; 128])), &mut slots);
            setup.show(ctx, &audio, None, &mut slots);
        });
        assert!(setup.open);
        setup.poll(&audio);
        assert!(worker.rx.try_recv().is_err(), "not yet");
        setup.scanned -= RESCAN * 2;
        setup.poll(&audio);
        assert_eq!(worker.rx.try_recv(), Ok(MidiCtl::Rescan));
    }
}
