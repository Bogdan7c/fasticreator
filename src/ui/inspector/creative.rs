//! Эффекты клипа в инспекторе. Переходы — в [`super::transitions`].
//!
//! Ручки эффектов рисует [`super::knobs`] по их описанию.

use super::effect_presets::{self, PresetMenu};
use super::knob_owner::KnobOwner;
use super::knobs::{self, KnobPanel};
use super::live_preview::LivePreview;
use super::lut::{LutPlace, show_input};
use super::masks::{MaskPanel, add_mask_menu, show_effect_masks};
use super::rows::{Edits, section_header};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::effect_library::EffectLibrary;
use crate::effect_presets::EffectPresets;
use crate::model::creative::{EffectInstance, EffectKind, EffectPlacement};
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::EffectId;
use crate::model::mask::MaskOwner;
use crate::model::project::Clip;
use crate::state::effect_note::{EffectAction, EffectNote, EffectSubject};
use crate::ui::effect_menu;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::chrome::{IconButtonSpec, icon_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_separator;
use egui::{Align, Label, Layout, Popup, PopupCloseBehavior, RichText, Ui, Vec2};
use std::collections::HashMap;

const ICON_BUTTON: f32 = 20.0;
const EFFECT_MENU_WIDTH: f32 = 180.0;
/// Высота строки с именем эффекта. Она не зависит от набора кнопок: иначе ручки прыгнули бы под
/// мышью, когда предложенная коррекция ложится на клип и получает свои кнопки.
const HEADER_HEIGHT: f32 = 24.0;
/// Имя области первой коррекции. Оно одно и то же до её появления на клипе и после: мышь ведёт
/// ручку дальше, хотя эффект под ней только что возник.
const FIRST_CORRECTION: (&str, u64) = ("first correction", 0);

/// Что инспектору эффектов нужно знать кроме самого клипа.
#[derive(Clone, Copy)]
pub(super) struct EffectTools<'a> {
    pub(super) masks: MaskPanel<'a>,
    pub(super) notes: &'a HashMap<EffectSubject, Vec<EffectNote>>,
    pub(super) library: &'a EffectLibrary,
    pub(super) presets: &'a EffectPresets,
}

/// Эффекты одного клипа в порядке применения.
pub(super) fn show_effect_stack(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    tools: EffectTools<'_>,
    reveal: Option<EffectId>,
    availability: Availability,
    edits: &mut Edits,
) {
    let masks = tools.masks;
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let instances = clip.effects().instances();
    let offers_correction =
        clip.accepts_effects_on(EffectTarget::Picture) && !instances.iter().any(is_correction);
    if instances.is_empty() && !offers_correction {
        return;
    }
    let _ = section_header(ui, config, "Effects", None, availability);
    if offers_correction {
        ui.push_id(FIRST_CORRECTION, |ui| {
            show_offered_correction(ui, config, clip, masks, availability, edits);
        });
        ui.add_space(6.0);
    }
    for (index, instance) in instances.iter().enumerate() {
        let scope = if index == 0 && is_correction(instance) {
            FIRST_CORRECTION
        } else {
            ("effect", instance.id().value())
        };
        let shown = ui.push_id(scope, |ui| {
            let neighbours = Neighbours {
                earlier: index
                    .checked_sub(1)
                    .map(|before| EffectPlacement::Before(instances[before].id())),
                later: (index + 1 < instances.len()).then(|| {
                    instances
                        .get(index + 2)
                        .map_or(EffectPlacement::Last, |next| {
                            EffectPlacement::Before(next.id())
                        })
                }),
            };
            let owner = KnobOwner::Clip {
                selection,
                clip,
                instance,
            };
            let row = EffectRow {
                clip,
                instance,
                neighbours: &neighbours,
                masks,
                library: tools.library,
                presets: PresetMenu {
                    config,
                    owner,
                    presets: tools.presets,
                    availability,
                },
            };
            effect_header(ui, config, &row, availability, edits);
            show_notes(ui, config, tools, owner, availability, edits);
            let panel = KnobPanel {
                config,
                owner,
                availability,
                frame_aspect: masks.frame.aspect_ratio(),
            };
            effect_parameters(ui, &panel, edits);
            let owner = MaskOwner::Effect(instance.id());
            show_effect_masks(ui, config, selection, owner, masks, availability, edits);
        });
        if reveal == Some(instance.id()) {
            shown.response.scroll_to_me(Some(Align::Center));
        }
        ui.add_space(6.0);
    }
}

