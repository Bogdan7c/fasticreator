//! Наборы настроек в меню эффекта: наведение примеряет набор в просмотре, щелчок надевает его.
use super::{knob_owner::KnobOwner, live_preview::LivePreview, rows::Edits};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    effect_presets::EffectPresets,
    model::{creative::EffectKind, time::Time},
    state::effect_note::EffectSubject,
    theme::shape::icon_in,
    ui::name_field,
    widgets::{
        chrome::report_button_accessibility,
        control::Availability,
        icons::{IconKind, draw_icon},
        menu::{menu_header, menu_row},
    },
};
use egui::{Rect, Response, Sense, Ui, Vec2};
use property::Id;

const DELETE_BUTTON: f32 = 20.0;

/// Что сделать со списком наборов.
#[derive(Debug, Clone, PartialEq)]
pub enum PresetRequest {
    /// Сохранить ручки стоящего эффекта, какими они видны в миг `at`. У перехода ключей нет, и мига не нужно.
    Save {
        subject: EffectSubject,
        name: String,
        at: Option<Time>,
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
    pub(super) owner: KnobOwner<'a>,
    pub(super) presets: &'a EffectPresets,
    /// Можно ли менять клип. Сохранить набор можно и с запертой дорожки.
    pub(super) availability: Availability,
}

/// Имя эффекта, если ему есть что сохранять.
pub(super) fn owner(kind: &EffectKind) -> Option<Id> {
    match kind {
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
    let names = menu.owner.leads_to();
    menu_header(ui, "Presets", config);
    if menu.availability.is_enabled() {
        deed::leading(ui, names, |ui| show_saved(ui, menu, effect, edits));
        if menu_row(ui, "Reset to defaults", config)
            .leads_to(names)
            .clicked()
        {
            edits.commands.extend(menu.owner.reset());
            ui.close();
        }
    }
    // Предложенного эффекта на клипе ещё нет, и сохранять у него нечего.
    let Some(subject) = menu.owner.subject() else {
        return;
    };
    if let Some(name) = deed::leading(ui, &["shelf.put"], |ui| {
        name_field::show(ui, opener, "New preset name", config)
    })
    .entered
    {
        let selection = menu.owner.keyed_selection();
        edits.preset = Some(PresetRequest::Save {
            subject,
            name,
            at: selection.map(|selection| selection.playhead()),
        });
        ui.close();
    }
}

fn show_saved(ui: &mut Ui, menu: &PresetMenu<'_>, effect: Id, edits: &mut Edits) {
    for preset in menu.presets.of(effect) {
        let row = menu_row(ui, &preset.name, menu.config);
        if deed::leading(ui, &["shelf.remove"], |ui| {
            delete_button(ui, &row, &preset.name, menu.config)
        }) {
            let name = preset.name.clone();
            edits.preset = Some(PresetRequest::Forget { effect, name });
            continue;
        }
        if !row.hovered() && !row.clicked() {
            continue;
        }
        let command = menu.owner.wear(&preset.values);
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
    let sign = Rect::from_center_size(center, Vec2::splat(icon_in(DELETE_BUTTON)));
    draw_icon(ui.painter(), sign, IconKind::Trash, color);
    let label = format!("Delete preset {name}");
    report_button_accessibility(&button, Availability::enabled(), &label);
    button.clicked()
}
