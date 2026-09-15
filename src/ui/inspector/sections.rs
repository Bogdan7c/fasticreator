//! Секции контекстного инспектора и контролы их свойств.
//!
//! Здесь живёт только представление и сбор `EditorAction`. Значения, capabilities и адресация
//! клипов приходят из `selection_view`, а единственной точкой мутации остаётся контроллер.

use core::ops::RangeInclusive;

use eframe::egui::{Align2, FontId, Key, Label, Response, Sense, TextEdit, Ui, Vec2};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::clip_style::{ClipStyle, CropInsets, ObjectAlignment};
use crate::model::keyframe::{KeyframeInterpolation, KeyframeParameter};
use crate::model::media::MediaKind;
use crate::model::project::Speed;
use crate::model::settings::FrameSize;
use crate::model::time::Time;
use crate::widgets::chrome::{
    IconButtonSpec, cyan_button_with, icon_button_with, toggle_switch_with, track_slider_with,
};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};

use super::creative;
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};

/// Границы постоянной скорости: вне них монтажная модель не принимает значение.
const SPEED_MIN: f32 = 0.1;
const SPEED_MAX: f32 = 4.0;
/// Скорость отображается и редактируется с точностью до сотых, поэтому `0.5x` не теряется.
const SPEED_STEP: f64 = 0.01;
const SPEED_DECIMALS: u8 = 2;
/// Ширина дорожки слайдера внутри правой панели.
const SLIDER_WIDTH: f32 = 104.0;
/// Ширина числового поля свойства.
const FIELD_WIDTH: f32 = 58.0;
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
const TEXT_FIELD_WIDTH: f32 = 196.0;

/// Временный черновик текста, привязанный к конкретному widget ID и read-only значению.
///
/// Если документ или selection изменились, `value` уже не совпадёт и черновик отбрасывается.
#[derive(Debug, Clone, PartialEq)]
struct TextDraft {
    /// Значение, для которого пользователь начал набор.
    value: PropertyValue<String>,
    /// Незавершённый ввод пользователя.
    text: String,
}

impl Default for TextDraft {
    fn default() -> Self {
        Self {
            value: PropertyValue::Mixed,
            text: String::new(),
        }
    }
}

/// События gesture из всех числовых контролов текущего кадра.
#[derive(Debug, Default)]
struct DragLifecycle {
    /// Начало drag должно быть отправлено контроллеру раньше живой правки.
    started: bool,
    /// Конец drag подтверждает одну запись истории после всех правок кадра.
    finished: bool,
}

impl DragLifecycle {
    /// Прочитать границы перетаскивания одного контрола.
    fn follow(&mut self, response: &Response) {
        self.started |= response.drag_started();
        self.finished |= response.drag_stopped();
    }
}

/// Результат числовой строки: только явно подтверждённое или перетянутое значение.
struct NumberRow {
    /// Значение, которое пользователь действительно попросил установить.
    value: Option<f32>,
}

/// Изменяемые части keyframe-секции, сгруппированные по одному UI-кадру.
///
/// Секция не владеет history и документом: она только собирает команды и сообщает lifecycle
/// общего gesture inspector-а. Такая связка не даёт разрастись позиционному API painter-а.
struct KeyframeControls<'a> {
    availability: Availability,
    drag: &'a mut DragLifecycle,
    commands: &'a mut Vec<EditorCommand>,
}

/// Описание строки: единицы, границы и точность находятся рядом с использованием свойства.
struct NumberRowSpec {
    /// Видимая и доступная подпись свойства.
    label: &'static str,
    /// Постоянная часть egui ID; selection добавляется внешней `push_id` областью.
    id_salt: &'static str,
    /// Допустимые документные значения.
    range: RangeInclusive<f32>,
    /// Единица рядом с числом.
    suffix: &'static str,
    /// Точность отображения и нормализации.
    decimals: u8,
    /// Шаг drag и стрелок.
    step: f64,
}

