//! Секции контекстного инспектора и контролы их свойств.
//!
//! Здесь живёт только представление и сбор `EditorAction`. Значения, capabilities и адресация
//! клипов приходят из `selection_view`, а единственной точкой мутации остаётся контроллер.

use super::blend::show_blend_mode;
use super::masks::{MaskPanel, show_clip_masks};
use egui::{Button, Key, TextEdit, Ui};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::clip_style::{ClipStyle, CropEdge, ObjectAlignment};
use crate::model::effects::EffectTarget;
use crate::model::ids::EffectId;
use crate::model::keyframe::StyleParameter;
use crate::model::project::{ClipFades, Speed};
use crate::model::settings::FrameSize;
use crate::theme::fonts;
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::{IconButtonSpec, icon_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::segmented::segmented;

use super::keys::keyframe_controls;
use super::rows::{DragLifecycle, Edits, NumberRowSpec, label_column, number_row, section_header};
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};
use super::timing;
use super::{InspectorOutcome, compound, creative};

/// Ограничение позиции определяется размером проекта, а не магической константой панели.
const POSITION_STEP: f64 = 1.0;
/// Допустимый диапазон вращения в градусах.
const ROTATION_MIN: f64 = -180.0;
const ROTATION_MAX: f64 = 180.0;
/// Поворот хранит десятые градуса и показывает их без скрытого округления.
const ROTATION_STEP: f64 = 0.1;
const ROTATION_DECIMALS: u8 = 1;
/// Opacity и volume — проценты уровня клипа, не параметры мониторинга.
const PERCENT_MIN: f32 = 0.0;
const PERCENT_MAX: f32 = 200.0;
/// Crop оставляет минимум видимой области: окончательную пару границ нормализует модель.
const CROP_MAX_PERCENT: f64 = 95.0;
/// Ширина поля текста в инспекторе.
const TEXT_ROWS: usize = 2;
const TEXT_RIGHT_MARGIN: f32 = 12.0;
const SWITCH_INSET: f32 = 6.0;

/// Текст на момент, когда поле получило фокус: к нему возвращает `Escape`.
#[derive(Debug, Clone, Default, PartialEq)]
struct TextBefore(String);

/// Нарисовать контекстный инспектор поверх свежего selection view.
pub(crate) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    transitions: creative::TransitionContext<'_>,
    masks: MaskPanel<'_>,
    // Эффект, который только что добавили.
    added_effect: Option<EffectId>,
) -> InspectorOutcome {
    if let Some(transition) = transitions.selected_transition() {
        let mut edits = Edits::default();
        ui.push_id(("inspector-transition", transition.id().value()), |ui| {
            creative::show_transition(ui, config, transitions, transition, &mut edits);
        });
        return outcome(edits, None);
    }
    if selection.is_empty() {
        ui.add_space(12.0);
        ui.colored_label(
            config.theme.text_secondary,
            "Select a clip to edit its properties.",
        );
        return InspectorOutcome::default();
    }

    // Новый scope — ключ защиты от stale number/text draft после смены одного selection на другой.
    ui.push_id(("inspector-selection", selection.scope_key()), |ui| {
        let availability = if selection.is_editable() {
            Availability::enabled()
        } else {
            Availability::disabled(TRACK_LOCKED_REASON)
        };
        let mut edits = Edits::default();

        selection_summary(ui, config, selection);
        let document = transitions.document;
        compound::show(ui, config, selection, document, availability, &mut edits);
        let reveal = effect_to_reveal(ui, selection, added_effect);
        let tab = choose_tab(ui, config, selection, reveal.map(|(target, _)| target));
        let part = selection.part(tab);
        ui.push_id(tab_label(tab), |ui| match tab {
            EffectTarget::Picture => {
                show_picture(ui, config, &part, masks, availability, &mut edits)
            }
            EffectTarget::Sound => show_audio(ui, config, &part, availability, &mut edits),
        });
        creative::show_effect_stack(
            ui,
            config,
            &part,
            masks,
            reveal.map(|(_, effect)| effect),
            availability,
            &mut edits,
        );
        creative::show_transitions(ui, config, &part, transitions, availability, &mut edits);
        // Скорость и общий сброс действуют на всё выделение: иначе звук разошёлся бы с видео.
        timing::show_fades(ui, config, &part, availability, &mut edits);
        // Скорость есть у материала, а у слоя его нет.
        let speed = if selection.capabilities().layer {
            None
        } else {
            timing::show_speed(ui, config, selection, availability, &mut edits)
        };
        show_global_reset(ui, selection, availability, &mut edits);

        outcome(edits, speed)
    })
    .inner
}

