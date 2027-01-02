//! Эффекты клипа в инспекторе. Переходы — в [`super::transitions`].
//!
//! Ручки эффектов рисует [`super::knobs`] по их описанию.

use super::HandRequest;
use super::applies_to::{self, EditedClips};
use super::effect_list::{self, EffectList};
use super::effect_presets::{self, PresetMenu};
use super::knob_owner::KnobOwner;
use super::knobs::{self, KnobPanel};
use super::live_preview::LivePreview;
use super::lut::{LutPlace, show_input};
use super::masks::{MaskPanel, add_mask_menu, show_effect_masks};
use super::rows::Edits;
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::effect_library::EffectLibrary;
use crate::effect_presets::EffectPresets;
use crate::model::creative::{EffectInstance, EffectKind};
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::EffectId;
use crate::model::mask::MaskOwner;
use crate::state::effect_choice::{ChosenEffect, EffectChoice, is_correction};
use crate::state::effect_note::{EffectAction, EffectNote, EffectSubject};
use crate::state::last_choice::LastChoice;
use crate::ui::effect_menu;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::chrome::{IconButtonSpec, icon_button_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed;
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
    pub(super) choice: &'a EffectChoice,
    pub(super) hand: Selection,
}

/// Список правок клипа и ручки той, что открыта.
pub(super) fn show_effect_stack(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    tools: EffectTools<'_>,
    reveal: Option<EffectId>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clips) = EditedClips::of(selection) else {
        return;
    };
    let clip = clips.clip;
    let instances = clip.effects().instances();
    let chosen = chosen_of(tools.choice, &clips);
    if chosen.is_none() && instances.is_empty() {
        return;
    }
    let list = EffectList {
        config,
        clips: &clips,
        chosen,
        offers_correction: offers_correction_to(&clips),
        availability,
    };
    ui.add_space(4.0);
    list.show(ui, edits);
    let Some(chosen) = chosen else {
        return;
    };
    edits.in_sight.push(LastChoice::Effect {
        clip: clip.id(),
        effect: chosen,
    });
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(2.0);
    match chosen {
        ChosenEffect::Offered => {
            ui.push_id(FIRST_CORRECTION, |ui| {
                show_offered_correction(ui, config, &clips, tools, availability, edits);
            });
        }
        ChosenEffect::Placed(effect) => {
            let Some(index) = instances.iter().position(|item| item.id() == effect) else {
                return;
            };
            let instance = &instances[index];
            let scope = if index == 0 && is_correction(instance) {
                FIRST_CORRECTION
            } else {
                ("effect", effect.value())
            };
            let opened = OpenedEffect {
                selection,
                clips: &clips,
                instance,
                is_revealed: reveal == Some(effect),
            };
            ui.push_id(scope, |ui| {
                deed::about(ui, [effect_list::named(instance)], |ui| {
                    show_placed_effect(ui, config, &opened, tools, availability, edits);
                });
            });
        }
    }
}

/// Какая правка открыта. У нескольких клипов открыть можно только ту, что есть у каждого.
pub(super) fn chosen_of(choice: &EffectChoice, clips: &EditedClips<'_>) -> Option<ChosenEffect> {
    let remembered = choice.of(clips.clip);
    let instances = clips.clip.effects().instances();
    let is_common = |chosen: &ChosenEffect| match chosen {
        ChosenEffect::Offered => false,
        ChosenEffect::Placed(effect) => {
            let mut instances = instances.iter();
            instances.any(|it| it.id() == *effect && clips.all_have(it))
        }
    };
    if clips.is_single() || remembered.as_ref().is_some_and(is_common) {
        return remembered;
    }
    if offers_correction_to(clips) {
        return Some(ChosenEffect::Offered);
    }
    let mut common = instances.iter().filter(|it| clips.all_have(it));
    let first = common.clone().find(|it| is_correction(it));
    let opened = first.or_else(|| common.next());
    opened.map(|it| ChosenEffect::Placed(it.id()))
}

fn offers_correction_to(clips: &EditedClips<'_>) -> bool {
    clips.clip.accepts_effects_on(EffectTarget::Picture) && clips.lack_correction()
}

/// Открытая правка и клипы, на которых её меняют.
struct OpenedEffect<'a> {
    selection: &'a InspectorSelection<'a>,
    clips: &'a EditedClips<'a>,
    instance: &'a EffectInstance,
    /// Её только что добавили: панель прокручивается к ней.
    is_revealed: bool,
}

