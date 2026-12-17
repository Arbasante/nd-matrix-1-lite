//! The strip beside the piano, organ and synth bays (D314, D316): the name of the sound, the steps
//! to its neighbours, the tempo and the keyboard split.

use crate::mixer::widgets::{arrow, button, Canvas, DIM};
use crate::patches::PatchKind;
use crate::sections::Sections;
use crate::sources::Sources;
use crate::split::{self, next_zone, note_name, part};
use crate::synth::source_name;
use crate::tempo::Tempo;
use egui::text::{LayoutJob, TextWrapping};
use egui::{pos2, Align, Color32, CursorIcon, FontId, Rect, Sense, Ui};
use nord_gui::style::{LED_ACCENT, LED_AMBER, LED_GREEN, OLED_FG};

const EDGE: Color32 = Color32::from_rgb(70, 88, 120);

/// Places of a strip, in plate pixels. ASSUMED: a layout choice, checked by eye on `--screenshot`.
pub struct Strip {
    pub name: [f32; 4],
    /// Up and down to the neighbours in the bank.
    pub steps: [[f32; 4]; 2],
    /// The wave or sample of the synth layer in the hand.
    pub wave: Option<[f32; 4]>,
    /// Part of the split keyboard all synth layers play on.
    pub zone: Option<[f32; 4]>,
    pub split: [f32; 4],
    /// Down, key, up.
    pub key: [[f32; 4]; 3],
    /// Part of the split keyboard the pianos play on.
    pub piano: [f32; 4],
    /// The tempo of the Master Clock.
    pub tempo: [f32; 4],
    pub error: [f32; 4],
}

pub const ORGAN_STRIP: Strip = Strip {
    name: [1262.0, 78.0, 80.0, 46.0],
    steps: [[1262.0, 130.0, 37.0, 22.0], [1305.0, 130.0, 37.0, 22.0]],
    wave: None,
    zone: None,
    split: [1262.0, 286.0, 80.0, 22.0],
    key: [
        [1262.0, 314.0, 22.0, 22.0],
        [1286.0, 314.0, 32.0, 22.0],
        [1320.0, 314.0, 22.0, 22.0],
    ],
    piano: [1262.0, 342.0, 80.0, 22.0],
    tempo: [1262.0, 250.0, 80.0, 24.0],
    error: [1262.0, 160.0, 80.0, 84.0],
};

pub const SYNTH_STRIP: Strip = Strip {
    name: [771.0, 365.0, 150.0, 32.0],
    steps: [[925.0, 365.0, 24.0, 15.0], [925.0, 382.0, 24.0, 15.0]],
    wave: Some([955.0, 365.0, 96.0, 32.0]),
    zone: Some([1055.0, 370.0, 58.0, 22.0]),
    split: [1166.0, 370.0, 46.0, 22.0],
    key: [
        [1216.0, 370.0, 16.0, 22.0],
        [1234.0, 370.0, 28.0, 22.0],
        [1264.0, 370.0, 16.0, 22.0],
    ],
    piano: [1286.0, 370.0, 56.0, 22.0],
    tempo: [1117.0, 370.0, 46.0, 22.0],
    // Over the name of the wave until it is clicked away.
    error: [955.0, 365.0, 96.0, 32.0],
};

/// The room beside the piano bay has the channels as well, see `piano/strip.rs`.
pub const PIANO_STRIP: Strip = Strip {
    name: [1018.0, 100.0, 276.0, 40.0],
    steps: [[1298.0, 100.0, 44.0, 18.0], [1298.0, 122.0, 44.0, 18.0]],
    wave: None,
    zone: None,
    split: [1250.0, 226.0, 92.0, 24.0],
    key: [
        [1150.0, 258.0, 28.0, 22.0],
        [1182.0, 258.0, 40.0, 22.0],
        [1226.0, 258.0, 28.0, 22.0],
    ],
    piano: [1260.0, 258.0, 82.0, 22.0],
    tempo: [1150.0, 226.0, 92.0, 24.0],
    error: [1018.0, 172.0, 324.0, 26.0],
};

/// Text in `r`, broken and cut to fit.
pub fn fit(c: &Canvas, r: Rect, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size * c.u);
    let width = r.width() - 5.0 * c.u;
    let mut job = LayoutJob::simple(text.to_string(), font, color, width);
    job.halign = Align::Center;
    job.wrap = TextWrapping {
        max_rows: ((r.height() / c.u) / (size * 1.25)).floor().max(1.0) as usize,
        ..job.wrap
    };
    let galley = c.p.layout_job(job);
    let top = r.center().y - galley.size().y * 0.5;
    let clip = c.p.with_clip_rect(r.intersect(c.p.clip_rect()));
    clip.galley(pos2(r.center().x, top), galley, color);
}

