//! Значения цветов. Единственное место в программе, где они записаны числами.

use super::{AppTheme, SampleArt, SceneColors, ThemeMode};
use egui::Color32;

/// Цвет в привычной записи `0xRRGGBB`.
const fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// Серый поверх содержимого: уровень от чёрного до белого и непрозрачность.
const fn veil(level: u8, alpha: u8) -> Color32 {
    // egui хранит цвет уже умноженным на непрозрачность.
    let shown = (level as u16 * alpha as u16 / 255) as u8;
    Color32::from_rgba_premultiplied(shown, shown, shown, alpha)
}

/// Матовый графит.
pub(super) const DARK: AppTheme = AppTheme {
    mode: ThemeMode::Dark,

    window_bg: rgb(0x0B0B0C),
    panel_bg: rgb(0x161618),
    panel_edge: rgb(0x26262A),
    timeline_bg: rgb(0x161618),
    lane_bg: rgb(0x1C1C1F),
    stage_bg: rgb(0x0F0F10),
    frame_bg: rgb(0x000000),
    card_bg: rgb(0x222225),
    media_bg: rgb(0x0D0D0F),
    menu_bg: rgb(0x1F1F22),

    text_primary: rgb(0xF2F2F4),
    text_secondary: rgb(0x9C9CA3),
    text_disabled: rgb(0x55555B),

    accent: rgb(0xFF7A3D),
    accent_hover: rgb(0xFF9361),
    accent_pressed: rgb(0xE0632B),
    accent_soft: rgb(0x4A2A1B),
    on_accent: rgb(0x1A0B04),
    contrast: rgb(0xEDEDF0),
    contrast_hover: rgb(0xFFFFFF),
    contrast_pressed: rgb(0xC9C9CF),
    on_contrast: rgb(0x161618),

    surface_raised: rgb(0x242427),
    surface_hover: rgb(0x2E2E32),
    surface_pressed: rgb(0x1B1B1D),
    surface_selected: rgb(0x35353A),
    border_control: rgb(0x313136),
    focus_ring: rgb(0xF2F2F4),
    field_bg: rgb(0x0F0F11),
    field_border: rgb(0x2B2B2F),
    switch_on: rgb(0xEDEDF0),
    switch_off: rgb(0x3A3A3F),
    switch_knob_on: rgb(0x161618),
    switch_knob_off: rgb(0x9C9CA3),
    slider_track: rgb(0x323237),
    slider_fill: rgb(0xB9B9C0),
    slider_knob: rgb(0xF5F5F7),

    clip_video: rgb(0x3A4553),
    clip_audio: rgb(0x31443B),
    clip_text: rgb(0x55443A),
    clip_shape: rgb(0x3D4163),
    clip_layer: rgb(0x4A3F57),
    clip_compound: rgb(0x2F4C53),
    clip_label: rgb(0xF2F2F4),
    clip_meta: rgb(0xC4C4CA),
    clip_missing: rgb(0x6A262D),
    clip_waveform: rgb(0xA6C4B4),
    clip_veil: veil(0x16, 176),
    fade_shade: veil(0x00, 130),
    speed_line: rgb(0xF2F2F4),
    speed_shade: veil(0x00, 130),
    fade_line: veil(0xFF, 170),
    lock_hatch: veil(0x00, 130),
    transition_fill: veil(0x2E, 232),
    marker: rgb(0xC9C9CF),

    overlay_bg: veil(0x00, 200),
    overlay_text: rgb(0xFFFFFF),
    backdrop: veil(0x00, 160),
    popup_shadow: veil(0x00, 120),

    conflict: rgb(0xFF5C6C),
    level_normal: rgb(0xD2D2D7),
    level_loud: rgb(0xF2C14E),

    scope_bg: rgb(0x0B0B0C),
    scope_grid: veil(0xFF, 34),
    scope_text: rgb(0x9C9CA3),
    scope_red: rgb(0xF24D42),
    scope_green: rgb(0x52D16B),
    scope_blue: rgb(0x5585FF),
    scope_before: rgb(0xF2F2F2),

    sample: SAMPLE,
};

