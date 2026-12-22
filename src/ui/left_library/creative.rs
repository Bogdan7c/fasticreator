//! Плитки каталога: титры, эффекты, цвет и переходы.
//!
//! Нажатие превращается в [`LibraryAction`]; к какому клипу его применить, решает приложение.

use super::{LibraryAction, labelled_icon_button, tile_art};
use crate::config::AppConfig;
use crate::library::{CreativeEntry, catalog};
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::effects::EffectSettings;
use crate::state::UiState;
use crate::theme::shape::CARD_RADIUS;
use crate::title_styles::TitleStyles;
use crate::widgets::chrome::report_button_accessibility;
use crate::widgets::control::{Availability, allocate_control};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_row;
use egui::{
    Align2, FontId, LayerId, Order, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

/// Уже плитка не бывает; лишняя ширина панели делится между плитками поровну.
const MIN_TILE_WIDTH: f32 = 92.0;
const ART_RATIO: f32 = 54.0 / 92.0;
const LABEL_HEIGHT: f32 = 20.0;
const GAP: f32 = 8.0;
const GHOST_OFFSET: Vec2 = Vec2::new(12.0, 12.0);
const GHOST_SCALE: f32 = 0.7;

/// Рисует каталог вкладки. `false` — у вкладки каталога нет, её рисуют карточки файлов.
pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) -> bool {
    let groups = catalog(state.library.tab, &state.title_styles);
    if groups.is_empty() {
        return false;
    }
    let styles = &state.title_styles;
    let search = state.library.query.search.trim().to_lowercase();
    ScrollArea::vertical()
        .id_salt("creative_catalog")
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |list| {
            let width = tile_width(list.available_width());
            let mut found = false;
            for group in groups {
                let entries: Vec<_> = group
                    .entries
                    .into_iter()
                    .filter(|entry| entry.label(styles).to_lowercase().contains(&search))
                    .collect();
                if entries.is_empty() {
                    continue;
                }
                found = true;
                list.colored_label(config.theme.text_secondary, group.title);
                list.add_space(4.0);
                list.horizontal_wrapped(|row| {
                    row.spacing_mut().item_spacing = Vec2::splat(GAP);
                    for entry in entries {
                        let tile = tile(row, entry, width, styles, config);
                        if tile.clicked() && !tile.double_clicked() {
                            actions.push(action_for(entry));
                        }
                        let has_clip = !state.selection().clips().is_empty();
                        show_menu(&tile, entry, has_clip, config, actions);
                        tile.on_hover_text(hint(entry));
                    }
                });
                list.add_space(10.0);
            }
            if !found {
                list.colored_label(config.theme.text_secondary, "Nothing found.");
            }
        });
    true
}

/// Ширина, при которой ряд плиток занимает панель целиком.
fn tile_width(panel: f32) -> f32 {
    let columns = ((panel + GAP) / (MIN_TILE_WIDTH + GAP)).floor().max(1.0);
    // Округление вниз: иначе последняя плитка ряда переносится на следующий.
    ((panel - GAP * (columns - 1.0)) / columns)
        .floor()
        .max(MIN_TILE_WIDTH)
}

/// Рисует плитку и сообщает о нажатии.
fn tile(
    ui: &mut Ui,
    entry: CreativeEntry,
    width: f32,
    styles: &TitleStyles,
    config: &AppConfig,
) -> Response {
    let art_size = Vec2::new(width, (width * ART_RATIO).round());
    let size = art_size + Vec2::new(0.0, LABEL_HEIGHT);
    let response = allocate_control(ui, size, Sense::click_and_drag(), Availability::enabled());
    let rect = response.rect;
    let art = Rect::from_min_size(rect.min, art_size);
    let painter = ui.painter_at(rect);
    tile_art::paint(&painter, art, entry, styles, config);
    let ghost = art.size() * GHOST_SCALE;
    carry(ui, &response, entry, ghost, styles, config);
    if response.hovered() || response.has_focus() {
        painter.rect_stroke(
            art,
            CARD_RADIUS,
            Stroke::new(1.5, config.theme.focus_ring),
            StrokeKind::Inside,
        );
    }
    painter.text(
        egui::pos2(rect.center().x, art.bottom() + 4.0),
        Align2::CENTER_TOP,
        entry.label(styles),
        FontId::proportional(10.0),
        config.theme.text_primary,
    );
    report_button_accessibility(&response, Availability::enabled(), entry.label(styles));
    response
}