/// A dark field with a name; `true` when it was clicked.
pub fn field(ui: &Ui, c: &Canvas, r: Rect, id: &str, (text, dim): (&str, bool), tip: &str) -> bool {
    let resp = ui
        .interact(r, ui.id().with(("lite_strip", id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let edge = if resp.hovered() { LED_ACCENT } else { EDGE };
    c.well(r, edge);
    fit(c, r, text, 9.0, if dim { DIM } else { OLED_FG });
    resp.on_hover_text(tip).clicked()
}

fn rect(c: &Canvas, [x, y, w, h]: [f32; 4]) -> Rect {
    c.rect(x, y, w, h)
}

/// The two arrows to the neighbours; `Some(true)` for the next sound.
pub fn steps(ui: &Ui, c: &Canvas, at: &Strip) -> Option<bool> {
    let tips = [
        "Previous sound of the same group",
        "Next sound of the same group",
    ];
    let mut hit = None;
    for (n, (r, tip)) in at.steps.into_iter().zip(tips).enumerate() {
        let id = ui.id().with(("lite_strip", "step", n));
        let resp = arrow(ui, c, rect(c, r), id, n == 1);
        if resp.on_hover_text(tip).clicked() {
            hit = Some(n == 1);
        }
    }
    hit
}

/// A message over the place `r` until it is clicked away.
pub fn error(ui: &Ui, c: &Canvas, r: [f32; 4], message: &mut Option<String>) {
    let Some(e) = &message else { return };
    let r = rect(c, r);
    c.well(r, LED_AMBER);
    fit(c, r, e, 7.5, LED_AMBER);
    let resp = ui.interact(r, ui.id().with(("lite_strip", "error")), Sense::click());
    if resp.on_hover_text(e).clicked() {
        *message = None;
    }
}

/// The whole strip of the organ or the synth.
pub fn show(
    ui: &Ui,
    c: &Canvas,
    at: &Strip,
    kind: PatchKind,
    sections: &mut Sections,
    sources: &mut Sources,
) {
    let now = sections.current(kind).map(|p| p.title.clone());
    let text = now.as_deref().unwrap_or("Choose a sound");
    let tip = match kind {
        PatchKind::Synth => "Click to choose a preset, a whole program, or a sample (page Samples) that is then the whole synth sound",
        _ => "Click to choose a preset or a whole program",
    };
    if field(ui, c, rect(c, at.name), "name", (text, now.is_none()), tip) {
        sources.show = Some(kind);
    }
    if let Some(forward) = steps(ui, c, at) {
        sections.step(kind, forward, sources);
    }
    if let Some(r) = at.wave {
        let s = &sections.synth.state;
        let letter = ["A", "B", "C"][s.focus];
        let text = format!("{letter}: {}", source_name(s, s.focus));
        let tip = "The wave or sample of this layer\nClick to choose a sample";
        if field(ui, c, rect(c, r), "wave", (&text, false), tip) {
            sources.show = Some(PatchKind::Sample);
        }
    }
    if let Some(r) = at.zone {
        synth_zone(ui, c, rect(c, r), sections);
    }
    error(ui, c, at.error, &mut sections.error);
    keyboard(ui, c, at, sections);
}

/// The part of the keyboard all three synth layers play on: ALL, LEFT, RIGHT and round. Choosing a
/// part turns the split on (D317).
fn synth_zone(ui: &Ui, c: &Canvas, r: Rect, sections: &mut Sections) {
    let s = &sections.synth.state;
    let points = sections.split.active();
    let where_ = part(s.more[s.focus].zone, points);
    let lit = (sections.split.on && where_ != "ALL").then_some(LED_ACCENT);
    let id = ui.id().with(("lite_strip", "synth_zone"));
    let resp = button(ui, c, r, id, &format!("SYN {where_}"), lit);
    let tip = "Part of the keyboard the synth plays on, all three layers
               Click: whole keyboard, left, right. It turns SPLIT on; the key beside SPLIT is the
               first key of the right part. One layer alone: right click on OCTAVE SHIFT (KB ZONE)";
    if resp.on_hover_text(tip).clicked() {
        let split = &mut sections.split;
        let fresh = split.ensure_on();
        let points = split.active();
        let now = if fresh {
            crate::synth::ALL_ZONES
        } else {
            s.more[s.focus].zone
        };
        let next = next_zone(now, true, points);
        let to = if next == split::joined(now, points) && !fresh {
            crate::synth::ALL_ZONES
        } else {
            next
        };
        for m in &mut sections.synth.state.more {
            m.zone = to;
        }
        sections.synth.refresh();
    }
}

/// Tempo, split and the part of the keyboard the pianos play on.
pub fn keyboard(ui: &Ui, c: &Canvas, at: &Strip, sections: &mut Sections) {
    let id = |part: &str| ui.id().with(("lite_strip", part));
    tempo(ui, c, rect(c, at.tempo), &mut sections.tempo);
    let split = &mut sections.split;
    let lit = split.on.then_some(LED_GREEN);
    let resp = button(ui, c, rect(c, at.split), id("split"), "SPLIT", lit);
    let tip = "Splits the keyboard at the key beside. KB ZONE (right click on OCTAVE SHIFT) \
               puts a layer on the left or right part";
    if resp.on_hover_text(tip).clicked() {
        split.toggle();
    }
    let shown = rect(c, at.key[1]);
    c.well(shown, EDGE);
    let ink = if split.on { OLED_FG } else { DIM };
    fit(c, shown, &note_name(split.note()), 9.0, ink);
    for (n, label, step) in [(0, "-", -1), (2, "+", 1)] {
        let resp = button(ui, c, rect(c, at.key[n]), id("key").with(n), label, None);
        let wheel = if resp.hovered() {
            ui.input(|i| i.raw_scroll_delta.y)
        } else {
            0.0
        };
        let resp = resp.on_hover_text("First key of the right part");
        if resp.clicked() {
            split.shift(step);
        } else if wheel != 0.0 {
            split.shift(wheel.signum() as i32);
        }
    }
    let points = split.active();
    let where_ = part(split.piano, points);
    let name = if at.piano[2] > 60.0 { "PIANOS" } else { "PNO" };
    let label = format!("{name} {where_}");
    let lit = (split.on && where_ != "ALL").then_some(LED_ACCENT);
    let resp = button(ui, c, rect(c, at.piano), id("piano"), &label, lit);
    let tip = "Part of the split keyboard the piano channels play on";
    if resp.on_hover_text(tip).clicked() {
        // Choosing a part turns the split on (D317), then round and round.
        let fresh = split.ensure_on();
        let points = split.active();
        let now = if fresh {
            crate::synth::ALL_ZONES
        } else {
            split.piano
        };
        let next = next_zone(now, true, points);
        split.piano = if next == split::joined(now, points) && !fresh {
            crate::synth::ALL_ZONES
        } else {
            next
        };
    }
}

/// Points of mouse travel for one beat. ASSUMED: half of the range in one sweep.
const BEAT: f32 = 3.0;

fn tempo(ui: &Ui, c: &Canvas, r: Rect, tempo: &mut Tempo) {
    let id = ui.id().with("lite_tempo");
    let resp = ui
        .interact(r, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let held = resp.hovered() || resp.dragged();
    let wheel = ui.input(|i| i.raw_scroll_delta.y);
    if resp.clicked() {
        tempo.tap(ui.input(|i| i.time));
    } else if resp.dragged() {
        // The rest of a beat waits for the next frame.
        let rest = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let way = rest - resp.drag_delta().y / BEAT;
        if way.trunc() != 0.0 {
            tempo.turn(way.trunc());
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, way.fract()));
    } else if resp.hovered() && wheel != 0.0 {
        tempo.turn(wheel.signum());
    }
    c.well(r, if held { LED_ACCENT } else { EDGE });
    let text = format!("{:.0} BPM", tempo.bpm);
    fit(c, r, &text, 9.0, OLED_FG);
    resp.on_hover_text(
        "Master Clock: the tempo of arpeggiators, LFOs and delays that follow it\n\
         Click in time to set it, or drag",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_goes_away_with_a_click_on_it() {
        let ctx = egui::Context::default();
        let mut message = Some("broken".to_string());
        let pos = pos2(50.0, 20.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frames = [
            vec![],
            vec![egui::Event::PointerMoved(pos), button(true)],
            vec![button(false)],
        ];
        for events in frames {
            assert!(message.is_some());
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let c = Canvas {
                        p: ui.painter().clone(),
                        origin: pos2(0.0, 0.0),
                        u: 1.0,
                    };
                    error(ui, &c, [0.0, 0.0, 100.0, 40.0], &mut message);
                });
            });
        }
        assert!(message.is_none());
    }
}