/// Светлая бумага.
pub(super) const LIGHT: AppTheme = AppTheme {
    mode: ThemeMode::Light,

    window_bg: rgb(0xE3E3E6),
    panel_bg: rgb(0xF8F8F9),
    panel_edge: rgb(0xD2D2D7),
    timeline_bg: rgb(0xF8F8F9),
    lane_bg: rgb(0xEEEEF0),
    stage_bg: rgb(0xDCDCDF),
    frame_bg: rgb(0x000000),
    card_bg: rgb(0xEAEAED),
    media_bg: rgb(0xD6D6DA),
    menu_bg: rgb(0xFFFFFF),

    text_primary: rgb(0x17171A),
    text_secondary: rgb(0x5E5E66),
    text_disabled: rgb(0xABABB3),

    accent: rgb(0xCF4A0E),
    accent_hover: rgb(0xBF420A),
    accent_pressed: rgb(0xA83907),
    accent_soft: rgb(0xFBD9C8),
    on_accent: rgb(0xFFFFFF),
    contrast: rgb(0x1E1E22),
    contrast_hover: rgb(0x35353B),
    contrast_pressed: rgb(0x47474E),
    on_contrast: rgb(0xFFFFFF),

    surface_raised: rgb(0xECECEF),
    surface_hover: rgb(0xE0E0E4),
    surface_pressed: rgb(0xD3D3D8),
    surface_selected: rgb(0xD8D8DD),
    border_control: rgb(0xCDCDD3),
    focus_ring: rgb(0x17171A),
    field_bg: rgb(0xFFFFFF),
    field_border: rgb(0xCDCDD3),
    switch_on: rgb(0x1E1E22),
    switch_off: rgb(0xC3C3CA),
    switch_knob_on: rgb(0xFFFFFF),
    switch_knob_off: rgb(0xFFFFFF),
    slider_track: rgb(0xD3D3D9),
    slider_fill: rgb(0x55555D),
    slider_knob: rgb(0x1E1E22),

    clip_video: rgb(0xC0CCDA),
    clip_audio: rgb(0xBFD3C6),
    clip_text: rgb(0xE2CFBF),
    clip_shape: rgb(0xC6CAE8),
    clip_layer: rgb(0xD6CAE2),
    clip_compound: rgb(0xB9D5DA),
    clip_label: rgb(0x17171A),
    clip_meta: rgb(0x46464D),
    clip_missing: rgb(0xEDB4BA),
    clip_waveform: rgb(0x3F6B54),
    clip_veil: veil(0xF8, 176),
    fade_shade: veil(0x00, 96),
    speed_line: rgb(0xFFFFFF),
    speed_shade: veil(0x00, 130),
    fade_line: veil(0xFF, 220),
    lock_hatch: veil(0x00, 60),
    transition_fill: veil(0xFF, 226),
    marker: rgb(0x5E5E66),

    // Эти подписи лежат на кадрах, а не на панелях, поэтому тёмные и в светлой теме.
    overlay_bg: veil(0x00, 200),
    overlay_text: rgb(0xFFFFFF),
    backdrop: veil(0x00, 90),
    popup_shadow: veil(0x00, 40),

    conflict: rgb(0xC81E37),
    level_normal: rgb(0x55555D),
    level_loud: rgb(0xD69A12),

    scope_bg: rgb(0x0B0B0C),
    scope_grid: veil(0xFF, 34),
    scope_text: rgb(0x9C9CA3),
    scope_red: rgb(0xF24D42),
    scope_green: rgb(0x52D16B),
    scope_blue: rgb(0x5585FF),
    scope_before: rgb(0xF2F2F2),

    sample: SAMPLE,
};

const SAMPLE: SampleArt = SampleArt {
    day: SceneColors {
        sky: rgb(0x4682BE),
        sun: rgb(0xFAD26E),
        hill: rgb(0x3C7850),
    },
    dusk: SceneColors {
        sky: rgb(0x5A376E),
        sun: rgb(0xF0785A),
        hill: rgb(0x2D284B),
    },
    warm_filter: rgb(0xE69646),
    ink: rgb(0xFFFFFF),
    shade: rgb(0x000000),
    title: rgb(0x343A43),
    drawing: rgb(0x85858C),
};
