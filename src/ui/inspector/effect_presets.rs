//! Наборы настроек в меню эффекта: наведение примеряет набор в просмотре, щелчок надевает его.
use super::{
    live_preview::LivePreview,
    name_field,
    rows::Edits,
    selection_view::{InspectorSelection, pack_commands},
};
use crate::{
    config::AppConfig,
    editor::style_edit::{commands_for_effect_reset, commands_for_knobs},
    effect_presets::EffectPresets,
    model::{
        creative::{EffectInstance, EffectKind},
        project::Clip,
    },
    widgets::{
        chrome::report_button_accessibility,
        control::Availability,
        icons::{IconKind, draw_icon},
        menu::{menu_header, menu_row},
    },
};
use effect_catalog::{Id, KnobValues};
use egui::{Rect, Response, Sense, Ui, Vec2};

const DELETE_BUTTON: f32 = 20.0;

/// Что сделать со списком наборов.
#[derive(Debug, Clone, PartialEq)]
pub enum PresetRequest {
    Save {
        effect: Id,
        name: String,
        values: KnobValues,
    },
    Forget {
        effect: Id,
        name: String,
    },
}

/// Эффект, для которого открыто меню.
#[derive(Clone, Copy)]
pub(super) struct PresetMenu<'a> {
    pub(super) config: &'a AppConfig,
    pub(super) selection: &'a InspectorSelection<'a>,
    pub(super) clip: &'a Clip,
    pub(super) instance: &'a EffectInstance,
    pub(super) presets: &'a EffectPresets,
    /// Можно ли менять клип. Сохранить набор можно и с запертой дорожки.
    pub(super) availability: Availability,
}

/// Имя эффекта, если ему есть что сохранять.
pub(super) fn owner(instance: &EffectInstance) -> Option<Id> {
    match instance.kind() {
        EffectKind::Catalog(settings) if !settings.effect().knobs().is_empty() => {
            Some(settings.effect().id())
        }
        EffectKind::Catalog(_) | EffectKind::Lut(_) | EffectKind::Unknown(_) => None,
    }
}

/// `opener` — кнопка, которая открыла меню.
pub(super) fn show(
    ui: &mut Ui,
    opener: &Response,
    menu: &PresetMenu<'_>,
    effect: Id,
    edits: &mut Edits,
) {
    let config = menu.config;
    menu_header(ui, "Presets", config);
    if menu.availability.is_enabled() {
        show_saved(ui, menu, effect, edits);
        if menu_row(ui, "Reset to defaults", config).clicked() {
            let reset = commands_for_effect_reset(menu.clip, menu.instance.id());
            edits.commands.extend(pack_commands(reset));
            ui.close();
        }
    }
    if let Some(name) = name_field::show(ui, opener, "New preset name", config).entered {
        edits.preset = Some(PresetRequest::Save {
            effect,
            name,
            values: shown_values(menu),
        });
        ui.close();
    }
}

fn show_saved(ui: &mut Ui, menu: &PresetMenu<'_>, effect: Id, edits: &mut Edits) {
    let moment = menu.selection.moment();
    for preset in menu.presets.of(effect) {
        let row = menu_row(ui, &preset.name, menu.config);
        if delete_button(ui, &row, &preset.name, menu.config) {
            let name = preset.name.clone();
            edits.preset = Some(PresetRequest::Forget { effect, name });
            continue;
        }
        if !row.hovered() && !row.clicked() {
            continue;
        }
        let id = menu.instance.id();
        let parts = commands_for_knobs(menu.clip, id, moment, &preset.values);
        let command = pack_commands(parts);
        if row.clicked() {
            edits.commands.extend(command);
            ui.close();
        } else {
            // Набор уже надет — показывать нечего.
            edits.preview = command.map(|command| LivePreview::Edit(Box::new(command)));
        }
    }
}

/// Корзина в конце строки набора. `true` — нажали.
fn delete_button(ui: &Ui, row: &Response, name: &str, config: &AppConfig) -> bool {
    let center = row.rect.right_center() - Vec2::new(DELETE_BUTTON / 2.0, 0.0);
    let place = Rect::from_center_size(center, Vec2::splat(DELETE_BUTTON));
    let button = ui.interact(place, row.id.with("delete"), Sense::click());
    let color = if button.hovered() {
        config.theme.text_primary
    } else {
        config.theme.text_secondary
    };
    draw_icon(ui.painter(), place.shrink(3.0), IconKind::Trash, color);
    let label = format!("Delete preset {name}");
    report_button_accessibility(&button, Availability::enabled(), &label);
    button.clicked()
}

/// Все ручки такими, какими их видно на курсоре: заводские значения в новой версии эффекта могут
/// стать другими, а набор должен выглядеть как прежде.
fn shown_values(menu: &PresetMenu<'_>) -> KnobValues {
    let at = menu.clip.local_time(menu.selection.playhead());
    let knobs = menu.instance.kind().knobs().iter();
    knobs
        .filter_map(|knob| Some((knob.id(), menu.instance.value_at(knob.id(), at)?)))
        .collect()
}
