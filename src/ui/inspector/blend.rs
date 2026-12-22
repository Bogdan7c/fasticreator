//! Режим наложения: список, где наведение сразу показывает результат в просмотре.
use super::rows::{Edits, RIGHT_MARGIN, TALL_ROW_HEIGHT, label_column};
use super::selection_view::{InspectorSelection, PropertyValue};
use crate::config::AppConfig;
use crate::model::blend::BlendMode;
use crate::model::ids::ClipId;
use crate::widgets::control::Availability;
use crate::widgets::menu::{menu_marked_row, menu_separator};
use egui::{Align, ComboBox, Layout, Ui, Vec2};

/// Высота, при которой весь список виден без прокрутки.
const LIST_HEIGHT: f32 = 460.0;

/// Режим, который видно в просмотре, пока мышь стоит на его строке. В документ не попадает.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendPreview {
    pub clips: Vec<ClipId>,
    pub mode: BlendMode,
}

pub(super) fn show_blend_mode(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let current = selection.style_value(|style| style.blend);
    let shown = match &current {
        PropertyValue::Single(mode) => mode.label(),
        PropertyValue::Mixed => "Mixed",
    };
    // Высота строки задана заранее: подпись встаёт по середине списка.
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        // Сам список тоже занимает всю высоту строки.
        row.spacing_mut().interact_size.y = TALL_ROW_HEIGHT;
        label_column(row, "Blend mode", config);
        if !availability.is_enabled() {
            row.disable();
        }
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        ComboBox::from_id_salt("blend-mode")
            .selected_text(shown)
            .width(width)
            .height(LIST_HEIGHT)
            .show_ui(row, |menu| {
                menu.spacing_mut().item_spacing.y = 2.0;
                for (index, group) in BlendMode::GROUPS.into_iter().enumerate() {
                    if index > 0 {
                        menu_separator(menu, config);
                    }
                    for mode in group.iter().copied() {
                        let is_current = current.single() == Some(&mode);
                        let line = menu_marked_row(menu, mode.label(), is_current, config);
                        if line.clicked() {
                            let command = selection.change_style(|style| style.blend = mode);
                            edits.commands.extend(command);
                        }
                        if line.hovered() && !is_current {
                            let clips = selection.clip_ids();
                            edits.blend_preview = Some(BlendPreview { clips, mode });
                        }
                    }
                }
            });
    });
}