fn is_correction(instance: &EffectInstance) -> bool {
    let settings = instance.kind().settings();
    settings.is_some_and(|settings| {
        settings.effect().id() == BuiltInEffect::Correction.description().id()
    })
}

/// Коррекция, готовая к работе: на клип она ложится от первого движения любой ручки, искать её в
/// библиотеке не нужно.
fn show_offered_correction(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    masks: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let kind = EffectKind::from(BuiltInEffect::Correction);
    ui.horizontal(|row| {
        row.set_height(HEADER_HEIGHT);
        row.label(RichText::new(kind.label()).color(config.theme.text_primary));
    });
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Offered { clip, kind: &kind },
        availability,
        frame_aspect: masks.frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Куда эффект можно передвинуть; `None` — он уже с краю.
struct Neighbours {
    earlier: Option<EffectPlacement>,
    later: Option<EffectPlacement>,
}

/// Строка с именем эффекта и его кнопками.
struct EffectRow<'a> {
    clip: &'a Clip,
    instance: &'a EffectInstance,
    neighbours: &'a Neighbours,
    masks: MaskPanel<'a>,
    library: &'a EffectLibrary,
    presets: PresetMenu<'a>,
}

fn effect_header(
    ui: &mut Ui,
    config: &AppConfig,
    effect_row: &EffectRow<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let EffectRow {
        instance,
        neighbours,
        masks,
        library,
        ..
    } = *effect_row;
    let clip = effect_row.clip.id();
    let is_known = instance.kind().target().is_some();
    let accepts_masks = effect_row.clip.accepts_masks() && is_known;
    let effect = instance.id();
    let label = instance.kind().label();
    ui.horizontal(|row| {
        row.set_height(HEADER_HEIGHT);
        let state = Selection::of(instance.enabled());
        if toggle_switch_with(row, state, label, availability, config).clicked() {
            edits.commands.push(EditorCommand::SetClipEffectEnabled {
                clip,
                effect,
                enabled: !instance.enabled(),
            });
        }
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if small_button(end, IconKind::Trash, "Remove effect", availability, config) {
                edits
                    .commands
                    .push(EditorCommand::RemoveClipEffect { clip, effect });
            }
            // Рисуем справа налево: на экране сначала «выше», потом «ниже».
            for (placement, icon, hint) in [
                (neighbours.later, IconKind::MoveDown, "Apply later"),
                (neighbours.earlier, IconKind::MoveUp, "Apply earlier"),
            ] {
                let Some(placement) = placement else {
                    // Место остаётся пустым, чтобы стрелки соседних эффектов стояли столбиком.
                    end.add_space(ICON_BUTTON + end.spacing().item_spacing.x);
                    continue;
                };
                if small_button(end, icon, hint, availability, config) {
                    edits.commands.push(EditorCommand::MoveClipEffect {
                        clip,
                        effect,
                        placement,
                    });
                }
            }
            show_effect_menu(end, &effect_row.presets, library, edits);
            // Маска ограничивает место на картинке: у звукового эффекта его нет.
            if accepts_masks {
                let hint = "Limit the effect with a mask";
                let button = icon_response(end, IconKind::Mask, hint, availability, config);
                let owner = MaskOwner::Effect(effect);
                add_mask_menu(&button, config, clip, owner, masks, edits);
            }
            // Имя занимает остаток строки: у таблиц цвета оно бывает длиннее самой панели.
            end.with_layout(Layout::left_to_right(Align::Center), |rest| {
                let name = RichText::new(label).color(config.theme.text_primary);
                rest.add(Label::new(name).truncate()).on_hover_text(label);
            });
        });
    });
    if matches!(instance.kind(), EffectKind::Unknown(_)) {
        ui.colored_label(
            config.theme.text_secondary,
            "This effect is not installed: its settings are kept, but it is not shown.",
        );
    }
}

