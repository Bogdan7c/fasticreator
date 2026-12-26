//! Раздел «My effects»: кнопка папки и плитки эффектов, которые не удалось прочитать.
use super::{EffectPlace, LibraryAction};
use crate::{
    config::AppConfig,
    effect_library::{EffectLibrary, OwnEffect},
    theme::shape::{CARD_RADIUS, LARGE_ICON, SMALL_ICON},
    widgets::{
        chrome::{icon_button, report_button_accessibility},
        control::{Availability, Selection, allocate_control},
        icons::{IconKind, draw_icon},
        menu::menu_row,
    },
};
use egui::{Align2, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};
use std::path::Path;

const FOLDER_BUTTON: f32 = 20.0;
const EMPTY: &str = "Effects and .cube LUTs put into this folder appear in the library at once.";

/// Заголовок раздела с кнопкой папки. `is_empty` — показывать пока нечего.
pub(super) fn heading(
    ui: &mut Ui,
    title: &str,
    library: &EffectLibrary,
    is_empty: bool,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let muted = config.theme.text_secondary;
    ui.horizontal(|row| {
        row.colored_label(muted, title);
        let hint = "Open the effects folder";
        let button = icon_button(
            row,
            FOLDER_BUTTON,
            IconKind::Folder,
            muted,
            Selection::Normal,
            hint,
            config,
        );
        if button.clicked() {
            actions.push(LibraryAction::OpenEffectFolder(EffectPlace::Library));
        }
    });
    if let Some(reason) = library.unreadable() {
        let text = format!("The effects folder cannot be read: {reason}");
        ui.colored_label(config.theme.conflict, text);
    } else if is_empty {
        ui.colored_label(muted, EMPTY);
    }
}

/// Плитка папки, в которой пока нет ни одной рабочей версии.
pub(super) fn broken_tile(
    ui: &mut Ui,
    own: &OwnEffect,
    art_size: Vec2,
    label_height: f32,
    config: &AppConfig,
) -> Response {
    let size = art_size + Vec2::new(0.0, label_height);
    let response = allocate_control(ui, size, Sense::click(), Availability::enabled());
    let art = Rect::from_min_size(response.rect.min, art_size);
    let theme = &config.theme;
    let painter = ui.painter_at(response.rect);
    let edge = Stroke::new(1.0, theme.conflict);
    painter.rect(art, CARD_RADIUS, theme.field_bg, edge, StrokeKind::Inside);
    let sign = Rect::from_center_size(art.center(), Vec2::splat(LARGE_ICON));
    draw_icon(&painter, sign, IconKind::Warning, theme.conflict);
    painter.text(
        pos2(art.center().x, art.bottom() + 4.0),
        Align2::CENTER_TOP,
        own.folder(),
        FontId::proportional(10.0),
        theme.text_primary,
    );
    report_button_accessibility(&response, Availability::enabled(), own.folder());
    response
}

/// Знак на плитке: в библиотеке прежняя версия, а с новой что-то не так.
pub(super) fn paint_problem_mark(painter: &egui::Painter, art: Rect, config: &AppConfig) {
    const INSET: f32 = 5.0;
    let center = art.right_top() + egui::vec2(-INSET - SMALL_ICON / 2.0, INSET + SMALL_ICON / 2.0);
    let backing = Rect::from_center_size(center, Vec2::splat(SMALL_ICON + 6.0));
    painter.rect_filled(backing, CARD_RADIUS, config.theme.overlay_bg);
    let sign = Rect::from_center_size(center, Vec2::splat(SMALL_ICON));
    draw_icon(painter, sign, IconKind::Warning, config.theme.conflict);
}

/// Что не так с эффектом из папки. `None` — всё в порядке.
pub(super) fn problem_text(own: &OwnEffect) -> Option<String> {
    let problem = own.problem()?;
    Some(match own.effect() {
        Some(_) => format!(
            "The files have changed, but the new version does not work.\n{}",
            problem.text
        ),
        None => format!("This effect does not work.\n{}", problem.text),
    })
}

/// Строки меню, которые есть только у эффекта из папки.
pub(super) fn menu_rows(
    menu: &mut Ui,
    own: &OwnEffect,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    if own.problem().is_some_and(|problem| problem.can_check_again)
        && menu_row(menu, "Check again", config).clicked()
    {
        actions.push(LibraryAction::CheckEffectAgain {
            folder: own.folder().to_owned(),
        });
        menu.close();
    }
    show_files_row(menu, own.path(), config, actions);
}

/// Строка меню, которая открывает папку `folder`.
pub(super) fn show_files_row(
    menu: &mut Ui,
    folder: &Path,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    if menu_row(menu, "Show files", config).clicked() {
        let place = EffectPlace::Folder(folder.to_owned());
        actions.push(LibraryAction::OpenEffectFolder(place));
        menu.close();
    }
}
