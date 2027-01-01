//! Кнопка с подписью: одна на верхнюю полосу, библиотеку и диалоги.

use egui::{
    Align, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, text::LayoutJob,
};

use crate::config::{AppConfig, AppTheme};
use crate::theme::shape::{BUTTON_HEIGHT, CONTROL_RADIUS, SMALL_RADIUS, TOOL_ICON};
use crate::widgets::chrome::{draw_focus_ring, report_button_accessibility};
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, allocate_control,
};
use crate::widgets::icons::{IconKind, draw_icon};

const SIDE_INSET: f32 = 12.0;
/// Поле над и под подписью, перенесённой на несколько строк.
const WRAPPED_INSET: f32 = 5.0;
const ICON_GAP: f32 = 5.0;
const LABEL_SIZE: f32 = 12.5;
const TOGGLE_HEIGHT: f32 = 24.0;
const TOGGLE_INSET: f32 = 9.0;
const TOGGLE_LABEL_SIZE: f32 = 11.0;
/// Место под стрелку у кнопки, которая открывает список, и сама стрелка.
const ARROW_ROOM: f32 = 12.0;
const ARROW: Vec2 = Vec2::new(7.0, 4.5);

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

/// Сколько занимает кнопка без значка с такой подписью.
pub fn button_width(ui: &Ui, label: &str) -> f32 {
    let font = FontId::proportional(LABEL_SIZE);
    // Ширина не зависит от цвета.
    let written = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    (SIDE_INSET * 2.0 + written.size().x).ceil()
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
    #[cfg(test)]
    let label: &str = &crate::widgets::words::said(label);
    let theme = &config.theme;
    let font = FontId::proportional(LABEL_SIZE);
    let lead = icon.map_or(0.0, |_| TOOL_ICON + ICON_GAP);
    let width = (lead + button_width(ui, label)).ceil();
    let response = allocate_control(
        ui,
        Vec2::new(width, BUTTON_HEIGHT),
        Sense::click(),
        availability,
    );
    let rect = response.rect;
    let state = ControlState::of(&response, Selection::Normal, availability);
    let painter = ui.painter_at(rect);
    let ink = paint_plate(&painter, rect, look, state, availability, theme);
    let left = rect.left() + SIDE_INSET;
    if let Some(icon) = icon {
        let center = Pos2::new(left + TOOL_ICON / 2.0, rect.center().y);
        draw_icon(
            &painter,
            Rect::from_center_size(center, Vec2::splat(TOOL_ICON)),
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
    finish(ui, response, state, label, availability, config)
}

/// [`labelled_button`], которая не шире отведённого места: подпись длиннее него переносится по словам, а кнопка растёт
/// в высоту. Подпись не режется и панель не распирает.
pub fn fitting_button(
    ui: &mut Ui,
    label: &str,
    look: ButtonLook,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    #[cfg(test)]
    let said: &str = &crate::widgets::words::said(label);
    #[cfg(not(test))]
    let said = label;
    let room = ui.available_width();
    if button_width(ui, said) <= room {
        return labelled_button(ui, None, label, look, availability, config);
    }
    let theme = &config.theme;
    let mut job = LayoutJob::simple(
        said.to_owned(),
        FontId::proportional(LABEL_SIZE),
        Color32::PLACEHOLDER,
        room - SIDE_INSET * 2.0,
    );
    job.halign = Align::Center;
    let written = ui.painter().layout_job(job);
    let height = (written.size().y + WRAPPED_INSET * 2.0).max(BUTTON_HEIGHT);
    let size = Vec2::new(room, height);
    let response = allocate_control(ui, size, Sense::click(), availability);
    let rect = response.rect;
    let state = ControlState::of(&response, Selection::Normal, availability);
    let painter = ui.painter_at(rect);
    let ink = paint_plate(&painter, rect, look, state, availability, theme);
    // У строк по середине точка привязки — середина, а не левый край.
    let top = Pos2::new(rect.center().x, rect.center().y - written.size().y / 2.0);
    painter.galley_with_override_text_color(top, written, ink);
    finish(ui, response, state, said, availability, config)
}

/// Подложка кнопки. Отдаёт цвет, которым писать на ней.
fn paint_plate(
    painter: &Painter,
    rect: Rect,
    look: ButtonLook,
    state: ControlState,
    availability: Availability,
    theme: &AppTheme,
) -> Color32 {
    let style = look.style(theme);
    painter.rect_filled(rect, CONTROL_RADIUS, style.fill(state));
    if look == ButtonLook::Raised || !availability.is_enabled() {
        painter.rect_stroke(
            rect,
            CONTROL_RADIUS,
            Stroke::new(1.0, theme.border_control),
            StrokeKind::Inside,
        );
    }
    style.text(state)
}

/// Кольцо фокуса, доступное имя и причина недоступности.
fn finish(
    ui: &Ui,
    response: Response,
    state: ControlState,
    label: &str,
    availability: Availability,
    config: &AppConfig,
) -> Response {
    draw_focus_ring(ui, response.rect, CONTROL_RADIUS, state, config);
    report_button_accessibility(&response, availability, label);
    match availability.reason() {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    }
}

/// Что стоит в кнопке после подписи.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    Nothing,
    /// Стрелка вниз: по щелчку откроется список.
    Arrow,
}

/// Сколько места займёт `toggle_button` с такой подписью.
pub fn toggle_width(ui: &Ui, label: &str) -> f32 {
    let font = FontId::proportional(TOGGLE_LABEL_SIZE);
    let color = ui.visuals().text_color();
    let measured = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    (TOGGLE_INSET * 2.0 + measured.size().x).ceil()
}

/// То же для [`list_button`].
pub fn list_width(ui: &Ui, label: &str) -> f32 {
    toggle_width(ui, label) + ARROW_ROOM
}

/// Небольшая кнопка, которая остаётся нажатой: включает вид или панель.
pub fn toggle_button(
    ui: &mut Ui,
    label: &str,
    selection: Selection,
    config: &AppConfig,
) -> Response {
    toggle_with(ui, label, selection, Tail::Nothing, config)
}

/// Такая же кнопка, но со стрелкой: в ней выбранное, а по щелчку — список остального.
pub fn list_button(ui: &mut Ui, label: &str, config: &AppConfig) -> Response {
    toggle_with(ui, label, Selection::Selected, Tail::Arrow, config)
}

/// То же, но спокойное: список стоит среди других ручек строки и внимания не требует.
pub fn quiet_list_button(ui: &mut Ui, label: &str, config: &AppConfig) -> Response {
    toggle_with(ui, label, Selection::Normal, Tail::Arrow, config)
}

fn toggle_with(
    ui: &mut Ui,
    label: &str,
    selection: Selection,
    tail: Tail,
    config: &AppConfig,
) -> Response {
    let theme = &config.theme;
    let font = FontId::proportional(TOGGLE_LABEL_SIZE);
    let tail_room = match tail {
        Tail::Nothing => 0.0,
        Tail::Arrow => ARROW_ROOM,
    };
    let size = Vec2::new(toggle_width(ui, label) + tail_room, TOGGLE_HEIGHT);
    let enabled = Availability::enabled();
    let response = allocate_control(ui, size, Sense::click(), enabled);
    let rect = response.rect;
    let state = ControlState::of(&response, selection, enabled);
    let (fill, ink) = match (selection.is_selected(), response.hovered()) {
        (true, _) => (theme.contrast, theme.on_contrast),
        (false, true) => (theme.surface_hover, theme.text_primary),
        (false, false) => (theme.surface_raised, theme.text_primary),
    };
    ui.painter().rect_filled(rect, SMALL_RADIUS, fill);
    let words = rect.with_max_x(rect.right() - tail_room);
    ui.painter()
        .text(words.center(), Align2::CENTER_CENTER, label, font, ink);
    if tail == Tail::Arrow {
        let middle = Pos2::new(words.right(), rect.center().y);
        let arrow = Rect::from_center_size(middle, ARROW);
        let corners = vec![arrow.left_top(), arrow.right_top(), arrow.center_bottom()];
        ui.painter()
            .add(Shape::convex_polygon(corners, ink, Stroke::NONE));
    }
    draw_focus_ring(ui, rect, SMALL_RADIUS, state, config);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selection.is_selected(),
            label,
        )
    });
    response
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
