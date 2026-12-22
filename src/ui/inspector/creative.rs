//! Инспектор титров, эффектов и переходов.
//!
//! Ручки эффектов рисуются по каталогу [`crate::model::effects`]: отдельной вёрстки под
//! каждый эффект нет.

use super::keys::keyframe_controls;
use super::masks::{MaskPanel, add_mask_menu, show_effect_masks};
use super::rows::{
    DragLifecycle, Edits, NumberRowSpec, RIGHT_MARGIN, label_column, number_row, section_header,
};
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::editor::style_edit::command_for_knob;
use crate::editor::transition_edit::{longest_transition, remove_transition, resize_transition};
use crate::model::creative::{
    EffectInstance, EffectKind, EffectPlacement, TextAlignment, TextColor, TextStyle, Transition,
    TransitionKind,
};
use crate::model::effects::BuiltInTransition;
use crate::model::ids::{ClipId, EffectId, TransitionId};
use crate::model::keyframe::KeyframeParameter;
use crate::model::mask::MaskOwner;
use crate::model::project::{Clip, LinkPolicy, Project, Track};
use crate::model::time::Time;
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::{IconButtonSpec, icon_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_marked_row;
use crate::widgets::segmented::{self, segmented};
use egui::widgets::color_picker::{Alpha, color_edit_button_srgba};
use egui::{Align, Color32, Layout, Popup, Ui, Vec2};

const FONT_SIZE: std::ops::RangeInclusive<f32> = 8.0..=400.0;
/// Самый длинный переход, который предлагает ползунок.
const MAX_TRANSITION_SECONDS: f64 = 5.0;
const ICON_BUTTON: f32 = 20.0;

/// Размер, цвет и выравнивание текста; правка действует на все выделенные титры.
pub(super) fn show_text_style(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let value = selection.text_style_value();
    // При разных стилях ползунок честно показывает «Mixed», а правка задаёт общий стиль.
    let style = value.single().copied().unwrap_or_default();
    let mut next = style;
    let size = match value.single() {
        Some(style) => PropertyValue::Single(f32::from(style.font_size_points())),
        None => PropertyValue::Mixed,
    };
    let row = NumberRowSpec {
        label: "Font size",
        id_salt: "font-size",
        range: FONT_SIZE,
        suffix: "",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
    };
    if let Some(size) = number_row(ui, config, row, size, availability, &mut edits.drag).value {
        next = TextStyle::new(size as u16, next.color(), next.alignment());
    }
    ui.horizontal(|row| {
        label_column(row, "Text color", config);
        if let Some(color) = color_button(row, style.color(), availability, &mut edits.drag) {
            next = TextStyle::new(next.font_size_points(), color, next.alignment());
        }
    });
    // Строка сразу нужной высоты: подпись встаёт по середине переключателя.
    let row_size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    ui.allocate_ui_with_layout(row_size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Alignment", config);
        let mut alignment = next.alignment();
        // Правый край вровень с числовыми полями.
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, 0.0), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            let choices = [
                (TextAlignment::Left, "Left"),
                (TextAlignment::Center, "Center"),
                (TextAlignment::Right, "Right"),
            ];
            segmented(place, &choices, &mut alignment, config);
        });
        next = TextStyle::new(next.font_size_points(), next.color(), alignment);
    });
    if next != style
        && let Some(command) = selection.set_text_style(next)
    {
        edits.commands.push(command);
    }
}

/// Кнопка с палитрой. Всё, что меняется одним движением мыши, станет одной записью истории.
fn color_button(
    ui: &mut Ui,
    color: TextColor,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> Option<TextColor> {
    let editing_id = ui.make_persistent_id("text-color-editing");
    let mut picked =
        Color32::from_rgba_unmultiplied(color.red(), color.green(), color.blue(), color.alpha());
    let before = picked;
    ui.add_enabled_ui(availability.is_enabled(), |ui| {
        // Сложение цветов (`Additive`) титру не подходит: у него обычная непрозрачность.
        color_edit_button_srgba(ui, &mut picked, Alpha::OnlyBlend).on_hover_text("Text color");
    });
    let changed = picked != before;
    let editing = ui.data(|data| data.get_temp::<bool>(editing_id)) == Some(true);
    if changed && !editing {
        drag.started = true;
        ui.data_mut(|data| data.insert_temp(editing_id, true));
    } else if editing && !ui.input(|input| input.pointer.any_down()) {
        drag.finished = true;
        ui.data_mut(|data| data.remove_temp::<bool>(editing_id));
    }
    let [red, green, blue, alpha] = picked.to_srgba_unmultiplied();
    changed.then(|| TextColor::rgba(red, green, blue, alpha))
}

/// Эффекты одного клипа в порядке применения.
pub(super) fn show_effect_stack(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    masks: MaskPanel<'_>,
    reveal: Option<EffectId>,
    availability: Availability,
    edits: &mut Edits,
) {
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
            };
            effect_header(ui, config, &row, availability, edits);
            effect_parameters(ui, config, selection, clip, instance, availability, edits);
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
        ..
    } = *effect_row;
    let clip = effect_row.clip.id();
    let is_known = matches!(instance.kind(), EffectKind::BuiltIn(_));
    let accepts_masks = effect_row.clip.accepts_masks() && is_known;
    let effect = instance.id();
    let label = instance.kind().label();
    ui.horizontal(|row| {
        let state = Selection::of(instance.enabled());
        if toggle_switch_with(row, state, &label, availability, config).clicked() {
            edits.commands.push(EditorCommand::SetClipEffectEnabled {
                clip,
                effect,
                enabled: !instance.enabled(),
            });
        }
        row.colored_label(config.theme.text_primary, &*label);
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
            // Маска ограничивает место на картинке: у звукового эффекта его нет.
            if accepts_masks {
                let hint = "Limit the effect with a mask";
                let button = icon_response(end, IconKind::Mask, hint, availability, config);
                let owner = MaskOwner::Effect(effect);
                add_mask_menu(&button, config, clip, owner, masks, edits);
            }
        });
    });
    if matches!(instance.kind(), EffectKind::Unknown { .. }) {
        ui.colored_label(
            config.theme.text_secondary,
            "Made in a newer version: kept in the project, but not shown.",
        );
    }
}

fn effect_parameters(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    clip: &Clip,
    instance: &EffectInstance,
    availability: Availability,
    edits: &mut Edits,
) {
    let EffectKind::BuiltIn(settings) = instance.kind() else {
        return;
    };
    let effect = instance.id();
    for knob in settings.effect().parameters() {
        let parameter = KeyframeParameter::Effect {
            effect,
            key: knob.key,
        };
        let Some(shown) = clip.parameter_at(parameter, selection.playhead()) else {
            continue;
        };
        let spec = NumberRowSpec {
            label: knob.label,
            id_salt: knob.key,
            range: knob.min as f32..=knob.max as f32,
            suffix: knob.unit.suffix(),
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        };
        let shown = PropertyValue::Single(shown);
        let row = number_row(ui, config, spec, shown, availability, &mut edits.drag);
        if let Some(value) = row.value {
            let command = command_for_knob(clip, effect, knob.key, selection.moment(), value);
            edits.commands.extend(command);
        }
        let slot = row.key_slot;
        keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    }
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