/// Команды кадра в границах жеста: протяжка ползунка — одна отмена.
///
/// Скорость двигает соседей и укорачивает переходы, поэтому каждый кадр считается от начала
/// протяжки: иначе ползунок, возвращённый на место, оставил бы монтаж другим.
fn outcome(edits: Edits, speed: Option<EditorCommand>) -> InspectorOutcome {
    let Edits {
        drag,
        commands,
        ready,
        seek,
        mask,
        blend_preview,
        request,
    } = edits;
    let mut actions = Vec::new();
    if drag.started {
        actions.push(EditorAction::BeginGesture);
    }
    actions.extend(commands.into_iter().map(EditorAction::Command));
    actions.extend(speed.map(EditorAction::Preview));
    if drag.finished {
        actions.push(EditorAction::CommitGesture);
    }
    if drag.typing_finished {
        actions.push(EditorAction::FinishTyping);
    }
    actions.extend(ready);
    InspectorOutcome {
        actions,
        seek,
        mask,
        blend_preview,
        request,
    }
}

/// Добавленный эффект и его вкладка — один раз: дальше пользователь листает сам.
fn effect_to_reveal(
    ui: &Ui,
    selection: &InspectorSelection<'_>,
    added: Option<EffectId>,
) -> Option<(EffectTarget, EffectId)> {
    let added = added?;
    let id = egui::Id::new("inspector-revealed-effect");
    if ui.data(|data| data.get_temp::<EffectId>(id)) == Some(added) {
        return None;
    }
    let target = [EffectTarget::Picture, EffectTarget::Sound]
        .into_iter()
        .find(|target| {
            let part = selection.part(*target);
            part.single_clip().is_some_and(|clip| {
                let effects = clip.effects().instances();
                effects.iter().any(|effect| effect.id() == added)
            })
        })?;
    ui.data_mut(|data| data.insert_temp(id, added));
    Some((target, added))
}

/// Вкладки «Video» и «Audio». Переключатель виден, только когда выделено и то и другое.
///
/// `reveal` открывает нужную вкладку сам: там появился эффект.
fn choose_tab(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    reveal: Option<EffectTarget>,
) -> EffectTarget {
    let has = |target| !selection.part(target).is_empty();
    if !(has(EffectTarget::Picture) && has(EffectTarget::Sound)) {
        return if has(EffectTarget::Sound) {
            EffectTarget::Sound
        } else {
            EffectTarget::Picture
        };
    }
    // Вкладка общая для всех клипов: сменив выделение, пользователь остаётся на ней.
    let id = egui::Id::new("inspector-tab");
    let mut tab = ui
        .data(|data| data.get_temp::<EffectTarget>(id))
        .unwrap_or(EffectTarget::Picture);
    tab = reveal.unwrap_or(tab);
    ui.add_space(6.0);
    let choices =
        [EffectTarget::Picture, EffectTarget::Sound].map(|target| (target, tab_label(target)));
    segmented(ui, &choices, &mut tab, config);
    ui.data_mut(|data| data.insert_temp(id, tab));
    tab
}

const fn tab_label(target: EffectTarget) -> &'static str {
    match target {
        EffectTarget::Picture => "Video",
        EffectTarget::Sound => "Audio",
    }
}

/// Свойства картинки: текст, положение, прозрачность, а у видео ещё обрезка и коррекция.
fn show_picture(
    ui: &mut Ui,
    config: &AppConfig,
    part: &InspectorSelection<'_>,
    masks: MaskPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let capabilities = part.capabilities();
    if capabilities.text {
        show_text(ui, config, part, availability, edits);
        creative::show_text_style(ui, config, part, availability, edits);
    }
    if !capabilities.layer {
        show_transform(ui, config, part, masks.frame, availability, edits);
    }
    show_opacity(ui, config, part, availability, edits);
    show_clip_masks(ui, config, part, masks, availability, edits);
    if capabilities.video {
        show_crop(ui, config, part, availability, edits);
        show_basic_correction(ui, config, part, availability, edits);
    }
}

/// Показать, относится ли панель к одному объекту или к атомарной multi-edit операции.
fn selection_summary(ui: &mut Ui, config: &AppConfig, selection: &InspectorSelection<'_>) {
    ui.add_space(8.0);
    // У пары «видео и его звук» имя общее, поэтому считаем только клипы одной природы.
    let part = selection.part(if selection.part(EffectTarget::Picture).is_empty() {
        EffectTarget::Sound
    } else {
        EffectTarget::Picture
    });
    let label = part.single_clip().map_or_else(
        || format!("{} clips selected", selection.len()),
        |clip| clip.title().to_owned(),
    );
    ui.add(egui::Label::new(fonts::strong(label, 13.0, config.theme.text_primary)).truncate());
    if !selection.is_editable() {
        ui.colored_label(config.theme.text_secondary, TRACK_LOCKED_REASON);
    }
}

