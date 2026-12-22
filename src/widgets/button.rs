//! Кнопка с подписью: одна на верхнюю полосу, библиотеку и диалоги.

use egui::{Align2, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::config::{AppConfig, AppTheme};
use crate::theme::shape::{BUTTON_HEIGHT, CONTROL_RADIUS};
use crate::widgets::chrome::{draw_focus_ring, report_button_accessibility};
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, allocate_control,
};
use crate::widgets::icons::{IconKind, draw_icon};

const SIDE_INSET: f32 = 12.0;
const ICON_SIZE: f32 = 14.0;
const ICON_GAP: f32 = 7.0;
const LABEL_SIZE: f32 = 12.5;

/// Вес кнопки среди соседей.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonLook {
    /// Цвет акцента: главное действие программы, экспорт.
    Accent,
    /// Самая контрастная из серых: главное действие своей панели или вопроса.
    Contrast,
    /// Обычная кнопка с рамкой.
    Raised,
}

impl ButtonLook {
    fn style(self, theme: &AppTheme) -> ControlStyle {
        match self {
            Self::Accent => ControlStyle::accent(theme),
            Self::Contrast => ControlStyle::contrast(theme),
            Self::Raised => ControlStyle::raised(theme),
        }
    }
}

/// Рисует кнопку по ширине подписи. Недоступная объясняет причину и не принимает ввод.
pub fn labelled_button(
    ui: &mut Ui,
    icon: Option<IconKind>,
    label: &str,
    look: ButtonLook,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    let theme = &config.theme;
    let font = FontId::proportional(LABEL_SIZE);
    // Ширина не зависит от цвета, а цвет известен только после разметки.
    let measured = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme.text_primary);
    let lead = icon.map_or(0.0, |_| ICON_SIZE + ICON_GAP);
    let width = (SIDE_INSET * 2.0 + lead + measured.size().x).ceil();
    let response = allocate_control(
        ui,
        Vec2::new(width, BUTTON_HEIGHT),
        Sense::click(),
        availability,
    );
    let rect = response.rect;
    let state = ControlState::of(&response, Selection::Normal, availability);
    let style = look.style(theme);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CONTROL_RADIUS, style.fill(state));
    if look == ButtonLook::Raised || !availability.is_enabled() {
        painter.rect_stroke(
            rect,
            CONTROL_RADIUS,
            Stroke::new(1.0, theme.border_control),
            StrokeKind::Inside,
        );
    }
    let ink = style.text(state);
    let left = rect.left() + SIDE_INSET;
    if let Some(icon) = icon {
        let center = Pos2::new(left + ICON_SIZE / 2.0, rect.center().y);
        draw_icon(
            &painter,
            Rect::from_center_size(center, Vec2::splat(ICON_SIZE)),
            icon,
            ink,
        );
    }
    painter.text(
        Pos2::new(left + lead, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        ink,
    );
    draw_focus_ring(ui, rect, CONTROL_RADIUS, state, config);
    report_button_accessibility(&response, availability, label);
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    #[test]
    fn button_fits_its_label_and_obeys_availability() {
        let config = AppConfig::default();
        let mut window = Harness::new_ui_state(
            |ui, clicks: &mut Vec<&str>| {
                for (label, availability) in [
                    ("Ok", Availability::enabled()),
                    ("A much longer label", Availability::enabled()),
                    ("Off", Availability::disabled("not now")),
                ] {
                    let look = ButtonLook::Contrast;
                    if labelled_button(ui, None, label, look, availability, &config).clicked() {
                        clicks.push(label);
                    }
                }
            },
            Vec::new(),
        );
        let width = |window: &Harness<'_, _>, label| window.get_by_label(label).rect().width();
        assert!(width(&window, "A much longer label") > width(&window, "Ok") + 60.0);
        for label in ["Ok", "A much longer label"] {
            window.get_by_label(label).click();
            window.run();
        }
        window.get_by_label_contains("Off").click();
        window.run();
        assert_eq!(*window.state(), ["Ok", "A much longer label"]);
    }
}
