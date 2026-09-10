//! Правая панель свойств: вкладки, слайдеры, переключатели и выравнивание.
//! Панель получает клип только для чтения и правит локальную копию стиля:
//! документ меняется командой, которую вернувшийся список несёт владельцу документа.

use eframe::egui::{Align, Layout, Ui};

use crate::config::AppConfig;
// Импортируем типизированные команды монтажа: правка свойств идёт одной командой.
use crate::editor::EditorCommand;
use crate::model::clip_style::{AnimationPreset, ClipStyle};
use crate::model::project::{Clip, Speed};
use crate::model::settings::FrameSize;
use crate::state::UiState;
use crate::state::inspector::{InspectorTab, VideoSubtab};
use crate::widgets::chrome::{
    icon_button, keyframe_diamond, pill_tab, reset_button, text_tab, toggle_switch, track_slider,
    value_field,
};
use crate::widgets::control::Selection;
use crate::widgets::icons::IconKind;

fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: core::ops::RangeInclusive<f32>,
    suffix: &str,
    config: &AppConfig,
) {
    ui.horizontal(|row| {
        row.set_width(row.available_width());
        row.colored_label(config.theme.text_secondary, label);
        row.add_space(8.0);
        track_slider(row, value, range, 118.0, config);
        value_field(row, &format!("{:.0}{}", *value, suffix), config);
        let _ = keyframe_diamond(row, config);
    });
}

// Рисуем панель свойств и собираем команды правок.
// Панель читает клип из документа и работает с локальной копией стиля.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    clip: Option<&Clip>,
    frame: FrameSize,
) -> Vec<EditorCommand> {
    // Команды кадра: панель собирает их, а применяет владелец документа.
    let mut commands: Vec<EditorCommand> = Vec::new();
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for tab in InspectorTab::all() {
            // Отметка вкладки приходит из состояния инспектора.
            let selection = Selection::of(state.inspector.tab == tab);
            if text_tab(row, tab.label(), selection, config).clicked() {
                state.inspector.select_tab(tab);
            }
        }
    });
    ui.add_space(6.0);
    // Без выделенного клипа инспектор показывает понятную пустую заглушку.
    let Some(clip) = clip else {
        ui.add_space(8.0);
        ui.colored_label(
            config.theme.text_secondary,
            "Select a clip to edit its properties.",
        );
        return commands;
    };
    // Идентификатор клипа: команды адресуют объект устойчивым значением, а не позицией.
    let clip_id = clip.id();
    // Локальная копия стиля: панель правит её, а документ меняется только командой.
    let mut style = clip.style().clone();
    // Раскладываем вкладки по смыслу: каждая работает со своей частью состояния клипа.
    match state.inspector.tab {
        InspectorTab::Video => show_video(ui, state, config, &mut style, frame),
        InspectorTab::Audio => {
            ui.add_space(8.0);
            slider_row(ui, "Volume", &mut style.volume, 0.0..=200.0, "%", config);
        }
        InspectorTab::Speed => {
            ui.add_space(8.0);
            // Скорость теперь живёт на клипе, а не в стиле — работаем с локальным множителем.
            let mut multiplier = clip.speed().multiplier();
            ui.horizontal(|row| {
                row.set_width(row.available_width());
                // Подпись берём из модели, чтобы 1.25x не рендерилось как 1.2x.
                row.colored_label(config.theme.text_secondary, clip.speed().label());
                row.add_space(8.0);
                let slider = track_slider(row, &mut multiplier, 0.1..=4.0, 118.0, config);
                value_field(row, &format!("{:.0}x", multiplier), config);
                let _ = keyframe_diamond(row, config);
                // Слайдер реально двигался — просим команду изменить скорость клипа.
                if slider.changed() {
                    // Диапазон слайдера не даёт недопустимых значений; при ошибке
                    // скорость остаётся прежней, и в документ ничего не уходит.
                    if let Ok(new_speed) = Speed::from_multiplier(multiplier)
                        && new_speed != clip.speed()
                    {
                        // Отправляем команду с точной скоростью, а не сырым числом слайдера.
                        commands.push(EditorCommand::SetClipSpeed {
                            clip: clip_id,
                            speed: new_speed,
                        });
                    }
                }
            });
        }
        InspectorTab::Animation => show_animation(ui, config, &mut style),
        InspectorTab::Adjustment => {
            ui.add_space(8.0);
            slider_row(
                ui,
                "Exposure",
                &mut style.exposure,
                -100.0..=100.0,
                "",
                config,
            );
            slider_row(
                ui,
                "Saturation",
                &mut style.saturation,
                -100.0..=100.0,
                "",
                config,
            );
        }
    }
    // Панель изменила локальную копию — просим заменить стиль клипа целиком.
    // Сравнение с документом само отсекает no-op: слайдер, стоящий на месте, молчит.
    if style != *clip.style() {
        // Отправляем весь стиль: остальные свойства приходят без изменений.
        commands.push(EditorCommand::SetClipStyle {
            clip: clip_id,
            style,
        });
    }
    // Возвращаем команды кадра слою приложения.
    commands
}

