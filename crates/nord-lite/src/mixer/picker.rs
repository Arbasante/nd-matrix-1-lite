//! The sound list that opens from the name of a channel or from the organ and synth panels:
//! everything that can be loaded, by type, and the buttons that add more. Made for the stage: large rows, two columns, one click (D311).

use super::widgets::RED;
use super::{patch_list, place_tabs};
use crate::catalog::PianoItem;
use crate::library;
use crate::patches::PatchKind;
use crate::slots::Slots;
use crate::sources::Sources;
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Order, Rect, RichText, ScrollArea, Sense,
    Ui,
};
use nord_gui::audio::AudioHandle;
use nord_gui::style::{LED_ACCENT, OLED_FG};

/// Largest size of the list in points. ASSUMED: two columns with the longest vendor piano names,
/// and most of a full vendor bank (38 pianos) without scrolling.
const WIDTH: f32 = 600.0;
const HEIGHT: f32 = 520.0;
/// Height of a row. ASSUMED: easy to hit with a finger or in a hurry.
const ROW: f32 = 27.0;
pub(super) const GAP: f32 = 6.0;

/// The open list.
pub struct Picker {
    pub channel: usize,
    /// The channel holds the synth (D324).
    pub synth_here: bool,
    /// The page that is open; `None`: the pianos.
    page: Option<PatchKind>,
    /// The page it opened with: where the click came from.
    start: Option<PatchKind>,
    /// Bank and type of the other pages.
    filter: patch_list::Filter,
    search: String,
    /// Only the sounds of this bank or folder (D323).
    place: Option<std::path::PathBuf>,
    /// Only this type of piano.
    kind: Option<&'static str>,
    /// The search field takes the keyboard in the first frame, and the click that opened the list
    /// does not close it.
    fresh: bool,
}

/// `true` when the title or type of `item` holds every searched word.
fn matches(item: &PianoItem, search: &str) -> bool {
    let text = format!("{} {}", item.title, item.type_label()).to_lowercase();
    let words = search.to_lowercase();
    words.split_whitespace().all(|w| text.contains(w))
}