/// Секция transform: reset меняет только scale/position/rotation, без audio и speed.
fn show_transform(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    if section_header(
        ui,
        config,
        "Transform",
        Some("Reset Position & Size"),
        availability,
    ) {
        edits.commands.extend(selection.reset_style(
            &[
                StyleParameter::PositionX,
                StyleParameter::PositionY,
                StyleParameter::Scale,
                StyleParameter::ScaleY,
                StyleParameter::Rotation,
            ],
            reset_transform,
        ));
    }

    let uniform = selection.style_value(|style| style.uniform_scale);
    let scale_x = selection.style_value(ClipStyle::scale_x);
    let scale_label = if uniform.single() == Some(&true) {
        "Scale"
    } else {
        "Scale X"
    };
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: scale_label,
            id_salt: "scale-x",
            range: 10.0..=200.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        },
        scale_x,
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| {
            style.set_scale_axes(value, style.scale_y());
        });
    }
    keyframe_controls(
        ui,
        config,
        selection,
        StyleParameter::Scale,
        row.key_slot,
        availability,
        edits,
    );

    match uniform {
        PropertyValue::Single(on) => {
            ui.horizontal(|row| {
                label_column(row, "Uniform scale", config);
                // Дорожки ползунков начинаются чуть правее своей рамки: тумблер стоит с ними в ряд.
                row.add_space(SWITCH_INSET);
                if toggle_switch_with(
                    row,
                    Selection::of(on),
                    "Uniform scale",
                    availability,
                    config,
                )
                .clicked()
                {
                    push_style_command(selection, edits, |style| {
                        style.set_uniform_scale(!on);
                    });
                }
            });
            if !on {
                let scale_y = selection.style_value(ClipStyle::scale_y);
                let spec = NumberRowSpec {
                    label: "Scale Y",
                    id_salt: "scale-y",
                    range: 10.0..=200.0,
                    suffix: "%",
                    decimals: 0,
                    step: 1.0,
                    scale: SliderScale::Linear,
                };
                let row = number_row(ui, config, spec, scale_y, availability, &mut edits.drag);
                if let Some(value) = row.value {
                    push_style_command(selection, edits, |style| {
                        style.set_scale_axes(style.scale_x(), value);
                    });
                }
                let (slot, parameter) = (row.key_slot, StyleParameter::ScaleY);
                keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
            }
        }
        PropertyValue::Mixed => {
            // Не изображаем включённый или выключенный тумблер там, где модель хранит оба.
            ui.colored_label(
                config.theme.text_secondary,
                "Uniform scale: Mixed — select one mode before editing Scale Y.",
            );
        }
    }

    let half_width = frame.width() as f32 / 2.0;
    let half_height = frame.height() as f32 / 2.0;
    show_position_axis(
        ui,
        config,
        selection,
        "Position X",
        "position-x",
        StyleParameter::PositionX,
        half_width,
        |style| style.pos_x,
        |style, value| style.pos_x = value,
        availability,
        edits,
    );
    show_position_axis(
        ui,
        config,
        selection,
        "Position Y",
        "position-y",
        StyleParameter::PositionY,
        half_height,
        |style| style.pos_y,
        |style, value| style.pos_y = value,
        availability,
        edits,
    );
    let rotation = selection.style_value(|style| style.rotation);
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Rotation",
            id_salt: "rotation",
            range: ROTATION_MIN as f32..=ROTATION_MAX as f32,
            suffix: "°",
            decimals: ROTATION_DECIMALS,
            step: ROTATION_STEP,
            scale: SliderScale::Linear,
        },
        rotation,
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| style.rotation = value);
    }
    keyframe_controls(
        ui,
        config,
        selection,
        StyleParameter::Rotation,
        row.key_slot,
        availability,
        edits,
    );
    show_alignment(ui, config, selection, frame, availability, edits);
}

