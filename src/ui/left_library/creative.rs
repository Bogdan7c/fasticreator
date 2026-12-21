//! Плитки каталога: титры, эффекты, цвет и переходы.
//!
//! Нажатие превращается в [`LibraryAction`]; к какому клипу его применить, решает приложение.

use super::{LibraryAction, tile_art};
use crate::config::AppConfig;
use crate::library::{CreativeEntry, catalog};
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::effects::EffectSettings;
use crate::state::UiState;
use crate::widgets::chrome::report_button_accessibility;
use crate::widgets::control::{Availability, allocate_control};
use egui::{Align2, FontId, LayerId, Order, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2};

const TILE: Vec2 = Vec2::new(92.0, 74.0);
/// Высота картинки плитки; остальное занимает подпись.
const ART_HEIGHT: f32 = 54.0;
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
    let groups = catalog(state.library.tab);
    if groups.is_empty() {
        return false;
    }
    let search = state.library.query.search.trim().to_lowercase();
    ScrollArea::vertical()
        .id_salt("creative_catalog")
        .auto_shrink([false, false])
        .show(ui, |list| {
            let mut found = false;
            for group in groups {
                let entries: Vec<_> = group
                    .entries
                    .into_iter()
                    .filter(|entry| entry.label().to_lowercase().contains(&search))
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
                        if tile(row, entry, config) {
                            actions.push(action_for(entry));
                        }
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

/// Рисует плитку и сообщает о нажатии.
fn tile(ui: &mut Ui, entry: CreativeEntry, config: &AppConfig) -> bool {
    let response = allocate_control(ui, TILE, Sense::click_and_drag(), Availability::enabled());
    let rect = response.rect;
    let art = Rect::from_min_size(rect.min, Vec2::new(TILE.x, ART_HEIGHT));
    let painter = ui.painter_at(rect);
    tile_art::paint(&painter, art, entry, config);
    response.dnd_set_drag_payload(entry);
    if response.dragged()
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
    {
        // Копия плитки едет под указателем, чуть в стороне: место броска остаётся видно.
        let layer = LayerId::new(Order::Tooltip, response.id);
        let ghost = Rect::from_min_size(pointer + GHOST_OFFSET, art.size() * GHOST_SCALE);
        tile_art::paint(&ui.ctx().layer_painter(layer), ghost, entry, config);
    }
    if response.hovered() || response.has_focus() {
        painter.rect_stroke(
            art,
            4.0,
            Stroke::new(1.5, config.theme.accent),
            StrokeKind::Inside,
        );
    }
    painter.text(
        egui::pos2(rect.center().x, art.bottom() + 4.0),
        Align2::CENTER_TOP,
        entry.label(),
        FontId::proportional(10.0),
        config.theme.text_primary,
    );
    report_button_accessibility(&response, Availability::enabled(), entry.label());
    response.on_hover_text(hint(entry)).clicked()
}

const fn hint(entry: CreativeEntry) -> &'static str {
    match entry {
        CreativeEntry::Title | CreativeEntry::Subtitle => {
            "Click to add at the playhead or drag to the timeline"
        }
        CreativeEntry::Effect(_) | CreativeEntry::LutFile => {
            "Click to apply to the selected clip or drag onto a clip"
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
        CreativeEntry::Effect(effect) => LibraryAction::AddClipEffect {
            kind: EffectKind::BuiltIn(EffectSettings::new(effect)),
        },
        CreativeEntry::LutFile => LibraryAction::PickLutFile,
        CreativeEntry::Transition(transition) => LibraryAction::AddTransition {
            kind: TransitionKind::BuiltIn(transition),
        },
    }
}