/// Кнопка с меню эффекта. Нечего предложить — нет и кнопки.
pub(super) fn show_effect_menu(
    ui: &mut Ui,
    presets: &PresetMenu<'_>,
    library: &EffectLibrary,
    edits: &mut Edits,
) {
    let PresetMenu {
        config,
        owner,
        availability,
        ..
    } = *presets;
    let mut offers = library.offers_for_placed(owner.kind());
    if !availability.is_enabled() {
        // На запертой дорожке эффект не меняется, но посмотреть и забрать его можно.
        offers.retain(|offer| !offer.changes_the_clip());
    }
    let preset_owner = effect_presets::owner(owner.kind());
    if offers.is_empty() && preset_owner.is_none() {
        return;
    }
    let hint = "More effect actions";
    let button = icon_response(ui, IconKind::Menu, hint, Availability::enabled(), config);
    let popup = Popup::menu(&button);
    // Щелчок по полю имени не должен закрывать меню; пункты закрывают его сами.
    let popup = popup.close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    popup.show(|menu| {
        menu.set_min_width(EFFECT_MENU_WIDTH);
        menu.spacing_mut().item_spacing.y = 2.0;
        if let Some(action) = effect_menu::rows(menu, &offers, config) {
            edits.effect = owner.subject().map(|subject| (subject, action));
        }
        if let Some(effect) = preset_owner {
            if !offers.is_empty() {
                menu_separator(menu, config);
            }
            effect_presets::show(menu, &button, presets, effect, edits);
        }
    });
}

/// Пояснения под именем эффекта.
pub(super) fn show_notes(
    ui: &mut Ui,
    config: &AppConfig,
    tools: EffectTools<'_>,
    owner: KnobOwner<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let notes = owner
        .subject()
        .and_then(|subject| tools.notes.get(&subject));
    for note in notes.into_iter().flatten() {
        show_note(ui, config, tools.library, owner, note, availability, edits);
    }
}

/// Пояснение: эффект проверяется, тяжёлый, выключен или есть другая его версия.
fn show_note(
    ui: &mut Ui,
    config: &AppConfig,
    library: &EffectLibrary,
    owner: KnobOwner<'_>,
    note: &EffectNote,
    availability: Availability,
    edits: &mut Edits,
) {
    let shown = ui.colored_label(config.theme.text_secondary, &note.text);
    let details = note.details.as_deref();
    if let Some(details) = details {
        shown.on_hover_text(details);
    }
    let Some(action) = note.action else {
        return;
    };
    let allowed = if action.changes_the_clip() {
        availability
    } else {
        Availability::enabled()
    };
    let button = labelled_button(
        ui,
        None,
        action.label(),
        ButtonLook::Raised,
        allowed,
        config,
    );
    if button.clicked() {
        edits.effect = owner.subject().map(|subject| (subject, action));
    } else if button.hovered()
        && action == EffectAction::Update
        && let Some(code) = library.other_version(owner.kind())
    {
        // Разницу между версиями видно до нажатия.
        let update = owner.update(code);
        edits.preview = update.map(|command| LivePreview::Edit(Box::new(command)));
    }
    if let Some(details) = details {
        button.on_hover_text(details);
    }
}

fn effect_parameters(ui: &mut Ui, panel: &KnobPanel<'_>, edits: &mut Edits) {
    if let KnobOwner::Clip {
        selection,
        clip,
        instance,
    } = panel.owner
        && let EffectKind::Lut(settings) = instance.kind()
    {
        let place = LutPlace {
            clip: clip.id(),
            effect: instance.id(),
        };
        let availability = panel.availability;
        show_input(
            ui,
            panel.config,
            selection,
            place,
            settings,
            availability,
            edits,
        );
    }
    knobs::show(ui, panel, edits);
}

pub(super) fn small_button(
    ui: &mut Ui,
    kind: IconKind,
    hint: &'static str,
    availability: Availability,
    config: &AppConfig,
) -> bool {
    icon_response(ui, kind, hint, availability, config).clicked()
}

fn icon_response(
    ui: &mut Ui,
    kind: IconKind,
    hint: &'static str,
    availability: Availability,
    config: &AppConfig,
) -> egui::Response {
    let spec = IconButtonSpec {
        size: Vec2::splat(ICON_BUTTON).x,
        kind,
        color: config.theme.text_secondary,
        selection: Selection::Normal,
        tooltip: hint,
    };
    icon_button_with(ui, spec, availability, config)
}
