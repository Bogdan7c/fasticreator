//! Режим наложения: список, где наведение сразу показывает результат в просмотре.
use super::live_preview::LivePreview;
use super::rows::{Edits, combo_row, key_slot, reset_beside};
use super::selection_view::{InspectorSelection, PropertyValue};
use crate::config::AppConfig;
use crate::model::blend::BlendMode;
use crate::model::ids::ClipId;
use crate::widgets::control::Availability;
use crate::widgets::menu::{menu_marked_row, menu_separator};
use egui::Ui;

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
    let row = combo_row(ui, config, "Blend mode", shown, availability, |menu| {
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
                    edits.preview = Some(LivePreview::Blend(BlendPreview { clips, mode }));
                }
            }
        }
    });
    let slot = key_slot(row.right(), row.center().y);
    if current.single() != Some(&BlendMode::default())
        && reset_beside(ui, config, slot, "Blend mode", availability)
    {
        let command = selection.change_style(|style| style.blend = BlendMode::default());
        edits.commands.extend(command);
    }
}