/// Нарисовать контекстный инспектор поверх свежего selection view.
pub(crate) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    // Текущий playhead определяет local time diamond и вычисленные значения полей.
    playhead: Time,
) -> Vec<EditorAction> {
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
        let capabilities = selection.capabilities();
        if capabilities.visual {
            show_transform(
                ui,
                config,
                selection,
                frame,
                availability,
                &mut drag,
                &mut commands,
            );
            show_opacity(
                ui,
                config,
                selection,
                availability,
                &mut drag,
                &mut commands,
            );
        }
        if capabilities.video {
            show_crop(
                ui,
                config,
                selection,
                availability,
                &mut drag,
                &mut commands,
            );
            show_basic_correction(
                ui,
                config,
                selection,
                availability,
                &mut drag,
                &mut commands,
            );
        }
        if capabilities.audio {
            show_audio(
                ui,
                config,
                selection,
                availability,
                &mut drag,
                &mut commands,
            );
        }
        if capabilities.text {
            show_text(ui, config, selection, availability, &mut commands);
            creative::show_text_style(ui, config, selection, availability, &mut commands);
        }
        if capabilities.visual {
            creative::show_effect_stack(ui, config, selection, availability, &mut commands);
        }
        // Скорость принадлежит самому `Clip`, а не visual/audio style, поэтому доступна всем
        // однородным и смешанным наборам клипов.
        show_speed(
            ui,
            config,
            selection,
            availability,
            &mut drag,
            &mut commands,
        );
        if capabilities.visual {
            show_unavailable_advanced(ui, config);
        }
        show_global_reset(ui, config, selection, availability, &mut commands);
        // Keyframes сознательно доступны только одному клипу: смешанный selection не должен
        // незаметно переносить ключи в другой объект с другой локальной шкалой времени.
        // Секция стоит последней, поэтому не меняет порядок привычных inspector controls.
        let mut keyframe_controls = KeyframeControls {
            availability,
            drag: &mut drag,
            commands: &mut commands,
        };
        show_keyframes(
            ui,
            config,
            selection,
            frame,
            playhead,
            &mut keyframe_controls,
        );

        let mut actions = Vec::new();
        if drag.started {
            actions.push(EditorAction::BeginGesture);
        }
        actions.extend(commands.into_iter().map(EditorAction::Command));
        if drag.finished {
            actions.push(EditorAction::CommitGesture);
        }
        actions
    })
    .inner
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
        let value = keyframe_value(&evaluated, parameter);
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
            line.painter().text(
                response.rect.center(),
                Align2::CENTER_CENTER,
                // Пустой контур нельзя спутать с анимируемой дорожкой: заполненный ромб
                // показывает наличие ключей, а акцентный — ключ именно в playhead.
                if track.is_animated() { "◆" } else { "◇" },
                FontId::proportional(14.0),
                color,
            );
            let tooltip = if is_current_key {
                format!("Remove {} keyframe at the playhead", parameter.label())
            } else {
                format!("Add {} keyframe at the playhead", parameter.label())
            };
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
            line.colored_label(config.theme.text_secondary, row.label);
            line.add_space(6.0);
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

/// Берём вычисленное значение конкретного параметра из единого style-snapshot.
fn keyframe_value(style: &ClipStyle, parameter: KeyframeParameter) -> f32 {
    match parameter {
        KeyframeParameter::PositionX => style.pos_x,
        KeyframeParameter::PositionY => style.pos_y,
        KeyframeParameter::Scale => style.scale_x(),
        KeyframeParameter::Rotation => style.rotation,
        KeyframeParameter::Opacity => style.opacity,
        KeyframeParameter::Volume => style.volume,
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
    let label = if selection.is_multiple() {
        format!("{} clips selected", selection.len())
    } else {
        "Clip properties".to_owned()
    };
    ui.colored_label(config.theme.text_primary, label);
    if !selection.is_editable() {
        ui.colored_label(config.theme.text_secondary, TRACK_LOCKED_REASON);
    }
}

/// Заголовок секции и отдельная, однозначно подписанная кнопка её локального reset.
fn section_header(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    reset_label: Option<&str>,
    availability: Availability,
) -> bool {
    ui.add_space(12.0);
    ui.horizontal_wrapped(|row| {
        row.colored_label(config.theme.text_primary, title);
        reset_label
            .map(|reset_label| {
                cyan_button_with(row, IconKind::Reset, reset_label, availability, config).clicked()
            })
            .unwrap_or(false)
    })
    .inner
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
        push_style_command(selection, commands, reset_transform);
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
        push_style_command(selection, commands, |style| {
            style.opacity = ClipStyle::default().opacity;
        });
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
    ui.colored_label(
        config.theme.text_secondary,
        "Saved on the clip; the current preview mock does not render correction yet.",
    );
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
        push_style_command(selection, commands, |style| {
            style.volume = ClipStyle::default().volume;
        });
    }
    ui.colored_label(
        config.theme.text_secondary,
        "Clip volume — monitoring volume is a separate player setting.",
    );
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
    commands: &mut Vec<EditorCommand>,
) {
    let _ = section_header(ui, config, "Text", None, availability);
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Text content");
        if let Some(command) = text_editor(row, selection.text_value(), availability)
            .and_then(|text| selection.set_text(text))
        {
            commands.push(command);
        }
    });
}

/// Набор text property с draft, который не переживает смену selection или значения документа.
fn text_editor(
    ui: &mut Ui,
    value: PropertyValue<String>,
    availability: Availability,
) -> Option<String> {
    let id = ui.make_persistent_id("text-content");
    let mut draft = ui
        .data_mut(|data| data.remove_temp::<TextDraft>(id))
        .filter(|draft| draft.value == value)
        .unwrap_or_else(|| TextDraft {
            text: value.single().cloned().unwrap_or_default(),
            value: value.clone(),
        });
    let mut editor = TextEdit::singleline(&mut draft.text)
        .id(id)
        .desired_width(TEXT_FIELD_WIDTH);
    if value.is_mixed() {
        editor = editor.hint_text("Mixed — type to replace");
    }
    // `add_enabled` сохраняет место и оформляет недоступность, но не пропускает ввод на замке.
    let response = ui.add_enabled(availability.is_enabled(), editor);
    if !availability.is_enabled() {
        return None;
    }
    if response.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
        ui.data_mut(|data| data.remove_temp::<TextDraft>(id));
        return None;
    }
    let submitted = response.lost_focus()
        || (response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
    if submitted {
        ui.data_mut(|data| data.remove_temp::<TextDraft>(id));
        return (draft.text != value.single().cloned().unwrap_or_default() || value.is_mixed())
            .then_some(draft.text);
    }
    ui.data_mut(|data| data.insert_temp(id, draft));
    None
}

