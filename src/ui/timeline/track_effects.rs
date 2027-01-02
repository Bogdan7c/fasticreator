//! Эффекты целой дорожки в меню её занятия: включить, подкрутить, убрать, добавить.
use super::TimelineAction;
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::creative::{EffectInstance, EffectKind};
use crate::model::effects::{BuiltInEffect, EffectCategory};
use crate::model::ids::TrackId;
use crate::model::project::{Track, TrackEffectChange};
use crate::model::time::Time;
use crate::widgets::chrome::{IconButtonSpec, icon_button_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::{MENU_WIDTH, ROW_HEIGHT, menu_header, menu_row, menu_switch_row};
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};
use egui::{Align, Id, Layout, Rect, RichText, Ui, Vec2};
use property::KnobKind;

const FIELD_WIDTH: f32 = 70.0;
const ROW_INSET: f32 = 8.0;
const TRASH_SIZE: f32 = 20.0;

/// Собирает правки одной дорожки.
struct Edits<'a> {
    track: TrackId,
    actions: &'a mut Vec<TimelineAction>,
}

impl Edits<'_> {
    fn command(&self, change: TrackEffectChange) -> EditorCommand {
        let track = self.track;
        EditorCommand::ChangeTrackEffects { track, change }
    }

    fn apply(&mut self, change: TrackEffectChange) {
        let command = self.command(change);
        self.actions.push(EditorAction::Command(command).into());
    }
}

pub(super) fn show(
    menu: &mut Ui,
    track: &Track,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let mut edits = Edits {
        track: track.id(),
        actions,
    };
    menu_header(menu, "Track effects", config);
    for effect in track.effects().instances() {
        menu.push_id(effect.id().value(), |ui| {
            let whom = [protocol::ObjectId::Effect(effect.id().value())];
            deed::about(ui, whom, |ui| show_effect(ui, effect, config, &mut edits));
        });
    }
    show_additions(menu, config, &mut edits);
}

fn show_effect(ui: &mut Ui, effect: &EffectInstance, config: &AppConfig, edits: &mut Edits<'_>) {
    let id = effect.id();
    let enabled = effect.enabled();
    if menu_switch_row(ui, effect.kind().label(), enabled, config)
        .leads_to(&["track.set_effect_enabled"])
        .clicked()
    {
        let enabled = !enabled;
        edits.apply(TrackEffectChange::Switch {
            effect: id,
            enabled,
        });
    }
    // Эффект дорожки не анимируется: его ручки всегда стоят на постоянном значении.
    for knob in effect.shown_knobs(Time::ZERO) {
        let KnobKind::Number(number) = knob.kind() else {
            continue;
        };
        let value = effect.value_at(knob.id(), Time::ZERO);
        if let Some(value) = value.and_then(|value| value.number()) {
            let limits = number.limits();
            let spec = NumberSpec::new(knob.id().as_str(), knob.name())
                .range(f64::from(limits.least)..=f64::from(limits.most))
                .suffix(number.unit().suffix())
                .step(f64::from(number.step()))
                .decimals(number.decimals())
                .width(FIELD_WIDTH);
            let field = deed::leading(ui, &["track.replace_effect"], |ui| {
                named_row(ui, knob.name(), config, |end| {
                    let value = NumberValue::Single(f64::from(value));
                    NumberField::new(spec, value, config).show(end, Availability::enabled())
                })
            });
            if field.response.drag_started() {
                edits.actions.push(EditorAction::BeginGesture.into());
            }
            let changed = match field.edit {
                NumberEdit::Changed(value) => {
                    let kind = effect.kind();
                    kind.with_value(knob.id(), &(value as f32).into())
                }
                _ => None,
            };
            if let Some(kind) = changed {
                // Вне протяжки показанное сразу становится обычной правкой.
                let command = edits.command(TrackEffectChange::Adjust { effect: id, kind });
                edits.actions.push(EditorAction::Preview(command).into());
            }
            if field.response.drag_stopped() {
                edits.actions.push(EditorAction::CommitGesture.into());
            }
        }
    }
    let removed = named_row(ui, "Remove", config, |end| {
        let spec = IconButtonSpec {
            size: TRASH_SIZE,
            kind: IconKind::Trash,
            color: config.theme.text_secondary,
            selection: Selection::Normal,
            tooltip: "Remove track effect",
        };
        deed::leading(end, &["track.remove_effect"], |end| {
            icon_button_with(end, spec, Availability::enabled(), config)
        })
        .clicked()
    });
    if removed {
        edits.apply(TrackEffectChange::Remove(id));
    }
}

/// Строка с приглушённой подписью слева и контролом у правого края.
fn named_row<R>(
    ui: &mut Ui,
    label: &str,
    config: &AppConfig,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let size = Vec2::new(ui.min_rect().width().max(MENU_WIDTH), ROW_HEIGHT);
    let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        row.add_space(ROW_INSET);
        let label = RichText::new(label).size(12.5);
        row.label(label.color(config.theme.text_secondary));
        let right = Layout::right_to_left(Align::Center);
        row.with_layout(right, |end| {
            end.add_space(ROW_INSET);
            control(end)
        })
        .inner
    });
    row.inner
}

/// Список эффектов раскрывается прямо в меню: второе меню сбоку в узком окне не поместилось бы.
fn show_additions(menu: &mut Ui, config: &AppConfig, edits: &mut Edits<'_>) {
    let opened = Id::new(("track_effect_choice", edits.track));
    let just_opened = opened.with("just_opened");
    let is_open = menu.data(|data| data.get_temp::<bool>(opened).unwrap_or(false));
    let label = if is_open {
        "Choose an effect"
    } else {
        "Add effect"
    };
    let mut stays_open = is_open;
    if menu_row(menu, label, config).clicked() {
        stays_open = !is_open;
        if stays_open {
            // Меню может быть ниже списка: после раскрытия он прокручивается в видимое место.
            menu.data_mut(|shown| shown.insert_temp(just_opened, true));
        }
    }
    if is_open {
        let top = menu.cursor().min;
        let effects = BuiltInEffect::ALL.into_iter();
        for effect in effects
            .filter(|effect| EffectCategory::of(effect.description()) == EffectCategory::Sound)
        {
            if menu_row(menu, &format!("   {}", effect.label()), config)
                .leads_to(&["track.add_effect"])
                .clicked()
            {
                let kind = EffectKind::from(effect);
                edits.apply(TrackEffectChange::Add(kind));
                stays_open = false;
            }
        }
        let choices = Rect::from_min_max(top, menu.min_rect().max);
        if menu
            .data(|shown| shown.get_temp::<bool>(just_opened))
            .is_some()
        {
            menu.data_mut(|shown| shown.remove::<bool>(just_opened));
            menu.scroll_to_rect(choices, None);
        }
    }
    menu.data_mut(|data| data.insert_temp(opened, stays_open));
}
