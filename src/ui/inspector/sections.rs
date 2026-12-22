//! Секции контекстного инспектора и контролы их свойств.
//!
//! Здесь живёт только представление и сбор `EditorAction`. Значения, capabilities и адресация
//! клипов приходят из `selection_view`, а единственной точкой мутации остаётся контроллер.

use egui::{Button, Key, Sense, TextEdit, Ui, Vec2};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::clip_style::{ClipStyle, CropInsets, ObjectAlignment};
use crate::model::effects::EffectTarget;
use crate::model::ids::EffectId;
use crate::model::keyframe::{KeyframeInterpolation, KeyframeParameter};
use crate::model::media::MediaKind;
use crate::model::project::{ClipFades, Project, Speed};
use crate::model::settings::FrameSize;
use crate::model::time::Time;
use crate::widgets::chrome::{
    IconButtonSpec, icon_button_with, report_button_accessibility, toggle_switch_with,
};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::diamond::{DiamondFill, paint_diamond};
use crate::widgets::icons::IconKind;
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};

use super::creative;
use super::rows::{
    DragLifecycle, FIELD_WIDTH, NumberRowSpec, label_column, number_row, section_header,
};
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};
use super::timing;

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

/// Текст на момент, когда поле получило фокус: к нему возвращает `Escape`.
#[derive(Debug, Clone, Default, PartialEq)]
struct TextBefore(String);

/// Изменяемые части keyframe-секции, сгруппированные по одному UI-кадру.
///
/// Секция не владеет history и документом: она только собирает команды и сообщает lifecycle
/// общего gesture inspector-а. Такая связка не даёт разрастись позиционному API painter-а.
struct KeyframeControls<'a> {
    availability: Availability,
    drag: &'a mut DragLifecycle,
    commands: &'a mut Vec<EditorCommand>,
}

/// Нарисовать контекстный инспектор поверх свежего selection view.
pub(crate) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    transitions: creative::TransitionContext<'_>,
    // Текущий playhead определяет local time diamond и вычисленные значения полей.
    playhead: Time,
    // Эффект, который только что добавили.
    added_effect: Option<EffectId>,
) -> Vec<EditorAction> {
    let document = transitions.document;
    if let Some(transition) = transitions.selected_transition() {
        let mut commands = Vec::new();
        let mut drag = DragLifecycle::default();
        ui.push_id(("inspector-transition", transition.id().value()), |ui| {
            creative::show_transition(
                ui,
                config,
                transitions,
                transition,
                &mut drag,
                &mut commands,
            );
        });
        return gesture_actions(drag, commands);
    }
    if selection.is_empty() {
        ui.add_space(12.0);
        ui.colored_label(
            config.theme.text_secondary,
            "Select a clip to edit its properties.",
        );
        return Vec::new();
    }

    // Новый scope — ключ защиты от stale number/text draft после смены одного selection на другой.
    ui.push_id(("inspector-selection", selection.scope_key()), |ui| {
        let availability = if selection.is_editable() {
            Availability::enabled()
        } else {
            Availability::disabled(TRACK_LOCKED_REASON)
        };
        let mut commands = Vec::new();
        let mut drag = DragLifecycle::default();

        selection_summary(ui, config, selection);
        let reveal = effect_to_reveal(ui, selection, added_effect);
        let tab = choose_tab(ui, selection, reveal.map(|(target, _)| target));
        let part = selection.part(tab);
        ui.push_id(tab_label(tab), |ui| match tab {
            EffectTarget::Picture => show_picture(
                ui,
                config,
                &part,
                document,
                availability,
                &mut drag,
                &mut commands,
            ),
            EffectTarget::Sound => {
                show_audio(ui, config, &part, availability, &mut drag, &mut commands)
            }
        });
        creative::show_effect_stack(
            ui,
            config,
            &part,
            reveal.map(|(_, effect)| effect),
            availability,
            &mut drag,
            &mut commands,
        );
        creative::show_transitions(
            ui,
            config,
            &part,
            transitions,
            availability,
            &mut drag,
            &mut commands,
        );
        // Скорость и общий сброс действуют на всё выделение: иначе звук разошёлся бы с видео.
        timing::show_fades(ui, config, &part, availability, &mut drag, &mut commands);
        timing::show_speed(
            ui,
            config,
            selection,
            availability,
            &mut drag,
            &mut commands,
        );
        // Ключевые кадры доступны одному клипу: у нескольких разные шкалы времени.
        let mut keyframe_controls = KeyframeControls {
            availability,
            drag: &mut drag,
            commands: &mut commands,
        };
        show_keyframes(
            ui,
            config,
            &part,
            document.settings().frame_size(),
            playhead,
            &mut keyframe_controls,
        );
        show_global_reset(ui, selection, availability, &mut commands);

        gesture_actions(drag, commands)
    })
    .inner
}

