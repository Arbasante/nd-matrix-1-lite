//! The name plate of a channel: what it plays, loads or failed to load.

use super::widgets::{Canvas, DIM};
use crate::memory::NO_ROOM;
use crate::preset::Choice;
use crate::slots::Slot;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Color32, CursorIcon, FontId, Rect, Sense, Ui};
use nord_gui::style::{LED_ACCENT, LED_AMBER, OLED_FG};

/// Name and colour on the name plate.
pub(super) fn name_text(slot: &Slot) -> (&str, Color32) {
    match (&slot.error, slot.current()) {
        (Some(e), None) if e.contains(NO_ROOM) => ("Not enough memory", LED_AMBER),
        (Some(_), None) => ("LOAD FAILED", LED_AMBER),
        (Some(_), Some(Choice { title, .. })) => (title, LED_AMBER),
        (None, Some(Choice { title, .. })) => (title, OLED_FG),
        (None, None) => ("Choose a piano", DIM),
    }
}

/// A dark field with `text`; `true` when it was clicked.
pub(super) fn plate(
    ui: &Ui,
    c: &Canvas,
    r: Rect,
    id: egui::Id,
    (text, color): (&str, Color32),
    tip: String,
) -> bool {
    let resp = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let edge = if resp.hovered() {
        LED_ACCENT
    } else {
        Color32::from_rgb(70, 88, 120)
    };
    c.well(r, edge);
    let font = FontId::proportional(8.0 * c.u);
    let mut job = LayoutJob::simple(text.to_string(), font, color, r.width() - 4.0 * c.u);
    job.halign = Align::Center;
    job.wrap = TextWrapping {
        max_rows: 4,
        ..job.wrap
    };
    let galley = c.p.layout_job(job);
    let top = r.center().y - galley.size().y * 0.5;
    let clip = c.p.with_clip_rect(r.intersect(c.p.clip_rect()));
    clip.galley(egui::pos2(r.center().x, top), galley, color);
    resp.on_hover_text(tip).clicked()
}

/// The field with the piano's name; `true` when it was clicked.
pub(super) fn name_plate(ui: &Ui, c: &Canvas, r: Rect, id: egui::Id, slot: &Slot) -> bool {
    let tip = match (&slot.error, slot.current()) {
        (Some(e), _) => e.clone(),
        (None, Some(Choice { title, .. })) => {
            format!("{title}\nClick to choose another piano or preset")
        }
        (None, None) => "Click to choose a piano".to_string(),
    };
    plate(ui, c, r, id, name_text(slot), tip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npno_file::NpnoLocation;

    #[test]
    fn the_name_plate_tells_empty_loading_and_failed() {
        let mut s = Slot::default();
        assert_eq!(name_text(&s).0, "Choose a piano");
        s.error = Some("broken".into());
        assert_eq!(name_text(&s).0, "LOAD FAILED");
        s.error = crate::memory::check(1 << 40, Some(1 << 30)).err();
        assert_eq!(name_text(&s).0, "Not enough memory");
        let key = NpnoLocation {
            path: "x".into(),
            offset: 0,
            len: 1,
        };
        s.loading = Some(Choice {
            title: "Grand".into(),
            location: key,
            preset: None,
        });
        s.error = None;
        assert_eq!(name_text(&s), ("Grand", OLED_FG));
    }
}
