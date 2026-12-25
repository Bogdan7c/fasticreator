//! Значки, описанные таблицами штрихов: форма задаётся данными, рисует один общий код.

pub mod controls;
pub mod library_bar;
pub mod library_tabs;
pub mod timeline_toolbar;
pub mod track_header;
pub mod window_chrome;

use crate::glyph::Glyph;
use crate::icons::{IconKind, IconState};
use crate::timeline_icons::TimelineIconKind;

/// Значок для вида кнопки или заголовка таймлайна, если он описан таблицей штрихов.
pub fn for_timeline_icon(kind: TimelineIconKind) -> Option<&'static Glyph> {
    timeline_toolbar::for_kind(kind).or_else(|| track_header::for_kind(kind))
}

/// Значок для вида `IconKind` в заданном состоянии, если он описан таблицей штрихов.
pub fn for_icon(kind: IconKind, state: IconState) -> Option<&'static Glyph> {
    library_tabs::for_kind(kind, state)
        .or_else(|| window_chrome::for_kind(kind))
        .or_else(|| library_bar::for_kind(kind))
        .or_else(|| controls::for_kind(kind))
}

#[cfg(test)]
mod tests {
    use super::{
        controls, for_icon, for_timeline_icon, library_bar, library_tabs, timeline_toolbar,
        track_header, window_chrome,
    };
    use crate::icons::{IconKind, IconState};
    use crate::timeline_icons::TimelineIconKind as Kind;
    use std::collections::HashSet;

    /// Виды кнопок, чей рисунок целиком задан таблицами: старого кода рисования для них нет.
    const TABLE_KINDS: [Kind; 23] = [
        Kind::Cursor,
        Kind::Split,
        Kind::Delete,
        Kind::Marker,
        Kind::Magnet,
        Kind::Link,
        Kind::Fit,
        Kind::Undo,
        Kind::Redo,
        Kind::SplitLeft,
        Kind::SplitRight,
        Kind::Crop,
        Kind::Mic,
        Kind::Snap,
        Kind::PreviewAxis,
        Kind::ZoomIn,
        Kind::ZoomOut,
        Kind::Film,
        Kind::Lock,
        Kind::Eye,
        Kind::Volume,
        Kind::More,
        Kind::TextTrack,
    ];

    /// Каждый такой вид обязан иметь таблицу: иначе кнопка упала бы в `unreachable!`.
    #[test]
    fn every_table_kind_resolves_to_a_glyph() {
        for kind in TABLE_KINDS {
            assert!(
                for_timeline_icon(kind).is_some(),
                "для {kind:?} нет таблицы штрихов"
            );
        }
    }

    /// Виды значков с таблицами: старого кода рисования для них нет.
    const ICON_TABLE_KINDS: [IconKind; 21] = [
        IconKind::Media,
        IconKind::Audio,
        IconKind::Text,
        IconKind::Stickers,
        IconKind::Graphics,
        IconKind::Effects,
        IconKind::Transitions,
        IconKind::Captions,
        IconKind::Layout,
        IconKind::Keyboard,
        IconKind::Minimize,
        IconKind::Maximize,
        IconKind::Close,
        IconKind::Menu,
        IconKind::Play,
        IconKind::FitFrame,
        IconKind::Search,
        IconKind::Sort,
        IconKind::Filter,
        IconKind::Pause,
        IconKind::Reset,
    ];

    /// Каждый такой вид обязан иметь таблицу, иначе значок упал бы в `unreachable!`.
    #[test]
    fn every_icon_table_kind_resolves_to_a_glyph() {
        for kind in ICON_TABLE_KINDS {
            assert!(
                for_icon(kind, IconState::Rest).is_some(),
                "для {kind:?} нет таблицы штрихов"
            );
        }
    }

    /// Выбранная вкладка берёт залитый значок, если он измерен, а иначе остаётся прежней.
    #[test]
    fn selected_tabs_use_filled_glyphs_when_measured() {
        for kind in [
            IconKind::Media,
            IconKind::Text,
            IconKind::Graphics,
            IconKind::Effects,
            IconKind::Transitions,
            IconKind::Captions,
        ] {
            let rest = for_icon(kind, IconState::Rest).unwrap();
            let active = for_icon(kind, IconState::Active).unwrap();
            assert_ne!(rest.name, active.name, "у {kind:?} нет залитого варианта");
        }
        // У Audio и Stickers выбранное состояние в эталоне не снято: значок остаётся прежним.
        for kind in [IconKind::Audio, IconKind::Stickers] {
            let rest = for_icon(kind, IconState::Rest).unwrap();
            let active = for_icon(kind, IconState::Active).unwrap();
            assert_eq!(rest.name, active.name);
        }
    }

    /// Все значки всех модулей одним списком.
    fn all_glyphs() -> Vec<(&'static str, &'static crate::glyph::Glyph)> {
        timeline_toolbar::ALL
            .iter()
            .chain(controls::ALL)
            .chain(library_bar::ALL)
            .chain(library_tabs::ALL)
            .chain(track_header::ALL)
            .chain(window_chrome::ALL)
            .copied()
            .collect()
    }

    /// Имена значков уникальны: по имени кэшируется маска, одинаковые имена перепутали бы значки.
    #[test]
    fn glyph_names_are_unique() {
        let mut seen = HashSet::new();
        for (name, glyph) in all_glyphs() {
            assert_eq!(name, glyph.name, "ключ списка не совпал с именем значка");
            assert!(
                seen.insert(glyph.name),
                "имя {} встречается дважды",
                glyph.name
            );
        }
    }

    /// Значки непустые и не выходят за свои рамки.
    #[test]
    fn glyphs_are_non_empty_and_inside_their_frames() {
        for (name, glyph) in all_glyphs() {
            assert!(!glyph.points().is_empty(), "значок {name} пуст");
            assert!(glyph.is_within_frame(), "значок {name} выходит за рамку");
        }
    }
}