/// Имя открытой правки, её ручки и маски.
fn show_placed_effect(
    ui: &mut Ui,
    config: &AppConfig,
    opened: &OpenedEffect<'_>,
    tools: EffectTools<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let OpenedEffect {
        selection,
        clips,
        instance,
        ..
    } = *opened;
    let owner = KnobOwner::Clip {
        selection,
        clip: clips.clip,
        instance,
    };
    let masks = tools.masks;
    let row = EffectRow {
        clips,
        instance,
        masks,
        hand: tools.hand,
        library: tools.library,
        presets: PresetMenu {
            config,
            owner,
            presets: tools.presets,
            availability,
        },
    };
    let header = ui.scope(|ui| effect_header(ui, config, &row, availability, edits));
    if opened.is_revealed {
        header.response.scroll_to_me(None);
    }
    applies_to::show(ui, config, clips, instance, availability, edits);
    show_notes(ui, config, tools, owner, availability, edits);
    // Сначала где правка работает, потом что она делает.
    let masked = MaskOwner::Effect(instance.id());
    show_effect_masks(ui, config, selection, masked, masks, availability, edits);
    let panel = KnobPanel {
        config,
        owner,
        availability,
        frame_aspect: masks.frame.aspect_ratio(),
    };
    effect_parameters(ui, &panel, edits);
}

/// Коррекция, готовая к работе: на клип она ложится от первого движения любой ручки, искать её в
/// библиотеке не нужно.
fn show_offered_correction(
    ui: &mut Ui,
    config: &AppConfig,
    clips: &EditedClips<'_>,
    tools: EffectTools<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let kind = EffectKind::from(BuiltInEffect::Correction);
    ui.horizontal(|row| {
        row.set_height(HEADER_HEIGHT);
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            hand_button(end, config, tools.hand, availability, edits);
            end.with_layout(Layout::left_to_right(Align::Center), |rest| {
                rest.label(RichText::new(kind.label()).color(config.theme.text_primary));
            });
        });
    });
    deed::leading(ui, &["effect.add", "effect.add_shared"], |ui| {
        applies_to::show_offered(ui, config, clips)
    });
    let panel = KnobPanel {
        config,
        owner: KnobOwner::Offered { clips, kind: &kind },
        availability,
        frame_aspect: tools.masks.frame.aspect_ratio(),
    };
    knobs::show(ui, &panel, edits);
}

/// Берёт и убирает руку, которая правит цвет прямо на кадре.
fn hand_button(
    ui: &mut Ui,
    config: &AppConfig,
    hand: Selection,
    availability: Availability,
    edits: &mut Edits,
) {
    let (hint, request) = match hand {
        Selection::Normal => ("Edit on the picture: drag a color", HandRequest::TakeOut),
        Selection::Selected => ("Finish editing on the picture", HandRequest::PutAway),
    };
    let spec = IconButtonSpec {
        size: ICON_BUTTON,
        kind: IconKind::Dropper,
        color: config.theme.text_secondary,
        selection: hand,
        tooltip: hint,
    };
    if icon_button_with(ui, spec, availability, config).clicked() {
        edits.hand = Some(request);
    }
}

/// Строка с именем эффекта и его кнопками.
struct EffectRow<'a> {
    clips: &'a EditedClips<'a>,
    instance: &'a EffectInstance,
    masks: MaskPanel<'a>,
    hand: Selection,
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
        masks,
        library,
        ..
    } = *effect_row;
    let clip = effect_row.clips.clip;
    let is_known = instance.kind().target().is_some();
    let accepts_masks = clip.accepts_masks() && is_known;
    let effect = instance.id();
    let title = instance.title();
    ui.horizontal(|row| {
        row.set_height(HEADER_HEIGHT);
        row.with_layout(Layout::right_to_left(Align::Center), |end| {
            end.add_space(4.0);
            if deed::leading(end, &["effect.remove"], |end| {
                small_button(end, IconKind::Trash, "Remove effect", availability, config)
            }) {
                edits.commands.extend(effect_row.clips.remove(instance));
            }
            deed::leading(end, &["effect.set", "shelf.put"], |end| {
                show_effect_menu(end, &effect_row.presets, library, edits)
            });
            // Маска ограничивает место на картинке: у звукового эффекта его нет.
            if accepts_masks {
                let hint = "Limit the effect with a mask";
                let button = icon_response(end, IconKind::Mask, hint, availability, config);
                let owner = MaskOwner::Effect(effect);
                add_mask_menu(&button, config, clip, owner, masks, edits);
            }
            if is_correction(instance) {
                hand_button(end, config, effect_row.hand, availability, edits);
            }
            // Имя занимает остаток строки: у таблиц цвета оно бывает длиннее самой панели.
            end.with_layout(Layout::left_to_right(Align::Center), |rest| {
                let name = RichText::new(title).color(config.theme.text_primary);
                rest.add(Label::new(name).truncate()).on_hover_text(title);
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
    let Some(kind) = owner.effect() else {
        return;
    };
    let mut offers = library.offers_for_placed(kind);
    if !availability.is_enabled() {
        // На запертой дорожке эффект не меняется, но посмотреть и забрать его можно.
        offers.retain(|offer| !offer.changes_the_clip());
    }
    let preset_owner = effect_presets::owner(kind);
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
        && let Some(code) = owner.effect().and_then(|kind| library.other_version(kind))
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
