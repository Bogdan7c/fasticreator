//! Стиль готовых виджетов egui, собранный из палитры: поля, списки, подсказки, меню.

use super::{AppTheme, ThemeMode, shape};
use egui::{Context, CornerRadius, Margin, Shadow, Stroke, Theme, ThemePreference, Visuals};

/// Непрозрачность полосы прокрутки, когда мышь далеко от неё.
const DORMANT_SCROLL_OPACITY: f32 = 0.35;
const CONTROLS: CornerRadius = CornerRadius::same(shape::CONTROL_RADIUS as u8);
const POPUPS: CornerRadius = CornerRadius::same(shape::POPUP_RADIUS as u8);

/// Отдаёт стиль контексту и переключает egui на нужную из двух его тем.
pub fn install(context: &Context, theme: &AppTheme) {
    let egui_theme = match theme.mode {
        ThemeMode::Dark => Theme::Dark,
        ThemeMode::Light => Theme::Light,
    };
    context.style_mut_of(egui_theme, |style| {
        style.visuals = visuals(theme);
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        // Рамку и отступы окон рисует сам проект.
        style.spacing.window_margin = Margin::ZERO;
        style.spacing.menu_margin = Margin::same(5);
        // Полоса прокрутки видна и без мыши: иначе непонятно, что список длиннее панели.
        style.spacing.scroll.dormant_handle_opacity = DORMANT_SCROLL_OPACITY;
    });
    context.set_theme(match theme.mode {
        ThemeMode::Dark => ThemePreference::Dark,
        ThemeMode::Light => ThemePreference::Light,
    });
    context.options_mut(|options| {
        // Масштаб меняет только меню Layout: клавиши egui спорили бы с масштабом таймлайна.
        options.zoom_with_keyboard = false;
        // Ctrl+Q ведёт редактор: он сначала спрашивает о несохранённом проекте.
        options.quit_shortcuts.clear();
    });
}

fn visuals(theme: &AppTheme) -> Visuals {
    // Основа своя у каждой темы: в ней лежит и сглаживание букв под светлый или тёмный фон.
    let mut visuals = match theme.mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };
    visuals.panel_fill = theme.panel_bg;
    visuals.window_fill = theme.menu_bg;
    visuals.window_stroke = Stroke::new(1.0, theme.border_control);
    visuals.window_corner_radius = POPUPS;
    visuals.menu_corner_radius = POPUPS;
    visuals.window_shadow.color = theme.popup_shadow;
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: theme.popup_shadow,
    };
    visuals.extreme_bg_color = theme.field_bg;
    visuals.faint_bg_color = theme.surface_raised;
    visuals.override_text_color = Some(theme.text_primary);
    visuals.weak_text_color = Some(theme.text_secondary);
    visuals.hyperlink_color = theme.accent;
    visuals.warn_fg_color = theme.level_loud;
    visuals.error_fg_color = theme.conflict;
    visuals.selection.bg_fill = theme.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, theme.accent);
    visuals.text_cursor.stroke.color = theme.accent;
    visuals.slider_trailing_fill = true;

    let widgets = &mut visuals.widgets;
    for (state, fill, edge, ink) in [
        (
            &mut widgets.noninteractive,
            theme.panel_bg,
            theme.panel_edge,
            theme.text_secondary,
        ),
        (
            &mut widgets.inactive,
            theme.surface_raised,
            theme.border_control,
            theme.text_primary,
        ),
        (
            &mut widgets.hovered,
            theme.surface_hover,
            theme.border_control,
            theme.text_primary,
        ),
        (
            &mut widgets.active,
            theme.surface_pressed,
            theme.border_control,
            theme.text_primary,
        ),
        (
            &mut widgets.open,
            theme.surface_selected,
            theme.border_control,
            theme.text_primary,
        ),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, edge);
        state.fg_stroke = Stroke::new(1.0, ink);
        state.corner_radius = CONTROLS;
        // Контрол под курсором не раздувается: в плотной панели это выглядит как дрожание.
        state.expansion = 0.0;
    }
    visuals
}
