//! Инспектор титров, эффектов и переходов.
//!
//! Ручки эффектов рисует [`super::knobs`] по их описанию.

use super::effect_presets::{self, PresetMenu};
use super::knobs::{self, KnobPanel};
use super::live_preview::LivePreview;
use super::lut::{LutPlace, show_input};
use super::masks::{MaskPanel, add_mask_menu, show_effect_masks};
use super::rows::{Edits, NumberRowSpec, TypedRange, label_column, number_row, section_header};
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::editor::transition_edit::{longest_transition, remove_transition, resize_transition};
use crate::effect_library::EffectLibrary;
use crate::effect_presets::EffectPresets;
use crate::model::creative::{
    EffectInstance, EffectKind, EffectPlacement, Transition, TransitionKind,
};
use crate::model::effects::BuiltInTransition;
use crate::model::ids::{ClipId, EffectId, TransitionId};
use crate::model::mask::MaskOwner;
use crate::model::project::{Clip, LinkPolicy, Project, Track};
use crate::model::time::Time;
use crate::state::effect_note::{EffectAction, EffectNote};
use crate::ui::effect_menu;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::{IconButtonSpec, icon_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::{menu_marked_row, menu_separator};
use egui::{Align, Label, Layout, Popup, PopupCloseBehavior, RichText, Ui, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// Самый длинный переход, который предлагает ползунок.
const MAX_TRANSITION_SECONDS: f64 = 5.0;
const ICON_BUTTON: f32 = 20.0;
const EFFECT_MENU_WIDTH: f32 = 180.0;

/// Что инспектору эффектов нужно знать кроме самого клипа.
#[derive(Clone, Copy)]
pub(super) struct EffectTools<'a> {
    pub(super) masks: MaskPanel<'a>,
    pub(super) notes: &'a HashMap<EffectId, Vec<EffectNote>>,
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
    if instances.is_empty() {
        return;
    }
    let _ = section_header(ui, config, "Effects", None, availability);
    for (index, instance) in instances.iter().enumerate() {
        let shown = ui.push_id(("effect", instance.id().value()), |ui| {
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
            let row = EffectRow {
                clip,
                instance,
                neighbours: &neighbours,
                masks,
                library: tools.library,
                presets: PresetMenu {
                    config,
                    selection,
                    clip,
                    instance,
                    presets: tools.presets,
                    availability,
                },
            };
            effect_header(ui, config, &row, availability, edits);
            for note in tools.notes.get(&instance.id()).into_iter().flatten() {
                show_note(ui, config, &row, note, availability, edits);
            }
            let panel = KnobPanel {
                config,
                selection,
                clip,
                instance,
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
fn show_effect_menu(
    ui: &mut Ui,
    presets: &PresetMenu<'_>,
    library: &EffectLibrary,
    edits: &mut Edits,
) {
    let PresetMenu {
        config,
        instance,
        availability,
        ..
    } = *presets;
    let mut offers = library.offers_for_placed(instance.kind());
    if !availability.is_enabled() {
        // На запертой дорожке эффект не меняется, но посмотреть и забрать его можно.
        offers.retain(|offer| !offer.changes_the_clip());
    }
    let preset_owner = effect_presets::owner(instance);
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
            edits.effect = Some((instance.id(), action));
        }
        if let Some(effect) = preset_owner {
            if !offers.is_empty() {
                menu_separator(menu, config);
            }
            effect_presets::show(menu, &button, presets, effect, edits);
        }
    });
}

/// Пояснение: эффект проверяется, тяжёлый, выключен или есть другая его версия.
fn show_note(
    ui: &mut Ui,
    config: &AppConfig,
    row: &EffectRow<'_>,
    note: &EffectNote,
    availability: Availability,
    edits: &mut Edits,
) {
    let shown = ui.colored_label(config.theme.text_secondary, &note.text);
    let effect = row.instance.id();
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
        edits.effect = Some((effect, action));
    } else if button.hovered()
        && action == EffectAction::Update
        && let Some(code) = row.library.other_version(row.instance.kind())
    {
        // Разницу между версиями видно до нажатия.
        edits.preview = Some(LivePreview::OtherVersion {
            clip: row.clip.id(),
            effect,
            code: Arc::clone(code),
        });
    }
    if let Some(details) = details {
        button.on_hover_text(details);
    }
}

fn effect_parameters(ui: &mut Ui, panel: &KnobPanel<'_>, edits: &mut Edits) {
    if let EffectKind::Lut(settings) = panel.instance.kind() {
        let place = LutPlace {
            clip: panel.clip.id(),
            effect: panel.instance.id(),
        };
        let availability = panel.availability;
        show_input(
            ui,
            panel.config,
            panel.selection,
            place,
            settings,
            availability,
            edits,
        );
    }
    knobs::show(ui, panel, edits);
}

/// Что нужно знать о переходах, чтобы их править: они принадлежат паре клипов, а не одному.
#[derive(Clone, Copy)]
pub(super) struct TransitionContext<'a> {
    pub document: &'a Project,
    /// Переход, выделенный на таймлайне вместо клипов.
    pub selected: Option<TransitionId>,
    pub links: LinkPolicy,
}

impl<'a> TransitionContext<'a> {
    pub fn selected_transition(self) -> Option<&'a Transition> {
        let selected = self.selected?;
        let mut transitions = self.document.transitions().iter();
        transitions.find(|item| item.id() == selected)
    }
}