/// Даёт перетащить `entry` на таймлайн. Копия плитки едет под указателем, чуть в стороне: место
/// броска остаётся видно.
fn carry(
    ui: &Ui,
    response: &Response,
    entry: CreativeEntry,
    ghost: Vec2,
    styles: &TitleStyles,
    config: &AppConfig,
) {
    response.dnd_set_drag_payload(entry);
    if response.dragged()
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
    {
        let layer = LayerId::new(Order::Tooltip, response.id);
        let ghost = Rect::from_min_size(pointer + GHOST_OFFSET, ghost);
        tile_art::paint(&ui.ctx().layer_painter(layer), ghost, entry, styles, config);
    }
}

/// Кнопка субтитра. Плитка ради единственного вида заняла бы полпанели, а место здесь нужно
/// тексту; умеет она то же самое.
pub(super) fn subtitle_button(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let entry = CreativeEntry::Subtitle;
    let styles = &state.title_styles;
    let button = labelled_icon_button(ui, IconKind::Plus, entry.label(styles), config)
        .interact(Sense::drag())
        .on_hover_text(hint(entry));
    let ghost = Vec2::new(MIN_TILE_WIDTH, MIN_TILE_WIDTH * ART_RATIO) * GHOST_SCALE;
    carry(ui, &button, entry, ghost, styles, config);
    if button.clicked() {
        actions.push(action_for(entry));
    }
}

/// Меню эффекта говорит вслух о выборе, который иначе делает место броска.
fn show_menu(
    tile: &Response,
    entry: CreativeEntry,
    has_selected_clip: bool,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    if !matches!(entry, CreativeEntry::Effect(_) | CreativeEntry::LutFile) {
        return;
    }
    tile.context_menu(|menu| {
        if has_selected_clip && menu_row(menu, "Apply to selected clip", config).clicked() {
            actions.push(action_for(entry));
            menu.close();
        }
        if menu_row(menu, "Add as layer at playhead", config).clicked() {
            actions.push(LibraryAction::AddEffectLayer { entry });
            menu.close();
        }
    });
}

const fn hint(entry: CreativeEntry) -> &'static str {
    match entry {
        CreativeEntry::Title | CreativeEntry::Subtitle | CreativeEntry::TitleStyle(_) => {
            "Click to add at the playhead or drag to the timeline"
        }
        CreativeEntry::Effect(_) | CreativeEntry::LutFile => {
            "Drag onto a clip, or past it to make a layer over everything beneath.\nClick: selected clip, or a layer if nothing is selected"
        }
        CreativeEntry::Transition(_) => {
            "Click to apply to the selected clip's cut nearest to the playhead or drag onto a cut"
        }
    }
}

fn action_for(entry: CreativeEntry) -> LibraryAction {
    match entry {
        CreativeEntry::Title => LibraryAction::CreateTitle,
        CreativeEntry::Subtitle => LibraryAction::CreateSubtitle,
        CreativeEntry::TitleStyle(style) => LibraryAction::CreateStyledTitle(style),
        CreativeEntry::Effect(effect) => LibraryAction::AddClipEffect {
            kind: EffectKind::BuiltIn(EffectSettings::new(effect)),
        },
        CreativeEntry::LutFile => LibraryAction::PickLutFile,
        CreativeEntry::Transition(transition) => LibraryAction::AddTransition {
            kind: TransitionKind::BuiltIn(transition),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_panel_without_wrapping_early() {
        for panel in [60.0, 92.0, 250.0, 392.0, 455.5, 900.0_f32] {
            let width = tile_width(panel);
            assert!(width >= MIN_TILE_WIDTH);
            let columns = ((panel + GAP) / (width + GAP)).floor().max(1.0);
            let used = columns * width + (columns - 1.0) * GAP;
            assert!(panel - used < columns, "{panel}: пусто {}", panel - used);
        }
    }
}