fn show_video(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    style: &mut ClipStyle,
    frame: FrameSize,
) {
    // Половины ширины и высоты кадра проекта для кнопок выравнивания.
    let half_width = frame.width() as f32 / 2.0;
    let half_height = frame.height() as f32 / 2.0;
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for subtab in VideoSubtab::all() {
            // Отметка подраздела тоже приходит из состояния инспектора.
            let selection = Selection::of(state.inspector.video_subtab == subtab);
            if pill_tab(row, subtab.label(), selection, config).clicked() {
                state.inspector.select_video_subtab(subtab);
            }
        }
    });
    if state.inspector.video_subtab != VideoSubtab::Basic {
        ui.add_space(16.0);
        ui.colored_label(
            config.theme.text_secondary,
            "No controls are available for this demo section.",
        );
        return;
    }
    ui.add_space(10.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_primary, "Position & Size");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = keyframe_diamond(right, config);
            if reset_button(right, config).clicked() {
                *style = ClipStyle::default();
            }
        });
    });
    ui.add_space(6.0);
    slider_row(ui, "Scale", &mut style.scale, 10.0..=200.0, "%", config);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Uniform scale");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            if toggle_switch(right, Selection::of(style.uniform_scale), config).clicked() {
                style.uniform_scale = !style.uniform_scale;
            }
        });
    });
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Position");
        row.add_space(8.0);
        value_field(row, &format!("X  {:.0}", style.pos_x), config);
        value_field(row, &format!("Y  {:.0}", style.pos_y), config);
        let _ = keyframe_diamond(row, config);
    });
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Rotate");
        row.add_space(8.0);
        value_field(row, &format!("{:.2}°", style.rotation), config);
        track_slider(row, &mut style.rotation, -180.0..=180.0, 90.0, config);
        let _ = keyframe_diamond(row, config);
    });
    ui.add_space(8.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.spacing_mut().item_spacing.x = 4.0;
        let buttons = [
            (IconKind::AlignLeft, "Align left"),
            (IconKind::AlignCenter, "Align center"),
            (IconKind::AlignRight, "Align right"),
            (IconKind::AlignTop, "Align top"),
            (IconKind::AlignMiddle, "Align middle"),
            (IconKind::AlignBottom, "Align bottom"),
        ];
        for (kind, tooltip) in buttons {
            if icon_button(
                row,
                24.0,
                kind,
                config.theme.text_secondary,
                Selection::Selected,
                tooltip,
                config,
            )
            .clicked()
            {
                // Выравнивание сажает клип на край кадра проекта вместо
                // старых жёстких констант, рассчитанных под 1920×1080.
                match kind {
                    IconKind::AlignLeft => style.pos_x = -half_width,
                    IconKind::AlignCenter => style.pos_x = 0.0,
                    IconKind::AlignTop => style.pos_y = -half_height,
                    IconKind::AlignMiddle => style.pos_y = 0.0,
                    IconKind::AlignBottom => style.pos_y = half_height,
                    _ => {}
                }
            }
        }
    });
    ui.add_space(10.0);
    flag_row(ui, "Blend", &mut style.blend, config);
    flag_row(ui, "Stabilize", &mut style.stabilize, config);
    flag_row(ui, "Noise reduction", &mut style.denoise, config);
    flag_row(ui, "Auto reframe", &mut style.auto_reframe, config);
}

fn flag_row(ui: &mut Ui, label: &str, value: &mut bool, config: &AppConfig) {
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_primary, label);
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = keyframe_diamond(right, config);
            if toggle_switch(right, Selection::of(*value), config).clicked() {
                *value = !*value;
            }
        });
    });
}

// Установить или снять повторно нажатый пресет анимации на стиле клипа.
fn toggle_preset(style: &mut ClipStyle, preset: AnimationPreset) {
    // Повторный клик снимает тот же пресет, другой клик заменяет его.
    style.animation = (style.animation != Some(preset)).then_some(preset);
}

fn show_animation(ui: &mut Ui, config: &AppConfig, style: &mut ClipStyle) {
    ui.add_space(10.0);
    ui.colored_label(config.theme.text_primary, "In animation");
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.add_space(8.0);
        for preset in [
            AnimationPreset::Fade,
            AnimationPreset::Slide,
            AnimationPreset::Zoom,
        ] {
            // Пресет подсвечен, если он уже применён к стилю клипа.
            let selection = Selection::of(style.animation == Some(preset));
            if pill_tab(row, preset.label(), selection, config).clicked() {
                toggle_preset(style, preset);
            }
        }
    });
}