/// Выравнивание остаётся частью transform: меняются только позиционные bounds объекта.
fn show_alignment(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    ui.horizontal_wrapped(|row| {
        label_column(row, "Align", config);
        for (icon, label, alignment) in [
            (IconKind::AlignLeft, "Align left", ObjectAlignment::Left),
            (
                IconKind::AlignCenter,
                "Align center",
                ObjectAlignment::Center,
            ),
            (IconKind::AlignRight, "Align right", ObjectAlignment::Right),
            (IconKind::AlignTop, "Align top", ObjectAlignment::Top),
            (
                IconKind::AlignMiddle,
                "Align middle",
                ObjectAlignment::Middle,
            ),
            (
                IconKind::AlignBottom,
                "Align bottom",
                ObjectAlignment::Bottom,
            ),
        ] {
            if icon_button_with(
                row,
                IconButtonSpec {
                    size: 22.0,
                    kind: icon,
                    color: config.theme.text_secondary,
                    selection: Selection::Normal,
                    tooltip: label,
                },
                availability,
                config,
            )
            .clicked()
            {
                push_style_command(selection, edits, |style| {
                    style.align_to_frame(alignment, frame);
                });
            }
        }
    });
}

/// Отобразить одну позиционную ось, для которой размер project frame задаёт диапазон.
#[allow(clippy::too_many_arguments)]
fn show_position_axis(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    label: &'static str,
    id_salt: &'static str,
    parameter: StyleParameter,
    extent: f32,
    read: impl Fn(&ClipStyle) -> f32,
    write: impl Fn(&mut ClipStyle, f32) + Copy,
    availability: Availability,
    edits: &mut Edits,
) {
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label,
            id_salt,
            range: -extent..=extent,
            suffix: "px",
            decimals: 0,
            step: POSITION_STEP,
            scale: SliderScale::Linear,
        },
        selection.style_value(read),
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| write(style, value));
    }
    keyframe_controls(
        ui,
        config,
        selection,
        parameter,
        row.key_slot,
        availability,
        edits,
    );
}

/// Crop доступен только видео/image: аудио- и text-клипам эта геометрия бессмысленна.
fn show_crop(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let edges = [
        (CropEdge::Left, StyleParameter::CropLeft, "crop-left"),
        (CropEdge::Right, StyleParameter::CropRight, "crop-right"),
        (CropEdge::Top, StyleParameter::CropTop, "crop-top"),
        (CropEdge::Bottom, StyleParameter::CropBottom, "crop-bottom"),
    ];
    if section_header(ui, config, "Crop", Some("Reset Crop"), availability) {
        let parameters = edges.map(|(_, parameter, _)| parameter);
        edits
            .commands
            .extend(selection.reset_style(&parameters, |style| {
                style.set_crop(ClipStyle::default().crop());
            }));
    }
    for (edge, parameter, id_salt) in edges {
        let spec = NumberRowSpec {
            label: parameter.label(),
            id_salt,
            range: 0.0..=CROP_MAX_PERCENT as f32,
            suffix: "%",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        };
        // Модель хранит долю, а человек видит проценты.
        let value = selection.style_value(|style| parameter.read(style));
        let row = number_row(ui, config, spec, value, availability, &mut edits.drag);
        if let Some(value) = row.value {
            push_style_command(selection, edits, |style| {
                style.set_crop(style.crop().with_edge(edge, value / 100.0));
            });
        }
        let slot = row.key_slot;
        keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    }
}

/// Непрозрачность — часть clip style, но не заменяет и не показывает audio monitor volume.
fn show_opacity(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // У слоя непрозрачность — сила эффекта: картинка под ним остаётся на месте.
    let (label, reset) = if selection.capabilities().layer {
        ("Strength", "Reset Strength")
    } else {
        ("Opacity", "Reset Opacity")
    };
    if section_header(ui, config, label, Some(reset), availability) {
        edits
            .commands
            .extend(selection.reset_style(&[StyleParameter::Opacity], |style| {
                let default = ClipStyle::default();
                style.opacity = default.opacity;
                style.blend = default.blend;
            }));
    }
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label,
            id_salt: "opacity",
            range: PERCENT_MIN..=100.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        },
        selection.style_value(|style| style.opacity),
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| style.opacity = value);
    }
    keyframe_controls(
        ui,
        config,
        selection,
        StyleParameter::Opacity,
        row.key_slot,
        availability,
        edits,
    );
    show_blend_mode(ui, config, selection, availability, edits);
}

/// Базовая корректировка хранится в едином style; preview-mock честно сообщает своё ограничение.
fn show_basic_correction(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let rows = [
        (StyleParameter::Exposure, "exposure"),
        (StyleParameter::Saturation, "saturation"),
    ];
    let title = "Basic correction";
    if section_header(ui, config, title, Some("Reset correction"), availability) {
        let parameters = rows.map(|(parameter, _)| parameter);
        edits
            .commands
            .extend(selection.reset_style(&parameters, |style| {
                let default = ClipStyle::default();
                style.exposure = default.exposure;
                style.saturation = default.saturation;
            }));
    }
    for (parameter, id_salt) in rows {
        let spec = NumberRowSpec {
            label: parameter.label(),
            id_salt,
            range: -100.0..=100.0,
            suffix: "",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        };
        let value = selection.style_value(|style| parameter.read(style));
        let row = number_row(ui, config, spec, value, availability, &mut edits.drag);
        if let Some(value) = row.value {
            push_style_command(selection, edits, |style| parameter.write(style, value));
        }
        let slot = row.key_slot;
        keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
    }
}

