//! Кнопка нижней служебной полосы: обычная в неё по росту не помещается.
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{
        chrome::{draw_focus_ring, report_button_accessibility},
        control::{Availability, ControlState, ControlStyle, Selection, allocate_control},
    },
};
use egui::{Align2, FontId, Response, Sense, Ui, Vec2};

const INSET: f32 = 9.0;

/// `label` — что на ней написано, `name` — что скажет о ней программа чтения с экрана: одинаковых кнопок в полосе бывает несколько.
pub(super) fn strip_button(
    ui: &mut Ui,
    (label, name): (&str, &str),
    style: ControlStyle,
    ready: Availability,
    config: &AppConfig,
) -> Response {
    let layout = &config.layout.pointing;
    let font = FontId::proportional(layout.button_text);
    let painter = ui.painter();
    let measured = painter.layout_no_wrap(label.to_owned(), font.clone(), config.theme.on_accent);
    let size = Vec2::new(measured.size().x + 2.0 * INSET, layout.button);
    let response = allocate_control(ui, size.ceil(), Sense::click(), ready);
    let state = ControlState::of(&response, Selection::Normal, ready);
    let rect = response.rect;
    ui.painter()
        .rect_filled(rect, SMALL_RADIUS, style.fill(state));
    let ink = style.text(state);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    report_button_accessibility(&response, ready, name);
    response
}
