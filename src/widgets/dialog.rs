//! Окно вопроса или настроек поверх редактора.

use egui::{CornerRadius, Frame, Id, Margin, Modal, Shadow, Stroke};

use crate::config::AppConfig;
use crate::theme::shape::POPUP_RADIUS;

const PADDING: i8 = 18;

/// Модальное окно в стиле редактора: затемняет рабочую область и забирает ввод.
pub fn dialog(id: Id, config: &AppConfig) -> Modal {
    let theme = &config.theme;
    let frame = Frame::new()
        .fill(theme.panel_bg)
        .stroke(Stroke::new(1.0, theme.border_control))
        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
        .inner_margin(Margin::same(PADDING))
        .shadow(Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: theme.popup_shadow,
        });
    Modal::new(id).backdrop_color(theme.backdrop).frame(frame)
}