/// Команды кадра в границах жеста: протяжка ползунка — одна отмена.
fn gesture_actions(drag: DragLifecycle, commands: Vec<EditorCommand>) -> Vec<EditorAction> {
    let mut actions = Vec::new();
    if drag.started {
        actions.push(EditorAction::BeginGesture);
    }
    actions.extend(commands.into_iter().map(EditorAction::Command));
    if drag.finished {
        actions.push(EditorAction::CommitGesture);
    }
    if drag.typing_finished {
        actions.push(EditorAction::FinishTyping);
    }
    actions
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
    ui.horizontal(|row| {
        for target in [EffectTarget::Picture, EffectTarget::Sound] {
            row.selectable_value(&mut tab, target, tab_label(target));
        }
    });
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
    document: &Project,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    let capabilities = part.capabilities();
    if capabilities.text {
        show_text(ui, config, part, availability, drag, commands);
        creative::show_text_style(ui, config, part, availability, drag, commands);
    }
    let frame = document.settings().frame_size();
    show_transform(ui, config, part, frame, availability, drag, commands);
    show_opacity(ui, config, part, availability, drag, commands);
    if capabilities.video {
        show_crop(ui, config, part, availability, drag, commands);
        show_basic_correction(ui, config, part, availability, drag, commands);
    }
}

/// Рисуем минимальный keyframe-editor: diamond, add/update/delete и hold/linear.
///
/// Значения в строках берутся из `Clip::evaluated_style_at`, поэтому inspector не имеет
/// собственного расчёта анимации и видит тот же результат, что preview и overlay.
fn show_keyframes(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    playhead: Time,
    controls: &mut KeyframeControls<'_>,
) {
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.colored_label(config.theme.text_primary, "Keyframes");
    let Some(clip) = selection.single_clip() else {
        ui.colored_label(
            config.theme.text_secondary,
            "Select one clip to edit its independent keyframe lanes.",
        );
        return;
    };
    if !clip.timeline().contains(playhead) {
        ui.colored_label(
            config.theme.text_secondary,
            "Move the playhead inside this clip to edit keyframes.",
        );
        return;
    }
    let local = Time::from_ticks(playhead.ticks().saturating_sub(clip.start().ticks()));
    let evaluated = clip.evaluated_style_at(playhead);
    for parameter in KeyframeParameter::ALL {
        if !keyframe_parameter_supported(clip.stream(), parameter) {
            continue;
        }
        let track = clip.keyframes().track(parameter);
        let value = parameter.read(&evaluated);
        let row = keyframe_number_spec(parameter, frame);
        ui.horizontal(|line| {
            line.set_width(line.available_width());
            // Diamond имеет три честных состояния: пустой, дорожка вне ключа, ключ сейчас.
            let is_current_key = track.key_at(local).is_some();
            let response = line.allocate_response(Vec2::splat(20.0), Sense::click());
            let color = if is_current_key {
                config.theme.accent
            } else if track.is_animated() {
                config.theme.text_primary
            } else {
                config.theme.text_secondary
            };
            // Контур нельзя спутать с анимируемой дорожкой: закрашенный ромб показывает
            // наличие ключей, а акцентный — ключ именно на курсоре.
            let fill = if track.is_animated() {
                DiamondFill::Solid
            } else {
                DiamondFill::Outline
            };
            paint_diamond(line.painter(), response.rect.center(), color, fill);
            let tooltip = if is_current_key {
                format!("Remove {} keyframe at the playhead", parameter.label())
            } else {
                format!("Add {} keyframe at the playhead", parameter.label())
            };
            report_button_accessibility(&response, controls.availability, &tooltip);
            if response.on_hover_text(tooltip).clicked() {
                controls.commands.push(if is_current_key {
                    EditorCommand::DeleteClipKeyframe {
                        clip: clip.id(),
                        parameter,
                        at: local,
                    }
                } else {
                    EditorCommand::SetClipKeyframe {
                        clip: clip.id(),
                        parameter,
                        at: local,
                        value,
                    }
                });
            }
            // У keyframe-строки оставляем только точное число, а не ещё один широкий slider.
            // Иначе её минимальная ширина раздвигает resizable inspector между кадрами и
            // сдвигает canvas ровно в момент pointer gesture. Обычные transform controls выше
            // сохраняют slider для постоянного значения; здесь изменение всё равно создаёт ключ.
            label_column(line, row.label, config);
            let number_spec = NumberSpec::new(row.id_salt, row.label)
                .suffix(row.suffix)
                .range(f64::from(*row.range.start())..=f64::from(*row.range.end()))
                .step(row.step)
                .decimals(row.decimals)
                .width(FIELD_WIDTH);
            let field = NumberField::new(
                number_spec.clone(),
                NumberValue::Single(f64::from(value)),
                config,
            )
            .show(line, controls.availability);
            controls.drag.follow(&field.response);
            // При вводе значение всегда становится ключом: create и update имеют один контракт,
            // а постоянный style не меняется неявно за спиной активной анимации.
            if let NumberEdit::Changed(next) = field.edit {
                controls.commands.push(EditorCommand::SetClipKeyframe {
                    clip: clip.id(),
                    parameter,
                    at: local,
                    value: number_spec.normalize_value(next) as f32,
                });
            }
            if track.is_animated()
                && line
                    .small_button(match track.interpolation() {
                        KeyframeInterpolation::Hold => "Hold",
                        KeyframeInterpolation::Linear => "Linear",
                    })
                    .on_hover_text("Toggle Hold / Linear interpolation")
                    .clicked()
            {
                controls
                    .commands
                    .push(EditorCommand::SetClipKeyframeInterpolation {
                        clip: clip.id(),
                        parameter,
                        interpolation: match track.interpolation() {
                            KeyframeInterpolation::Hold => KeyframeInterpolation::Linear,
                            KeyframeInterpolation::Linear => KeyframeInterpolation::Hold,
                        },
                    });
            }
        });
    }
}