/// One row with `size` at its right end; `true` when it was clicked.
pub(super) fn line(ui: &mut Ui, title: &str, size: &str, width: f32, here: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    if !ui.is_rect_visible(r) {
        return false;
    }
    let (fill, ink) = match (here, resp.hovered()) {
        (true, _) => (LED_ACCENT, Color32::BLACK),
        (false, true) => (Color32::from_rgb(52, 70, 102), Color32::WHITE),
        (false, false) => (Color32::from_rgb(28, 38, 58), OLED_FG),
    };
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 4.0, fill);
    let left = r.left_center() + vec2(8.0, 0.0);
    let font = FontId::proportional(14.0);
    p.text(left, Align2::LEFT_CENTER, title, font, ink);
    let right = r.right_center() - vec2(8.0, 0.0);
    let font = FontId::proportional(10.0);
    p.text(
        right,
        Align2::RIGHT_CENTER,
        size,
        font,
        ink.gamma_multiply(0.7),
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// One piano; `true` when it was clicked.
fn row(ui: &mut Ui, item: &PianoItem, width: f32, here: bool) -> bool {
    let size = match &item.preset {
        None => format!("{:.0} MB", item.megabytes()),
        Some(_) if !item.is_playable() => "piano missing".to_string(),
        Some(p) if p.parts.len() > 1 => "2 pianos".to_string(),
        Some(_) => "preset".to_string(),
    };
    line(ui, &item.title, &size, width, here)
}

impl Picker {
    pub fn new(channel: usize) -> Self {
        Self {
            channel,
            synth_here: false,
            page: None,
            start: None,
            filter: Default::default(),
            search: String::new(),
            kind: None,
            place: None,
            fresh: true,
        }
    }

    /// The list with the page of `kind` open; its pianos go to `channel`.
    pub fn with_page(channel: usize, kind: PatchKind) -> Self {
        Self {
            page: Some(kind),
            start: Some(kind),
            ..Self::new(channel)
        }
    }

    /// Draws the list over the mixer, near `anchor`; `false` when it is done.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        anchor: Rect,
        sources: &mut Sources,
        slots: &mut Slots,
        audio: &AudioHandle,
    ) -> bool {
        let screen = ctx.screen_rect().shrink(6.0);
        let frame = vec2(14.0, 14.0);
        let size = vec2(WIDTH, HEIGHT).min(screen.size() - frame);
        let room = screen.max - size - frame;
        let at = pos2(
            (anchor.center().x - size.x * 0.5)
                .min(room.x)
                .max(screen.left()),
            (anchor.center().y - size.y * 0.5)
                .min(room.y)
                .max(screen.top()),
        );
        let mut done = false;
        let area = egui::Area::new(egui::Id::new("lite_picker"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(size.x);
                    ui.set_height(size.y);
                    done = self.contents(ui, sources, slots, audio);
                });
            });
        // A menu of the list lies outside of it.
        let menu = ctx.memory(|m| m.any_popup_open());
        let outside = area.response.clicked_elsewhere() && !self.fresh && !menu;
        self.fresh = false;
        !(done || outside || ctx.input(|i| i.key_pressed(Key::Escape)))
    }

    /// `true` when the list is done.
    fn contents(
        &mut self,
        ui: &mut Ui,
        sources: &mut Sources,
        slots: &mut Slots,
        audio: &AudioHandle,
    ) -> bool {
        let mut done = self.head(ui, sources, slots, audio);
        place_tabs::show(ui, sources, &mut self.place);
        self.pages(ui, sources);
        let error = slots.slots[self.channel].error.as_ref();
        if let Some(e) = error.or(sources.error.as_ref()) {
            ui.colored_label(RED, e);
        }
        egui::TopBottomPanel::bottom("lite_picker_add")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    library::add_buttons(ui, sources, Some(self.channel));
                    let mut with = !slots.keep_effects;
                    ui.checkbox(&mut with, "Preset effects").on_hover_text(
                        "A preset also sets the layer effects, which all channels with FX on share",
                    );
                    slots.keep_effects = !with;
                });
                ui.horizontal(|ui| {
                    library::clear_button(ui, sources);
                    ui.collapsing(format!("Folders ({})", sources.places.len()), |ui| {
                        library::places(ui, sources);
                    });
                });
            });
        if sources.is_scanning() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the sounds...");
            });
        }
        let place = place_tabs::find(sources, self.place.as_deref());
        let (items, patches) = place_tabs::sounds(sources, place);
        done |= match self.page {
            None => {
                self.kinds(ui, items);
                self.list(ui, items, slots)
            }
            Some(kind) => {
                let filter = (self.search.as_str(), &mut self.filter);
                let chosen = patch_list::show(ui, kind, filter, patches, &sources.playing);
                let done = chosen.is_some();
                if done {
                    sources.chosen = chosen;
                    // From a channel, a synth or a program plays on that channel (D324).
                    sources.chosen_for = self.start.is_none().then_some(self.channel);
                }
                // A sample picked from the synth's own name plays as the whole synth (D321).
                sources.whole_synth =
                    done && kind == PatchKind::Sample && self.start == Some(PatchKind::Synth);
                // From a channel, a sample plays on that channel (D322).
                let sample = sources
                    .chosen
                    .as_ref()
                    .filter(|c| c.kind == PatchKind::Sample);
                if let (None, Some(chosen)) = (self.start, sample) {
                    slots.request(self.channel, &channel_item(chosen));
                    sources.chosen = None;
                }
                done
            }
        };
        done
    }

    /// Buttons for the pages, each with the number of sounds on it.
    fn pages(&mut self, ui: &mut Ui, sources: &Sources) {
        let place = place_tabs::find(sources, self.place.as_deref());
        let (items, patches) = place_tabs::sounds(sources, place);
        ui.horizontal(|ui| {
            let big = |text: String| RichText::new(text).size(13.0).strong();
            let pianos = big(format!("Pianos {}", items.len()));
            ui.selectable_value(&mut self.page, None, pianos)
                .on_hover_text("Pianos and piano presets: a click loads one into the channel");
            for kind in PatchKind::ALL {
                let n = patches.iter().filter(|i| i.kind == kind).count();
                let text = big(format!("{} {n}", patch_list::label(kind)));
                ui.selectable_value(&mut self.page, Some(kind), text)
                    .on_hover_text(patch_list::tip(kind));
            }
        });
        ui.separator();
    }

    /// Channel, search field, the button that leaves the page's place empty, and the cross.
    fn head(
        &mut self,
        ui: &mut Ui,
        sources: &mut Sources,
        slots: &mut Slots,
        audio: &AudioHandle,
    ) -> bool {
        let mut done = false;
        ui.horizontal(|ui| {
            let name = format!("Channel {}", self.channel + 1);
            ui.label(RichText::new(name).size(16.0).strong());
            let field = egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search")
                .desired_width(180.0);
            let field = ui.add(field);
            if self.fresh {
                field.request_focus();
            }
            match self.page.map(empty_label) {
                None => {
                    let full = slots.slots[self.channel].current().is_some();
                    let label = if self.synth_here { "Empty" } else { "No piano" };
                    let none = ui.add_enabled(full || self.synth_here, egui::Button::new(label));
                    if none.on_hover_text("Leaves this channel empty").clicked() {
                        slots.clear(self.channel, audio);
                        if self.synth_here {
                            sources.emptied = Some(PatchKind::Synth);
                        }
                        done = true;
                    }
                }
                Some(Some((label, tip))) => {
                    if ui.button(label).on_hover_text(tip).clicked() {
                        sources.emptied = self.page;
                        done = true;
                    }
                }
                Some(None) => {}
            }
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(right, |ui| done |= ui.button("Close").clicked());
        });
        done
    }

    /// Buttons for the types that are there.
    fn kinds(&mut self, ui: &mut Ui, items: &[PianoItem]) {
        let mut kinds: Vec<&'static str> = items.iter().map(PianoItem::type_label).collect();
        kinds.dedup();
        if self.kind.is_some_and(|k| !kinds.contains(&k)) {
            self.kind = None;
        }
        if kinds.len() < 2 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let all = format!("All ({})", items.len());
            ui.selectable_value(&mut self.kind, None, all);
            for kind in kinds {
                ui.selectable_value(&mut self.kind, Some(kind), kind);
            }
        });
    }

    /// The pianos; `true` when one was chosen.
    fn list(&self, ui: &mut Ui, items: &[PianoItem], slots: &mut Slots) -> bool {
        let shown = |i: &&PianoItem| {
            self.kind.is_none_or(|k| k == i.type_label()) && matches(i, &self.search)
        };
        let found: Vec<&PianoItem> = items.iter().filter(shown).collect();
        if found.is_empty() {
            ui.label(if items.is_empty() {
                "No pianos yet: open a file, or add a folder or a bank below."
            } else {
                "No piano matches the search."
            });
        }
        let mut chosen = None;
        if found.len() == 1 && ui.input(|i| i.key_pressed(Key::Enter)) {
            chosen = found.first().copied();
        }
        let scroll = ScrollArea::vertical().auto_shrink(false);
        scroll.show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 4.0);
            let width = (ui.available_width() - GAP) * 0.5;
            for group in found.chunk_by(|a, b| a.type_label() == b.type_label()) {
                let head = RichText::new(group[0].type_label().to_uppercase());
                ui.label(head.small().strong().color(LED_ACCENT));
                for pair in group.chunks(2) {
                    ui.horizontal(|ui| {
                        for item in pair {
                            let here = slots.slots[self.channel].holds(&item.location);
                            if row(ui, item, width, here) {
                                chosen = Some(*item);
                            }
                        }
                    });
                }
            }
        });
        if let Some(item) = chosen {
            slots.request(self.channel, item);
        }
        chosen.is_some()
    }
}
/// A sample of the library as a sound for a LIVE channel (D322).
pub fn channel_item(sample: &crate::patches::PatchItem) -> PianoItem {
    PianoItem {
        title: sample.title.clone(),
        stem: sample.stem.clone(),
        preset: None,
        category: None,
        location: sample.location.clone(),
    }
}

