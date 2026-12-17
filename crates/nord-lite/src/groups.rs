//! Order and groups of the list, the pianos a preset plays, and the steps of the arrow buttons (D313).

use crate::catalog::PianoItem;
use crate::preset::Choice;
use nord_core::piano::PianoCategory;

/// Groups of the presets with one piano, by the type of that piano.
pub const PRESETS: [&str; 6] = [
    "Grand presets",
    "Upright presets",
    "Electric presets",
    "Clav presets",
    "Digital presets",
    "Misc presets",
];

/// Pianos by type and then by name, then the presets the same way, the layered ones last.
pub fn sort(items: &mut [PianoItem]) {
    items.sort_by_cached_key(|i| {
        let layers = i.preset.as_ref().map_or(0, |p| match p.of_program {
            true => usize::MAX,
            false => p.parts.len(),
        });
        let kind = i.category.filter(|_| layers < 2);
        let kind = kind.map_or(usize::MAX, PianoCategory::index);
        (layers, kind, i.title.to_lowercase())
    });
}

/// Finds the pianos of every preset among the pianos of the list, and with them its type.
pub fn resolve(items: &mut [PianoItem]) {
    let pianos: Vec<PianoItem> = items
        .iter()
        .filter(|i| i.preset.is_none())
        .cloned()
        .collect();
    for item in items {
        let Some(preset) = &mut item.preset else {
            continue;
        };
        preset.resolve(pianos.iter().map(|p| (p.stem.as_str(), &p.location)));
        let first = preset.parts.first().and_then(|p| p.piano.as_ref());
        let first = pianos.iter().find(|p| Some(&p.location) == first);
        item.category = first.and_then(|p| p.category);
    }
}

/// The sound after `now` in its group of the list, or before it, round and round; the first or the
/// last of the list when `now` is not in it. Presets that cannot play are passed over.
pub fn neighbour<'a>(
    items: &'a [PianoItem],
    now: Option<&Choice>,
    forward: bool,
) -> Option<&'a PianoItem> {
    let at = now.and_then(|c| {
        let exact = items.iter().find(|i| i.location == c.location);
        exact.or_else(|| items.iter().find(|i| i.is(c)))
    });
    let group: Vec<&PianoItem> = items
        .iter()
        .filter(|i| i.is_playable() && at.is_none_or(|a| a.type_label() == i.type_label()))
        .collect();
    let from = at.and_then(|a| group.iter().position(|i| std::ptr::eq(*i, a)));
    let n = group.len();
    let next = match (from, forward) {
        (_, _) if n == 0 => return None,
        (Some(i), true) => (i + 1) % n,
        (Some(i), false) => (i + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    Some(group[next])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{bank_folder, is_sound_file, scan};
    use crate::fixture::{npno, preset, StrokeSpec, TempDir};
    use std::path::PathBuf;

    fn piano(name: &str, category: u16) -> Vec<u8> {
        npno(name, category, 1, &[StrokeSpec::default()])
    }

    fn titles(items: &[PianoItem]) -> Vec<(&str, &str)> {
        items
            .iter()
            .map(|i| (i.type_label(), i.title.as_str()))
            .collect()
    }

    /// A bank with three pianos, two presets of one piano, a layered one and a broken one.
    fn bank(tag: &str) -> Vec<PianoItem> {
        let dir = TempDir::new(tag);
        dir.write("Piano/Grand/Big  Grand.npno", &piano("G", 0));
        dir.write("Piano/Electric/EP One.npno", &piano("E", 2));
        dir.write("Piano/Electric/EP Two.npno", &piano("F", 2));
        for (name, parts) in [
            ("Dream", &[("Big  Grand", 0.9, 0), ("EP One", 0.4, 1)][..]),
            ("Night", &[("EP One", 1.0, 0)]),
            ("Alley", &[("EP Two", 1.0, 0)]),
            ("Lost", &[("Nowhere", 1.0, 0)]),
        ] {
            dir.write(&format!("Piano Preset/Bank 1/{name}.ns4n"), &preset(parts));
        }
        dir.write("Piano Preset/Bank 1/Cut.ns4n", b"CBIN\x01\0\0\0ns4n");
        let at = dir.path().join("Piano Preset/Bank 1/Dream.ns4n");
        assert!(is_sound_file(&at));
        assert_eq!(bank_folder(&at), dir.path());
        let mut items = scan(dir.path()).expect("scan");
        resolve(&mut items);
        sort(&mut items);
        items
    }

    #[test]
    fn presets_follow_the_pianos_grouped_by_what_they_play() {
        let items = bank("group-list");
        let want = [
            ("Grand", "Big Grand"),
            ("Electric", "EP One"),
            ("Electric", "EP Two"),
            ("Electric presets", "Alley"),
            ("Electric presets", "Night"),
            ("Other presets", "Lost"),
            ("Layered presets", "Dream"),
        ];
        assert_eq!(titles(&items), want);
        let silent: Vec<_> = items.iter().filter(|i| !i.is_playable()).collect();
        assert!(silent.len() == 1 && silent[0].title == "Lost");
        let dream = items[6].choice().pianos().expect("two pianos");
        assert_eq!(
            dream,
            [items[0].location.clone(), items[1].location.clone()]
        );
        for c in PianoCategory::ALL {
            assert_eq!(PRESETS[c.index()], format!("{} presets", c.label()));
        }
    }

    #[test]
    fn the_arrows_stay_in_the_group_and_go_round() {
        let items = bank("group-step");
        let step = |from: Option<usize>, forward| {
            let now = from.map(|i| items[i].choice());
            neighbour(&items, now.as_ref(), forward).map(|i| i.title.as_str())
        };
        assert_eq!(step(Some(1), true), Some("EP Two"));
        assert_eq!(step(Some(2), true), Some("EP One"));
        assert_eq!(step(Some(1), false), Some("EP Two"));
        assert_eq!(step(Some(4), true), Some("Alley"));
        assert_eq!(step(Some(0), true), Some("Big Grand"));
        assert_eq!(step(Some(5), true), None, "nothing in that group plays");
        assert_eq!(step(None, true), Some("Big Grand"));
        assert_eq!(step(None, false), Some("Dream"));
        // The same piano from a copy of the bank elsewhere.
        let mut away = items[1].choice();
        away.location.path = "usb/EP One.npno".into();
        let next = neighbour(&items, Some(&away), true);
        assert_eq!(next.map(|i| i.title.as_str()), Some("EP Two"));
        assert!(neighbour(&[], None, true).is_none());
    }

    /// The vendor bank, when it is there (`NS4_FACTORY_BACKUP`): nothing to check otherwise.
    #[test]
    fn every_preset_of_the_factory_bank_finds_its_pianos() {
        let Some(path) = std::env::var_os("NS4_FACTORY_BACKUP").map(PathBuf::from) else {
            return;
        };
        let mut items = scan(&path).expect("the bank");
        resolve(&mut items);
        sort(&mut items);
        let presets = items
            .iter()
            .filter(|i| i.preset.as_ref().is_some_and(|p| !p.of_program));
        assert_eq!(
            (
                items.iter().filter(|i| i.preset.is_none()).count(),
                presets.count()
            ),
            (38, 96)
        );
        let silent = items.iter().find(|i| !i.is_playable());
        assert_eq!(silent.map(|i| &i.title), None);
        for i in &items {
            println!("{}: {}", i.type_label(), i.title);
        }
    }
}
