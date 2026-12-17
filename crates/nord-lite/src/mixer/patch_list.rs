//! The organ, synth, sample and program pages of the sound list (D314).

use super::picker::{line, GAP};
use crate::patches::{PatchItem, PatchKind};
use egui::{vec2, Key, RichText, ScrollArea, Ui};
use nord_gui::style::LED_ACCENT;

/// Name of the page on its button.
pub fn label(kind: PatchKind) -> &'static str {
    match kind {
        PatchKind::Organ => "Organs",
        PatchKind::Synth => "Synths",
        PatchKind::Sample => "Samples",
        PatchKind::Program => "Programs",
    }
}

/// What a click does, for the tooltip of the page button.
pub fn tip(kind: PatchKind) -> &'static str {
    match kind {
        PatchKind::Organ => "Organ presets: a click plays one on the organ",
        PatchKind::Synth => "Synth presets: a click plays one on the synth",
        PatchKind::Sample => {
            "Sampled instruments: a click puts one on the synth layer that is being edited"
        }
        PatchKind::Program => {
            "Whole programs: a click sets the organ, the synth, the split, the tempo and piano channel 1"
        }
    }
}

/// `true` when the title, bank or type of `item` holds every searched word.
fn matches(item: &PatchItem, search: &str) -> bool {
    let sort = item.sort_of_sound().unwrap_or_default();
    let text = format!("{} {} {sort}", item.title, item.group).to_lowercase();
    let words = search.to_lowercase();
    words.split_whitespace().all(|w| text.contains(w))
}

/// What of the page is shown.
#[derive(Default)]
pub struct Filter {
    bank: Option<String>,
    /// Pad, Lead, Bass ...
    sort: Option<&'static str>,
}

/// Buttons `All` and one for each of `names`; a choice that is gone is let go.
fn choices<T: Clone + PartialEq + AsRef<str>>(
    ui: &mut Ui,
    (count, names): (usize, &[T]),
    now: &mut Option<T>,
) {
    if now.as_ref().is_some_and(|n| !names.contains(n)) {
        *now = None;
    }
    if names.len() < 2 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.selectable_value(now, None, format!("All ({count})"));
        for name in names {
            ui.selectable_value(now, Some(name.clone()), name.as_ref());
        }
    });
}

/// The page of `kind` with the sounds of `patches`; `playing` are marked. Returns the sound chosen.
pub fn show(
    ui: &mut Ui,
    kind: PatchKind,
    (search, filter): (&str, &mut Filter),
    patches: &[PatchItem],
    playing: &[PatchItem],
) -> Option<PatchItem> {
    let all: Vec<&PatchItem> = patches.iter().filter(|i| i.kind == kind).collect();
    let mut sorts: Vec<&str> = all.iter().filter_map(|i| i.sort_of_sound()).collect();
    sorts.sort_unstable();
    sorts.dedup();
    choices(ui, (all.len(), &sorts), &mut filter.sort);
    let mut banks: Vec<String> = all.iter().map(|i| i.group.clone()).collect();
    banks.dedup();
    // Dozens of them would leave no room for the sounds.
    let room = ui.available_height() * 0.3;
    ScrollArea::vertical()
        .id_salt(("banks", kind))
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| choices(ui, (all.len(), &banks), &mut filter.bank));
    ui.separator();
    let shown = |i: &&&PatchItem| {
        filter.bank.as_ref().is_none_or(|b| *b == i.group)
            && (filter.sort.is_none() || filter.sort == i.sort_of_sound())
            && matches(i, search)
    };
    let found: Vec<&PatchItem> = all.iter().filter(shown).copied().collect();
    if found.is_empty() {
        ui.label(if all.is_empty() {
            "Nothing here yet: add a bank or a folder below."
        } else {
            "Nothing matches the search."
        });
    }
    let mut chosen = None;
    if found.len() == 1 && ui.input(|i| i.key_pressed(Key::Enter)) {
        chosen = found.first().copied();
    }
    let scroll = ScrollArea::vertical().auto_shrink(false).id_salt(kind);
    scroll.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, 4.0);
        let width = (ui.available_width() - GAP) * 0.5;
        for group in found.chunk_by(|a, b| a.group == b.group) {
            let head = RichText::new(group[0].group.to_uppercase());
            ui.label(head.small().strong().color(LED_ACCENT));
            for pair in group.chunks(2) {
                ui.horizontal(|ui| {
                    for item in pair {
                        let here = playing.iter().any(|p| p.same(item));
                        let size = match kind {
                            PatchKind::Sample => {
                                format!("{:.1} MB", item.location.len as f32 / 1e6)
                            }
                            _ => item.sort_of_sound().unwrap_or_default().to_string(),
                        };
                        if line(ui, &item.title, &size, width, here) {
                            chosen = Some(*item);
                        }
                    }
                });
            }
        }
    });
    chosen.cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npno_file::NpnoLocation;

    #[test]
    fn search_looks_at_title_and_bank_and_every_page_has_its_own_name() {
        let location = NpnoLocation {
            path: "b".into(),
            offset: 0,
            len: 1,
        };
        let i = PatchItem::new("Samp Lib/Brass_Solo/Soft Horn.nsmp4", location).expect("patch");
        assert!(matches(&i, "horn brass") && matches(&i, "") && !matches(&i, "horn choir"));
        let pad = PatchItem { category: 46, ..i };
        assert!(matches(&pad, "pad horn") && !matches(&pad, "lead"));
        for (n, kind) in PatchKind::ALL.into_iter().enumerate() {
            assert!(!tip(kind).is_empty());
            let others = &PatchKind::ALL[n + 1..];
            assert!(others.iter().all(|k| label(*k) != label(kind)));
        }
    }
}