/// Звуковая секция показывается только audio clips и явно называет уровень клипа.
fn show_audio(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if section_header(ui, config, "Audio", Some("Reset clip volume"), availability) {
        edits
            .commands
            .extend(selection.reset_style(&[StyleParameter::Volume], |style| {
                style.volume = ClipStyle::default().volume;
            }));
    }
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip volume",
            id_salt: "clip-volume",
            range: PERCENT_MIN..=PERCENT_MAX,
            suffix: "%",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
        },
        selection.style_value(|style| style.volume),
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| style.volume = value);
    }
    keyframe_controls(
        ui,
        config,
        selection,
        StyleParameter::Volume,
        row.key_slot,
        availability,
        edits,
    );
}

/// Текст — содержимое клипа, поэтому идёт отдельной командой, а не через `ClipStyle`.
fn show_text(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let _ = section_header(ui, config, "Text", None, availability);
    if let Some(text) = text_editor(ui, selection.text_value(), availability, &mut edits.drag) {
        edits.commands.extend(selection.set_text(text));
    }
}

/// Поле текста титра. Картинка меняется с каждой буквой, Enter начинает новую строку.
///
/// `Escape` возвращает текст, с которого начали. При смене выделения или значения документа
/// незаконченный набор забывается.
fn text_editor(
    ui: &mut Ui,
    value: PropertyValue<String>,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> Option<String> {
    let id = ui.make_persistent_id("text-content");
    let current = value.single().cloned().unwrap_or_default();
    let before = ui.data(|data| data.get_temp::<TextBefore>(id));
    let mut text = current.clone();
    let mut editor = TextEdit::multiline(&mut text)
        .id(id)
        .desired_rows(TEXT_ROWS)
        .desired_width(ui.available_width() - TEXT_RIGHT_MARGIN);
    if value.is_mixed() {
        editor = editor.hint_text("Mixed — type to replace");
    }
    // `add_enabled` сохраняет место и оформляет недоступность, но не пропускает ввод на замке.
    let response = ui.add_enabled(availability.is_enabled(), editor);
    let response = response.on_hover_text("Text content");
    if !availability.is_enabled() {
        return None;
    }
    if response.gained_focus() {
        ui.data_mut(|data| data.insert_temp(id, TextBefore(current.clone())));
    }
    if response.lost_focus() {
        drag.typing_finished = true;
        ui.data_mut(|data| data.remove_temp::<TextBefore>(id));
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            return before.map(|TextBefore(text)| text);
        }
    }
    (text != current).then_some(text)
}

/// Глобальный reset остаётся отдельным, явно названным действием.
fn show_global_reset(
    ui: &mut Ui,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    ui.add_space(16.0);
    // Кнопка не бирюзовая: этим цветом выделены главные действия, а сброс стирает работу.
    let reset = Button::new("Reset all clip properties");
    if ui.add_enabled(availability.is_enabled(), reset).clicked() {
        // Группа применяется целиком: вид, скорость и нарастания не расходятся.
        let parts: Vec<EditorCommand> = [
            selection.reset_style(&StyleParameter::ALL, |current| {
                *current = ClipStyle::default();
            }),
            selection.set_reversed(false),
            selection.set_speed(Speed::NORMAL),
            selection.change_fades(|_| ClipFades::default()),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !parts.is_empty() {
            edits.commands.push(EditorCommand::Group(parts));
        }
    }
}

/// Добавить непустую command selection view в буфер действий панели.
fn push_style_command(
    selection: &InspectorSelection<'_>,
    edits: &mut Edits,
    change: impl FnMut(&mut ClipStyle),
) {
    if let Some(command) = selection.change_style(change) {
        edits.commands.push(command);
    }
}

/// Reset transform не касается crop, opacity, audio, коррекции и скорости.
fn reset_transform(style: &mut ClipStyle) {
    let default = ClipStyle::default();
    style.set_uniform_scale(default.uniform_scale);
    style.set_scale_axes(default.scale_x(), default.scale_y());
    style.pos_x = default.pos_x;
    style.pos_y = default.pos_y;
    style.rotation = default.rotation;
}
