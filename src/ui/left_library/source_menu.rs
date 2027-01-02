//! Меню карточки материала: способы поставить его в монтаж.

use super::LibraryAction;
use crate::config::AppConfig;
use crate::library::CardKey;
use crate::model::chart::ChartKind;
use crate::model::ids::{MediaId, TableId};
use crate::model::project::{Material, Project, SourceEdit};
use crate::ui::editor_request::{EditorActionRequest, main_chord_of};
use crate::ui::source_color::show_choices;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::menu::{menu_hint_row, menu_marked_row, menu_row, menu_separator};
use crate::workspace::ProxyWish;
use egui::containers::menu::SubMenu;
use egui::{Response, ScrollArea, Ui};
use std::collections::HashMap;

/// Профилей больше двух десятков: в невысоком окне список прокручивается.
const COLOR_LIST_HEIGHT: f32 = 460.0;

/// На месте ли файл материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceFile {
    Present,
    Missing,
}

pub(super) fn show(
    card: &Response,
    key: CardKey,
    file: SourceFile,
    document: &Project,
    wishes: &HashMap<MediaId, ProxyWish>,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    if let CardKey::Table(table) = key {
        table_menu(card, table, config, actions);
        return;
    }
    // Файл, который ещё разбирается, ставить в монтаж нечем.
    let Some(material) = key.material() else {
        return;
    };
    card.context_menu(|menu| {
        for (label, edit) in [
            ("Append to timeline", SourceEdit::Append),
            ("Insert at playhead", SourceEdit::Insert),
            ("Connect above", SourceEdit::Connect),
            ("Overwrite at playhead", SourceEdit::Overwrite),
        ] {
            let hint = main_chord_of(EditorActionRequest::PlaceSource(edit)).unwrap_or_default();
            if menu_hint_row(menu, label, &hint, config)
                .leads_to(&["material.place"])
                .clicked()
            {
                actions.push(LibraryAction::PlaceSource { material, edit });
                menu.close();
            }
        }
        menu_separator(menu, config);
        match material {
            Material::Media(media) => {
                color_menu(menu, media, document, config, actions);
                let wish = wishes.get(&media).copied();
                let wish = wish.unwrap_or(ProxyWish::Automatic);
                proxy_menu(menu, media, wish, document, config, actions);
                if file == SourceFile::Missing
                    && menu_row(menu, "Locate missing file…", config)
                        .leads_to(&["media.source.relink"])
                        .clicked()
                {
                    actions.push(LibraryAction::RelinkSource { media });
                    menu.close();
                }
                if menu_row(menu, "Remove from library", config)
                    .leads_to(&["media.remove"])
                    .clicked()
                {
                    actions.push(LibraryAction::DeleteSource { media });
                    menu.close();
                }
            }
            Material::Compound(compound) => {
                if menu_row(menu, "Open compound clip", config).clicked() {
                    actions.push(LibraryAction::OpenCompound { compound });
                    menu.close();
                }
                if menu_row(menu, "Remove from library", config)
                    .leads_to(&["graphic.remove"])
                    .clicked()
                {
                    actions.push(LibraryAction::DeleteCompound { compound });
                    menu.close();
                }
            }
        }
    });
}

fn table_menu(
    card: &Response,
    table: TableId,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    card.context_menu(|menu| {
        let rows = [
            ("Open table", LibraryAction::OpenTable(table)),
            (
                "Make a chart",
                LibraryAction::CreateChart {
                    kind: ChartKind::Bars,
                    table: Some(table),
                },
            ),
            ("Choose another file…", LibraryAction::RelinkTable(table)),
            ("Remove from library", LibraryAction::DeleteTable(table)),
        ];
        for (label, action) in rows {
            if menu_row(menu, label, config)
                .leads_to(action.leads_to())
                .clicked()
            {
                actions.push(action);
                menu.close();
            }
        }
    });
}

/// Нужна ли файлу лёгкая копия. Копии бывают только у видео.
fn proxy_menu(
    menu: &mut Ui,
    media: MediaId,
    current: ProxyWish,
    document: &Project,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let source = document.media_source(media);
    if !source.is_some_and(|source| source.streams().video) {
        return;
    }
    let row = menu_hint_row(menu, "Proxy", "›", config);
    let shown = SubMenu::new().show(menu, &row, |list| {
        let choices = [
            (ProxyWish::Automatic, "By the settings"),
            (ProxyWish::Always, "Always"),
            (ProxyWish::Never, "Never"),
        ];
        let mut chosen = None;
        for (wish, label) in choices {
            if menu_marked_row(list, label, wish == current, config)
                .leads_to(&["settings.set"])
                .about(["proxies.always", "proxies.never"])
                .clicked()
            {
                chosen = Some(wish);
            }
        }
        chosen
    });
    if let Some(wish) = shown.and_then(|shown| shown.inner) {
        actions.push(LibraryAction::SetProxyWish { media, wish });
        menu.close();
    }
}

/// Профиль цвета файла. Без картинки его не бывает.
fn color_menu(
    menu: &mut Ui,
    media: MediaId,
    document: &Project,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let source = document.media_source(media);
    if !source.is_some_and(|source| source.streams().video) {
        return;
    }
    let row = menu_hint_row(menu, "Color profile", "›", config);
    let shown = SubMenu::new().show(menu, &row, |list| {
        ScrollArea::vertical()
            .max_height(COLOR_LIST_HEIGHT)
            .show(list, |list| show_choices(list, config, document, &[media]))
            .inner
    });
    if let Some(choice) = shown.and_then(|shown| shown.inner) {
        actions.push(LibraryAction::SetSourceColor(choice));
        menu.close();
    }
}