/// Скорость хранится точно в `Speed`, UI преобразует только явно подтверждённый множитель.
fn show_speed(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(ui, config, "Speed", Some("Reset speed"), availability)
        && let Some(command) = selection.set_speed(Speed::NORMAL)
    {
        commands.push(command);
    }
    if let Some(multiplier) = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Constant speed",
            id_salt: "speed",
            range: SPEED_MIN..=SPEED_MAX,
            suffix: "x",
            decimals: SPEED_DECIMALS,
            step: SPEED_STEP,
        },
        selection.speed_multiplier(),
        availability,
        drag,
    )
    .value
    {
        // NumberRow нормализует значение в документный диапазон 0.1..=4.0 до этой границы.
        let speed = Speed::from_multiplier(multiplier)
            .expect("speed NumberRow range must remain valid for the document model");
        if let Some(command) = selection.set_speed(speed) {
            commands.push(command);
        }
    }
}

/// Честно показать существующие legacy advanced settings без притворства работающими эффектами.
fn show_unavailable_advanced(ui: &mut Ui, config: &AppConfig) {
    let _ = section_header(ui, config, "Advanced", None, Availability::enabled());
    ui.colored_label(
        config.theme.text_secondary,
        "Unavailable: blend, stabilization, denoise, auto reframe and animation need a renderer executor.",
    );
    ui.colored_label(
        config.theme.text_secondary,
        "Existing project values are preserved but this build does not present them as working effects.",
    );
}

/// Глобальный reset остаётся отдельным, явно названным действием.
fn show_global_reset(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    ui.add_space(16.0);
    if cyan_button_with(
        ui,
        IconKind::Reset,
        "Reset all clip properties",
        availability,
        config,
    )
    .clicked()
    {
        let style = selection.change_style(|current| *current = ClipStyle::default());
        let speed = selection.set_speed(Speed::NORMAL);
        match (style, speed) {
            // Вложенная группа тоже stage-применяется контроллером: style и speed не расходятся.
            (Some(style), Some(speed)) => commands.push(EditorCommand::Group(vec![style, speed])),
            (Some(style), None) => commands.push(style),
            (None, Some(speed)) => commands.push(speed),
            (None, None) => {}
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

/// Нарисовать одну строку «название, slider, number field» и вернуть только настоящее изменение.
fn number_row(
    ui: &mut Ui,
    config: &AppConfig,
    row: NumberRowSpec,
    value: PropertyValue<f32>,
    availability: Availability,
    drag: &mut DragLifecycle,
) -> NumberRow {
    ui.horizontal(|line| {
        line.set_width(line.available_width());
        line.colored_label(config.theme.text_secondary, row.label);
        line.add_space(6.0);
        let number_spec = NumberSpec::new(row.id_salt, row.label)
            .suffix(row.suffix)
            .range(f64::from(*row.range.start())..=f64::from(*row.range.end()))
            .step(row.step)
            .decimals(row.decimals)
            .width(FIELD_WIDTH);
        let original = value.single().copied();
        let mut current = match value {
            PropertyValue::Single(mut value) => {
                let response = track_slider_with(
                    line,
                    &mut value,
                    row.range,
                    SLIDER_WIDTH,
                    row.label,
                    availability,
                    config,
                );
                drag.follow(&response);
                NumberValue::Single(f64::from(value))
            }
            PropertyValue::Mixed => {
                // У mixed нет честной позиции ручки: оставляем место и показываем явно `Mixed` в поле.
                line.add_sized(Vec2::new(SLIDER_WIDTH, 18.0), Label::new("Mixed"));
                NumberValue::Mixed
            }
        };
        let field = NumberField::new(number_spec.clone(), current, config).show(line, availability);
        drag.follow(&field.response);
        if let NumberEdit::Changed(value) = field.edit {
            current = NumberValue::Single(value);
        }
        let next = number_value(&current).map(|value| number_spec.normalize_value(value) as f32);
        // Slider без движения возвращает исходное число. Mixed даёт команду только после
        // явного NumberEdit, потому что у него нет выдуманной отправной точки.
        let value = match (original, next, field.edit) {
            (Some(original), Some(next), _) if original != next => Some(next),
            (None, Some(next), NumberEdit::Changed(_)) => Some(next),
            _ => None,
        };
        NumberRow { value }
    })
    .inner
}

/// Извлечь число для локального сравнения строки.
fn number_value(value: &NumberValue) -> Option<f64> {
    match value {
        NumberValue::Single(value) => Some(*value),
        NumberValue::Mixed => None,
    }
}