/// The button that leaves the place of a page empty, with its tip; programs have none (D320).
pub fn empty_label(kind: PatchKind) -> Option<(&'static str, &'static str)> {
    match kind {
        PatchKind::Organ => Some(("No organ", "Leaves the organ empty and switched off")),
        PatchKind::Synth => Some((
            "No synth",
            "Leaves the synth empty and switched off, samples too",
        )),
        PatchKind::Sample => Some((
            "No sample",
            "Takes the sample off the synth layer that is being edited",
        )),
        PatchKind::Program => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::scan_all;
    use crate::fixture::{npno, StrokeSpec, TempDir};
    use nord_core::render_opts::FirmwareOptions;

    fn sources(dir: &TempDir) -> Sources {
        let strokes = [StrokeSpec::default()];
        dir.write("White Grand XL.npno", &npno("W", 0, 1, &strokes));
        dir.write("EP1 Deep.npno", &npno("E", 2, 1, &strokes));
        let mut s = Sources::default();
        let synth = |kind: u8| [&b"CBIN\x01\0\0\0ns4y\0\0\0\0"[..], &[kind, 0, 0, 0]].concat();
        dir.write("Synth Preset/Bank 1/Wide Pad.ns4y", &synth(46));
        dir.write("Synth Preset/Bank 2/Solo.ns4y", &synth(6));
        let all = scan_all(dir.path()).expect("scan");
        (s.items, s.patches) = (all.pianos, all.patches);
        s
    }

    #[test]
    fn search_matches_every_word_in_title_or_type() {
        let dir = TempDir::new("search");
        let s = sources(&dir);
        let find = |text: &str| -> Vec<&str> {
            let hits = s.items.iter().filter(|i| matches(i, text));
            hits.map(|i| i.title.as_str()).collect()
        };
        assert_eq!(find("").len(), 2);
        assert_eq!(find("xl white"), ["White Grand XL"]);
        assert_eq!(find("electric"), ["EP1 Deep"]);
        assert!(find("grand deep").is_empty());
    }

    /// Shows a list for channel 5 and clicks the text starting with `label`, or beside the list.
    /// Returns whether the list is still open.
    fn click(src: &mut Sources, slots: &mut Slots, label: Option<&str>) -> bool {
        click_in(Picker::new(5), src, slots, label)
    }

    fn click_in(
        mut picker: Picker,
        src: &mut Sources,
        slots: &mut Slots,
        label: Option<&str>,
    ) -> bool {
        let ctx = egui::Context::default();
        let (audio, _rx) = AudioHandle::new();
        let mut open = true;
        let mut run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
                events,
                ..Default::default()
            };
            let anchor = Rect::from_min_size(pos2(400.0, 200.0), vec2(50.0, 30.0));
            let out = ctx.run(input, |ctx| {
                open = open && picker.show(ctx, anchor, src, slots, &audio);
            });
            (out, open)
        };
        for _ in 0..3 {
            assert!(run(vec![]).1, "stays open");
        }
        let (out, _) = run(vec![]);
        let at = label.map_or(pos2(5.0, 490.0), |label| {
            let hit = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with(label) => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            });
            hit.expect("the row")
        });
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(vec![egui::Event::PointerMoved(at), button(true)]);
        run(vec![button(false)]).1
    }

    #[test]
    fn a_click_loads_the_row_into_the_channel_and_closes_the_list() {
        let dir = TempDir::new("pick");
        let mut src = sources(&dir);
        let mut slots = Slots::new(FirmwareOptions::default());
        assert!(!click(&mut src, &mut slots, Some("EP1")));
        assert!(slots.slots[5].holds(&src.items[1].location));
        assert!(slots.slots[4].current().is_none());
        assert!(!click(&mut src, &mut slots, Some("No piano")));
        assert!(slots.slots[5].current().is_none());
        assert!(!click(&mut src, &mut slots, None), "a click beside it");
        assert!(click(&mut src, &mut slots, Some("Electric")), "a type");
        assert!(click(&mut src, &mut slots, Some("Folders")), "the places");
        assert!(click(&mut src, &mut slots, Some("Synths 2")), "a page");
        assert!(!click(&mut src, &mut slots, Some("Close")));
    }

    #[test]
    fn the_other_pages_hand_the_chosen_sound_on_and_leave_the_channels_alone() {
        let dir = TempDir::new("pick-synth");
        let mut src = sources(&dir);
        let mut slots = Slots::new(FirmwareOptions::default());
        let page = || Picker::with_page(5, PatchKind::Synth);
        assert!(click_in(page(), &mut src, &mut slots, Some("Bank 2")));
        assert!(
            click_in(page(), &mut src, &mut slots, Some("Lead")),
            "a type"
        );
        assert!(src.take_chosen().is_none());
        assert!(!click_in(page(), &mut src, &mut slots, Some("Wide Pad")));
        assert_eq!(src.take_chosen().expect("chosen").title, "Wide Pad");
        assert!(slots.slots.iter().all(|s| s.current().is_none()));
        src.places.push(crate::sources::Place {
            path: dir.path().into(),
            items: Vec::new(),
            patches: Vec::new(),
        });
        assert!(click_in(
            page(),
            &mut src,
            &mut slots,
            Some("Clear library")
        ));
        assert_eq!(src.patches.len(), 2, "the first click only asks");
    }

    #[test]
    fn every_page_but_the_programs_can_leave_its_place_empty() {
        let dir = TempDir::new("pick-empty");
        let mut src = sources(&dir);
        let mut slots = Slots::new(FirmwareOptions::default());
        for kind in [PatchKind::Organ, PatchKind::Synth, PatchKind::Sample] {
            let (label, _) = empty_label(kind).expect("a button");
            let page = Picker::with_page(5, kind);
            assert!(!click_in(page, &mut src, &mut slots, Some(label)), "closes");
            assert_eq!(src.take_emptied(), Some(kind));
            assert!(src.take_chosen().is_none());
        }
        assert!(empty_label(PatchKind::Program).is_none());
    }

    #[test]
    fn a_sample_from_the_synth_name_is_the_whole_synth_and_from_its_layer_only_the_layer() {
        let dir = TempDir::new("pick-sample");
        let mut src = sources(&dir);
        dir.write("Samp Lib/Wind/Flute 4.1.nsmp4", b"");
        let all = scan_all(dir.path()).expect("scan");
        src.patches = all.patches;
        let mut slots = Slots::new(FirmwareOptions::default());
        for (start, whole) in [(PatchKind::Synth, true), (PatchKind::Sample, false)] {
            let mut picker = Picker::with_page(5, start);
            picker.page = Some(PatchKind::Sample);
            assert!(!click_in(picker, &mut src, &mut slots, Some("Flute")));
            assert_eq!(src.whole_synth, whole, "opened from {start:?}");
            assert_eq!(src.take_chosen().expect("chosen").kind, PatchKind::Sample);
        }
        assert!(slots.slots.iter().all(|s| s.current().is_none()));
        // Opened from channel 5 and turned to the samples, the sample loads into the channel.
        let mut picker = Picker::new(5);
        picker.page = Some(PatchKind::Sample);
        assert!(!click_in(picker, &mut src, &mut slots, Some("Flute")));
        assert!(src.take_chosen().is_none() && !src.whole_synth);
        let flute = &src
            .patches
            .iter()
            .find(|p| p.kind == PatchKind::Sample)
            .expect("flute");
        assert!(slots.slots[5].holds(&flute.location));
    }

    /// The texts the list draws in its fourth frame.
    fn texts(mut picker: Picker, src: &mut Sources, slots: &mut Slots) -> Vec<String> {
        let ctx = egui::Context::default();
        let (audio, _rx) = AudioHandle::new();
        let mut shown = Vec::new();
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
                ..Default::default()
            };
            let anchor = Rect::from_min_size(pos2(400.0, 200.0), vec2(50.0, 30.0));
            let out = ctx.run(input, |ctx| {
                picker.show(ctx, anchor, src, slots, &audio);
            });
            let text = |s: &egui::epaint::ClippedShape| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            };
            shown = out.shapes.iter().filter_map(text).collect();
        }
        shown
    }

    #[test]
    fn with_two_banks_a_tab_of_each_shows_only_its_sounds() {
        let (a, b) = (TempDir::new("tab-a"), TempDir::new("tab-b"));
        let mut src = Sources::default();
        let synth = |kind: u8| [&b"CBIN\x01\0\0\0ns4y\0\0\0\0"[..], &[kind, 0, 0, 0]].concat();
        a.write("Synth Preset/Bank 1/Wide Pad.ns4y", &synth(46));
        b.write("Synth Preset/Bank 1/Solo.ns4y", &synth(6));
        for dir in [&a, &b] {
            let all = scan_all(dir.path()).expect("scan");
            src.places.push(crate::sources::Place {
                path: dir.path().into(),
                items: all.pianos,
                patches: all.patches,
            });
        }
        src.patches = src.places.iter().flat_map(|p| p.patches.clone()).collect();
        let mut slots = Slots::new(FirmwareOptions::default());
        let has = |texts: &[String], word: &str| texts.iter().any(|t| t.starts_with(word));
        let all = texts(Picker::with_page(5, PatchKind::Synth), &mut src, &mut slots);
        assert!(has(&all, "All banks") && has(&all, "Wide Pad") && has(&all, "Solo"));
        let mut only_b = Picker::with_page(5, PatchKind::Synth);
        only_b.place = Some(b.path().into());
        let shown = texts(only_b, &mut src, &mut slots);
        assert!(has(&shown, "Solo") && !has(&shown, "Wide Pad"), "{shown:?}");
        assert!(
            has(&shown, "Synths 1"),
            "the page counts the bank: {shown:?}"
        );
        // One bank alone needs no tabs.
        src.places.truncate(1);
        let one = texts(Picker::with_page(5, PatchKind::Synth), &mut src, &mut slots);
        assert!(!has(&one, "All banks"));
    }
}