/// Назначаем keyframe-параметры только материалу, для которого они имеют смысл.
fn keyframe_parameter_supported(stream: MediaKind, parameter: KeyframeParameter) -> bool {
    match stream {
        MediaKind::Video => true,
        MediaKind::Audio => parameter == KeyframeParameter::Volume,
    }
}

/// Числовые правила keyframe-строки совпадают с соответствующими свойствами inspector.
fn keyframe_number_spec(parameter: KeyframeParameter, frame: FrameSize) -> NumberRowSpec {
    match parameter {
        KeyframeParameter::PositionX => NumberRowSpec {
            label: "Position X",
            id_salt: "keyframe-position-x",
            range: -(frame.width() as f32 * 0.5)..=frame.width() as f32 * 0.5,
            suffix: "px",
            decimals: 0,
            step: POSITION_STEP,
        },
        KeyframeParameter::PositionY => NumberRowSpec {
            label: "Position Y",
            id_salt: "keyframe-position-y",
            range: -(frame.height() as f32 * 0.5)..=frame.height() as f32 * 0.5,
            suffix: "px",
            decimals: 0,
            step: POSITION_STEP,
        },
        KeyframeParameter::Scale => NumberRowSpec {
            label: "Scale",
            id_salt: "keyframe-scale",
            range: 10.0..=200.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        KeyframeParameter::Rotation => NumberRowSpec {
            label: "Rotation",
            id_salt: "keyframe-rotation",
            range: ROTATION_MIN as f32..=ROTATION_MAX as f32,
            suffix: "°",
            decimals: ROTATION_DECIMALS,
            step: ROTATION_STEP,
        },
        KeyframeParameter::Opacity => NumberRowSpec {
            label: "Opacity",
            id_salt: "keyframe-opacity",
            range: PERCENT_MIN..=100.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        KeyframeParameter::Volume => NumberRowSpec {
            label: "Clip volume",
            id_salt: "keyframe-volume",
            range: PERCENT_MIN..=PERCENT_MAX,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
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
    ui.add(
        egui::Label::new(egui::RichText::new(label).color(config.theme.text_primary)).truncate(),
    );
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
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(
        ui,
        config,
        "Transform",
        Some("Reset Position & Size"),
        availability,
    ) {
        commands.extend(selection.reset_style(
            &[
                KeyframeParameter::PositionX,
                KeyframeParameter::PositionY,
                KeyframeParameter::Scale,
                KeyframeParameter::Rotation,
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
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label: scale_label,
            id_salt: "scale-x",
            range: 10.0..=200.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        scale_x,
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| {
            style.set_scale_axes(value, style.scale_y());
        });
    }

    match uniform {
        PropertyValue::Single(on) => {
            ui.horizontal(|row| {
                row.colored_label(config.theme.text_secondary, "Uniform scale");
                if toggle_switch_with(
                    row,
                    Selection::of(on),
                    "Uniform scale",
                    availability,
                    config,
                )
                .clicked()
                {
                    push_style_command(selection, commands, |style| {
                        style.set_uniform_scale(!on);
                    });
                }
            });
            if !on {
                let scale_y = selection.style_value(ClipStyle::scale_y);
                if let Some(value) = number_row(
                    ui,
                    config,
                    NumberRowSpec {
                        label: "Scale Y",
                        id_salt: "scale-y",
                        range: 10.0..=200.0,
                        suffix: "%",
                        decimals: 0,
                        step: 1.0,
                    },
                    scale_y,
                    availability,
                    drag,
                )
                .value
                {
                    push_style_command(selection, commands, |style| {
                        style.set_scale_axes(style.scale_x(), value);
                    });
                }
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
        half_width,
        |style| style.pos_x,
        |style, value| style.pos_x = value,
        availability,
        drag,
        commands,
    );
    show_position_axis(
        ui,
        config,
        selection,
        "Position Y",
        "position-y",
        half_height,
        |style| style.pos_y,
        |style, value| style.pos_y = value,
        availability,
        drag,
        commands,
    );
    let rotation = selection.style_value(|style| style.rotation);
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Rotation",
            id_salt: "rotation",
            range: ROTATION_MIN as f32..=ROTATION_MAX as f32,
            suffix: "°",
            decimals: ROTATION_DECIMALS,
            step: ROTATION_STEP,
        },
        rotation,
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| style.rotation = value);
    }
    show_alignment(ui, config, selection, frame, availability, commands);
}

/// Выравнивание остаётся частью transform: меняются только позиционные bounds объекта.
fn show_alignment(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    ui.horizontal_wrapped(|row| {
        row.colored_label(config.theme.text_secondary, "Align");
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
                push_style_command(selection, commands, |style| {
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
    extent: f32,
    read: impl Fn(&ClipStyle) -> f32,
    write: impl Fn(&mut ClipStyle, f32) + Copy,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label,
            id_salt,
            range: -extent..=extent,
            suffix: "px",
            decimals: 0,
            step: POSITION_STEP,
        },
        selection.style_value(read),
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| write(style, value));
    }
}

/// Crop доступен только видео/image: аудио- и text-клипам эта геометрия бессмысленна.
fn show_crop(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(ui, config, "Crop", Some("Reset Crop"), availability) {
        push_style_command(selection, commands, |style| {
            style.set_crop(ClipStyle::default().crop());
        });
    }
    show_crop_edge(
        ui,
        config,
        selection,
        "Crop left",
        "crop-left",
        CropInsets::left,
        |style, value| {
            let crop = style.crop();
            style.set_crop(CropInsets::new(
                value / 100.0,
                crop.right(),
                crop.top(),
                crop.bottom(),
            ));
        },
        availability,
        drag,
        commands,
    );
    show_crop_edge(
        ui,
        config,
        selection,
        "Crop right",
        "crop-right",
        CropInsets::right,
        |style, value| {
            let crop = style.crop();
            style.set_crop(CropInsets::new(
                crop.left(),
                value / 100.0,
                crop.top(),
                crop.bottom(),
            ));
        },
        availability,
        drag,
        commands,
    );
    show_crop_edge(
        ui,
        config,
        selection,
        "Crop top",
        "crop-top",
        CropInsets::top,
        |style, value| {
            let crop = style.crop();
            style.set_crop(CropInsets::new(
                crop.left(),
                crop.right(),
                value / 100.0,
                crop.bottom(),
            ));
        },
        availability,
        drag,
        commands,
    );
    show_crop_edge(
        ui,
        config,
        selection,
        "Crop bottom",
        "crop-bottom",
        CropInsets::bottom,
        |style, value| {
            let crop = style.crop();
            style.set_crop(CropInsets::new(
                crop.left(),
                crop.right(),
                crop.top(),
                value / 100.0,
            ));
        },
        availability,
        drag,
        commands,
    );
}

/// Одна граница crop хранится в модели как доля, а в UI показывается честным процентом.
#[allow(clippy::too_many_arguments)]
fn show_crop_edge(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    label: &'static str,
    id_salt: &'static str,
    read: impl Fn(CropInsets) -> f32,
    write: impl Fn(&mut ClipStyle, f32) + Copy,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    let value = selection.style_value(|style| read(style.crop()) * 100.0);
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label,
            id_salt,
            range: 0.0..=CROP_MAX_PERCENT as f32,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        value,
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| write(style, value));
    }
}

/// Непрозрачность — часть clip style, но не заменяет и не показывает audio monitor volume.
fn show_opacity(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(ui, config, "Opacity", Some("Reset Opacity"), availability) {
        commands.extend(
            selection.reset_style(&[KeyframeParameter::Opacity], |style| {
                style.opacity = ClipStyle::default().opacity;
            }),
        );
    }
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Opacity",
            id_salt: "opacity",
            range: PERCENT_MIN..=100.0,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        selection.style_value(|style| style.opacity),
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| style.opacity = value);
    }
}

/// Базовая корректировка хранится в едином style; preview-mock честно сообщает своё ограничение.
fn show_basic_correction(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(
        ui,
        config,
        "Basic correction",
        Some("Reset correction"),
        availability,
    ) {
        push_style_command(selection, commands, |style| {
            let default = ClipStyle::default();
            style.exposure = default.exposure;
            style.saturation = default.saturation;
        });
    }
    for (spec, read, write) in [
        (
            NumberRowSpec {
                label: "Exposure",
                id_salt: "exposure",
                range: -100.0..=100.0,
                suffix: "",
                decimals: 0,
                step: 1.0,
            },
            (|style: &ClipStyle| style.exposure) as fn(&ClipStyle) -> f32,
            (|style: &mut ClipStyle, value| style.exposure = value) as fn(&mut ClipStyle, f32),
        ),
        (
            NumberRowSpec {
                label: "Saturation",
                id_salt: "saturation",
                range: -100.0..=100.0,
                suffix: "",
                decimals: 0,
                step: 1.0,
            },
            (|style: &ClipStyle| style.saturation) as fn(&ClipStyle) -> f32,
            (|style: &mut ClipStyle, value| style.saturation = value) as fn(&mut ClipStyle, f32),
        ),
    ] {
        if let Some(value) = number_row(
            ui,
            config,
            spec,
            selection.style_value(read),
            availability,
            drag,
        )
        .value
        {
            push_style_command(selection, commands, |style| write(style, value));
        }
    }
}

/// Звуковая секция показывается только audio clips и явно называет уровень клипа.
fn show_audio(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(ui, config, "Audio", Some("Reset clip volume"), availability) {
        commands.extend(
            selection.reset_style(&[KeyframeParameter::Volume], |style| {
                style.volume = ClipStyle::default().volume;
            }),
        );
    }
    if let Some(value) = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip volume",
            id_salt: "clip-volume",
            range: PERCENT_MIN..=PERCENT_MAX,
            suffix: "%",
            decimals: 0,
            step: 1.0,
        },
        selection.style_value(|style| style.volume),
        availability,
        drag,
    )
    .value
    {
        push_style_command(selection, commands, |style| style.volume = value);
    }
}

/// Текст — содержимое клипа, поэтому идёт отдельной командой, а не через `ClipStyle`.
fn show_text(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    let _ = section_header(ui, config, "Text", None, availability);
    if let Some(text) = text_editor(ui, selection.text_value(), availability, drag) {
        commands.extend(selection.set_text(text));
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
    commands: &mut Vec<EditorCommand>,
) {
    ui.add_space(16.0);
    // Кнопка не бирюзовая: этим цветом выделены главные действия, а сброс стирает работу.
    let reset = Button::new("Reset all clip properties");
    if ui.add_enabled(availability.is_enabled(), reset).clicked() {
        // Группа применяется целиком: вид, скорость и нарастания не расходятся.
        let parts: Vec<EditorCommand> = [
            selection.reset_style(&KeyframeParameter::ALL, |current| {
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
            commands.push(EditorCommand::Group(parts));
        }
    }
}

/// Добавить непустую command selection view в буфер действий панели.
fn push_style_command(
    selection: &InspectorSelection<'_>,
    commands: &mut Vec<EditorCommand>,
    change: impl FnMut(&mut ClipStyle),
) {
    if let Some(command) = selection.change_style(change) {
        commands.push(command);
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
