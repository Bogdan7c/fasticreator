//! Контекстные controls сохранённого text style и effect stack.
//!
//! Секция отделена от transform inspector: text style и stack instances имеют собственную
//! модель и не должны превратить `sections.rs` в ещё один центральный owner. Все controls
//! формируют `EditorCommand`; synthetic preview означает UI-маркировку, не compositor.

use eframe::egui::Ui;

use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::creative::{EffectKind, EffectPlacement, EffectRenderSupport, TextStyle};
use crate::widgets::chrome::{cyan_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;

use super::selection_view::InspectorSelection;

/// Рисуем минимальный text style для одного text clip. Multi-selection не подменяется первым style.
pub(crate) fn show_text_style(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    let Some(clip) = selection.single_clip() else {
        ui.colored_label(
            config.theme.text_secondary,
            "Text style: select one text clip to edit.",
        );
        return;
    };
    let Some(presentation) = clip.text_presentation() else {
        return;
    };
    let Some(style) = selection.text_style_value().single().copied() else {
        return;
    };
    ui.colored_label(
        config.theme.text_secondary,
        format!(
            "Text style · {} pt · {:?} · {:?}",
            style.font_size_points(),
            presentation.kind(),
            style.alignment()
        ),
    );
    ui.horizontal(|row| {
        if cyan_button_with(row, IconKind::Text, "Smaller", availability, config).clicked() {
            push_text_style(selection, style_with_font_delta(style, -2), commands);
        }
        if cyan_button_with(row, IconKind::Text, "Larger", availability, config).clicked() {
            push_text_style(selection, style_with_font_delta(style, 2), commands);
        }
    });
}

/// Рисуем ordered stack c enable, typed parameter edit, remove и reorder.
pub(crate) fn show_effect_stack(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let instances = clip.effects().instances();
    if instances.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.colored_label(config.theme.text_primary, "Effects & filters");
    ui.colored_label(
        config.theme.text_secondary,
        "Saved stack · synthetic preview only · no renderer applies these settings.",
    );
    for (index, instance) in instances.iter().enumerate() {
        ui.horizontal(|row| {
            let label = instance.kind().label();
            if toggle_switch_with(
                row,
                Selection::of(instance.enabled()),
                label,
                availability,
                config,
            )
            .clicked()
            {
                commands.push(EditorCommand::SetClipEffectEnabled {
                    clip: clip.id(),
                    effect: instance.id(),
                    enabled: !instance.enabled(),
                });
            }
            row.colored_label(config.theme.text_primary, label);
            row.colored_label(
                config.theme.text_secondary,
                format!("{:?}", instance.kind().category()),
            );
            let support = match instance.kind().render_support() {
                EffectRenderSupport::SyntheticPreview => "Synthetic preview",
                EffectRenderSupport::Unavailable => "Renderer unavailable",
            };
            row.colored_label(config.theme.text_secondary, support);
        });
        ui.horizontal(|row| {
            if let Some(kind) = adjusted_kind(instance.kind(), -5)
                && cyan_button_with(row, IconKind::StepBack, "Less", availability, config).clicked()
            {
                commands.push(EditorCommand::SetClipEffectKind {
                    clip: clip.id(),
                    effect: instance.id(),
                    kind,
                });
            }
            if let Some(kind) = adjusted_kind(instance.kind(), 5)
                && cyan_button_with(row, IconKind::StepForward, "More", availability, config)
                    .clicked()
            {
                commands.push(EditorCommand::SetClipEffectKind {
                    clip: clip.id(),
                    effect: instance.id(),
                    kind,
                });
            }
            if index > 0
                && cyan_button_with(row, IconKind::StepBack, "Earlier", availability, config)
                    .clicked()
            {
                commands.push(EditorCommand::MoveClipEffect {
                    clip: clip.id(),
                    effect: instance.id(),
                    placement: EffectPlacement::Before(instances[index - 1].id()),
                });
            }
            if index + 1 < instances.len()
                && cyan_button_with(row, IconKind::StepForward, "Later", availability, config)
                    .clicked()
            {
                let placement = instances
                    .get(index + 2)
                    .map(|next| EffectPlacement::Before(next.id()))
                    .unwrap_or(EffectPlacement::Last);
                commands.push(EditorCommand::MoveClipEffect {
                    clip: clip.id(),
                    effect: instance.id(),
                    placement,
                });
            }
            if cyan_button_with(row, IconKind::Trash, "Remove", availability, config).clicked() {
                commands.push(EditorCommand::RemoveClipEffect {
                    clip: clip.id(),
                    effect: instance.id(),
                });
            }
        });
    }
}

fn style_with_font_delta(style: TextStyle, delta: i16) -> TextStyle {
    let current = i32::from(style.font_size_points());
    let next = (current + i32::from(delta)).clamp(8, 200) as u16;
    TextStyle::new(next, style.color(), style.alignment())
}

fn push_text_style(
    selection: &InspectorSelection<'_>,
    style: TextStyle,
    commands: &mut Vec<EditorCommand>,
) {
    if let Some(command) = selection.set_text_style(style) {
        commands.push(command);
    }
}

fn adjusted_kind(kind: &EffectKind, delta: i16) -> Option<EffectKind> {
    let adjust = |value: u8| (i16::from(value) + delta).clamp(0, 100) as u8;
    match kind {
        EffectKind::TestTint { strength_percent } => Some(EffectKind::TestTint {
            strength_percent: adjust(*strength_percent),
        }),
        EffectKind::TestVignette { strength_percent } => Some(EffectKind::TestVignette {
            strength_percent: adjust(*strength_percent),
        }),
        EffectKind::TestMonochrome | EffectKind::Unknown { .. } => None,
    }
}
