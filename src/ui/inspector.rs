//! Правая панель свойств: вкладки, слайдеры, переключатели и выравнивание.

use eframe::egui::{Align, Layout, Ui};

use crate::config::AppConfig;
use crate::state::ui_state::{
    InspectorTab, VideoSubtab, AnimationPreset, UiState,
};
use crate::widgets::chrome::{
    reset_button, icon_button, toggle_switch, pill_tab, value_field, keyframe_diamond,
    track_slider, text_tab,
};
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

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
) {
    ui.add_space(6.0);
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for tab in InspectorTab::all() {
            let selected = state.inspector_tab == tab;
            if text_tab(row, tab.label(), selected, config).clicked() {
                state.select_inspector_tab(tab);
            }
        }
    });
    ui.add_space(6.0);
    match state.inspector_tab {
        InspectorTab::Video => show_video(ui, state, config),
        InspectorTab::Audio => {
            ui.add_space(8.0);
            slider_row(
                ui,
                "Volume",
                &mut state.clip_volume,
                0.0..=200.0,
                "%",
                config,
            );
        }
        InspectorTab::Speed => {
            ui.add_space(8.0);
            slider_row(
                ui,
                "Normal",
                &mut state.clip_speed,
                0.1..=4.0,
                "x",
                config,
            );
        }
        InspectorTab::Animation => show_animation(ui, state, config),
        InspectorTab::Adjustment => {
            ui.add_space(8.0);
            slider_row(
                ui,
                "Exposure",
                &mut state.exposure,
                -100.0..=100.0,
                "",
                config,
            );
            slider_row(
                ui,
                "Saturation",
                &mut state.saturation,
                -100.0..=100.0,
                "",
                config,
            );
        }
    }
}

fn show_video(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 4.0;
        row.add_space(8.0);
        for subtab in VideoSubtab::all() {
            let selected = state.video_subtab == subtab;
            if pill_tab(row, subtab.label(), selected, config).clicked() {
                state.select_video_subtab(subtab);
            }
        }
    });
    if state.video_subtab != VideoSubtab::Basic {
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
                state.reset_clip_style();
            }
        });
    });
    ui.add_space(6.0);
    slider_row(
        ui,
        "Scale",
        &mut state.clip_scale,
        10.0..=200.0,
        "%",
        config,
    );
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Uniform scale");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            if toggle_switch(right, state.uniform_scale, config).clicked() {
                state.uniform_scale = !state.uniform_scale;
            }
        });
    });
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Position");
        row.add_space(8.0);
        value_field(
            row,
            &format!("X  {:.0}", state.pos_x),
            config,
        );
        value_field(
            row,
            &format!("Y  {:.0}", state.pos_y),
            config,
        );
        let _ = keyframe_diamond(row, config);
    });
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_secondary, "Rotate");
        row.add_space(8.0);
        value_field(row, &format!("{:.2}°", state.rotation), config);
        track_slider(row, &mut state.rotation, -180.0..=180.0, 90.0, config);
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
                Some(config.theme.card_bg),
                tooltip,
            )
            .clicked()
            {
                match kind {
                    IconKind::AlignLeft => state.pos_x = -960.0,
                    IconKind::AlignCenter => state.pos_x = 0.0,
                    IconKind::AlignRight => state.pos_x = 960.0,
                    IconKind::AlignTop => state.pos_y = -540.0,
                    IconKind::AlignMiddle => state.pos_y = 0.0,
                    IconKind::AlignBottom => state.pos_y = 540.0,
                    _ => {}
                }
            }
        }
    });
    ui.add_space(10.0);
    flag_row(ui, "Blend", &mut state.blend, config);
    flag_row(ui, "Stabilize", &mut state.stabilize, config);
    flag_row(
        ui,
        "Noise reduction",
        &mut state.denoise,
        config,
    );
    flag_row(
        ui,
        "Auto reframe",
        &mut state.auto_reframe,
        config,
    );
}

fn flag_row(ui: &mut Ui, label: &str, value: &mut bool, config: &AppConfig) {
    ui.horizontal(|row| {
        row.add_space(8.0);
        row.colored_label(config.theme.text_primary, label);
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = keyframe_diamond(right, config);
            if toggle_switch(right, *value, config).clicked() {
                *value = !*value;
            }
        });
    });
}

fn show_animation(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
) {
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
            let selected = state.animation_preset == Some(preset);
            if pill_tab(row, preset.label(), selected, config).clicked() {
                state.toggle_animation_preset(preset);
            }
        }
    });
}