/// Свойства перехода, выделенного на таймлайне.
pub(super) fn show_transition(
    ui: &mut Ui,
    config: &AppConfig,
    context: TransitionContext<'_>,
    transition: &Transition,
    edits: &mut Edits,
) {
    let is_locked = context
        .document
        .track_of_clip(transition.outgoing())
        .is_some_and(Track::locked);
    let availability = if is_locked {
        Availability::disabled(TRACK_LOCKED_REASON)
    } else {
        Availability::enabled()
    };
    let _ = section_header(ui, config, "Transition", None, availability);
    transition_rows(ui, config, context, transition, availability, edits);
}

/// Переходы на обоих краях выделенного клипа.
pub(super) fn show_transitions(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    context: TransitionContext<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let document = context.document;
    let Some(clip) = selection.single_clip().map(|clip| clip.id()) else {
        return;
    };
    let edges = [
        (
            "Transition in",
            Transition::incoming as fn(&Transition) -> ClipId,
        ),
        ("Transition out", Transition::outgoing),
    ];
    for (title, side) in edges {
        let Some(transition) = document
            .transitions()
            .iter()
            .find(|item| side(item) == clip)
        else {
            continue;
        };
        let _ = section_header(ui, config, title, None, availability);
        ui.push_id(("transition", transition.id().value()), |ui| {
            transition_rows(ui, config, context, transition, availability, edits);
        });
    }
}

fn transition_rows(
    ui: &mut Ui,
    config: &AppConfig,
    context: TransitionContext<'_>,
    transition: &Transition,
    availability: Availability,
    edits: &mut Edits,
) {
    let TransitionContext {
        document, links, ..
    } = context;
    let id = transition.id();
    ui.horizontal(|row| {
        label_column(row, "Style", config);
        let button = egui::Button::new(transition.kind().label());
        let button = row.add_enabled(availability.is_enabled(), button);
        Popup::menu(&button).show(|menu| {
            for kind in BuiltInTransition::ALL.map(TransitionKind::BuiltIn) {
                let current = *transition.kind() == kind;
                if menu_marked_row(menu, kind.label(), current, config).clicked() {
                    edits.commands.push(EditorCommand::SetTransitionKind {
                        transition: id,
                        kind,
                    });
                }
            }
        });
        if small_button(
            row,
            IconKind::Trash,
            "Remove transition",
            availability,
            config,
        ) {
            edits.commands.push(remove_transition(document, id, links));
        }
    });
    let longest = longest_transition(document, transition)
        .as_secs_f64()
        .min(MAX_TRANSITION_SECONDS);
    let frame = document.settings().frame_rate().frame_duration();
    let row = NumberRowSpec {
        label: "Duration",
        id_salt: "transition-duration",
        range: frame.as_secs_f64() as f32..=longest as f32,
        typed: TypedRange::AsSlider,
        suffix: "s",
        decimals: 2,
        step: 0.05,
        scale: SliderScale::Linear,
    };
    let seconds = PropertyValue::Single(transition.duration().as_secs_f64() as f32);
    if let Some(seconds) = number_row(ui, config, row, seconds, availability, &mut edits.drag).value
        && let Ok(duration) = Time::try_from_secs_f64(f64::from(seconds).min(longest))
    {
        edits
            .commands
            .push(resize_transition(document, id, duration, links));
    }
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
