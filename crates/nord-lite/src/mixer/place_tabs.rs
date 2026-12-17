//! One tab per bank or folder of the library above the sound list, to look in one at a time (D323).

use crate::catalog::PianoItem;
use crate::patches::PatchItem;
use crate::sources::{Place, Sources};
use egui::{RichText, Ui};
use std::path::{Path, PathBuf};

/// Name of a place on its tab: the bank file or the folder, without the extension.
pub fn name(path: &Path) -> String {
    let stem = path.file_stem().or(path.file_name());
    stem.map_or_else(
        || path.display().to_string(),
        |s| s.to_string_lossy().into(),
    )
}

/// The place `now` names, if it is still in the library.
pub fn find<'a>(sources: &'a Sources, now: Option<&Path>) -> Option<&'a Place> {
    now.and_then(|p| sources.places.iter().find(|place| place.path == p))
}

/// The pianos and the other sounds of `place`, or of the whole library.
pub fn sounds<'a>(
    sources: &'a Sources,
    place: Option<&'a Place>,
) -> (&'a [PianoItem], &'a [PatchItem]) {
    match place {
        Some(p) => (&p.items, &p.patches),
        None => (&sources.items, &sources.patches),
    }
}

/// `All banks` and a tab for each place, when there are two or more; a place that is gone is let
/// go.
pub fn show(ui: &mut Ui, sources: &Sources, now: &mut Option<PathBuf>) {
    if find(sources, now.as_deref()).is_none() {
        *now = None;
    }
    if sources.places.len() < 2 {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let all = RichText::new("All banks").strong();
        ui.selectable_value(now, None, all)
            .on_hover_text("The sounds of every bank and folder of the library");
        for place in &sources.places {
            let count = place.items.len() + place.patches.len();
            let text = format!("{} ({count})", name(&place.path));
            ui.selectable_value(now, Some(place.path.clone()), text)
                .on_hover_text(place.path.display().to_string());
        }
    });
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_is_named_after_its_bank_or_folder_and_shows_only_its_sounds() {
        assert_eq!(
            name(Path::new("C:/banks/Nord Wave 2 Factory.nw2b")),
            "Nord Wave 2 Factory"
        );
        assert_eq!(name(Path::new("C:/sounds/Pianos")), "Pianos");
        let mut s = Sources::default();
        for path in ["a.ns4b", "b.nw2b"] {
            s.places.push(Place {
                path: path.into(),
                items: Vec::new(),
                patches: Vec::new(),
            });
        }
        assert_eq!(
            find(&s, Some(Path::new("b.nw2b"))).map(|p| p.path.clone()),
            Some("b.nw2b".into())
        );
        assert!(find(&s, Some(Path::new("gone.ns4b"))).is_none());
        let wave = find(&s, Some(Path::new("b.nw2b")));
        let (pianos, patches) = sounds(&s, wave);
        assert!(pianos.is_empty() && patches.is_empty());
        assert!(std::ptr::eq(sounds(&s, None).0, s.items.as_slice()));
    }
}
