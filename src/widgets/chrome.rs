//! Общие нарисованные контролы: кнопки, слайдеры, переключатели, поле поиска.
//! Панели рисуют кнопки сами ради паритета; egui берём только для ввода текста.

use eframe::egui::{
    Align2, Color32, FontId, Frame, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::config::AppConfig;
use crate::widgets::control::{ControlState, ControlStyle, InteractionPhase, Selection};
use crate::widgets::icons::{IconKind, draw_icon};

pub fn panel_frame(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::NONE)
}

pub fn panel_frame_with_margin(fill: Color32, margin: Margin) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(margin)
        .stroke(Stroke::NONE)
}

pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    kind: IconKind,
    color: Color32,
    selection: Selection,
    tooltip: &str,
    config: &AppConfig,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let painter = ui.painter_at(rect);
    // Значковая кнопка заливается только в живых состояниях: подсветка, нажатие, включённость.
    let state = ControlState::new(InteractionPhase::from_response(&response), selection);
    painter.rect_filled(rect, 4.0, ControlStyle::ghost(&config.theme).fill(state));
    let square = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.58));
    draw_icon(&painter, square, kind, color);
    response.on_hover_text(tooltip)
}

pub fn export_button(ui: &mut Ui, config: &AppConfig) -> Response {
    let size = Vec2::new(78.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Акцентная кнопка светлеет под курсором и темнеет при нажатии, текст остаётся контрастным.
    let style = ControlStyle::accent(&config.theme);
    let state = ControlState::from_response(&response);
    painter.rect_filled(rect, 6.0, style.fill(state));
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Vec2::splat(14.0),
    );
    draw_icon(&painter, icon, IconKind::Export, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Export",
        FontId::proportional(12.5),
        style.text(state),
    );
    response.on_hover_text("Export")
}

pub fn outline_button(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    config: &AppConfig,
) -> Response {
    let width = 18.0 + label.len() as f32 * 6.6;
    let size = Vec2::new(width.max(72.0), 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Вторичная кнопка: своя заливка, своя подсветка, светлеющий текст не нужен.
    let style = ControlStyle::raised(&config.theme);
    let state = ControlState::from_response(&response);
    painter.rect_filled(rect, 6.0, style.fill(state));
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, config.theme.border_control),
        StrokeKind::Inside,
    );
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        Vec2::splat(13.0),
    );
    draw_icon(&painter, icon, kind, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    response.on_hover_text(label)
}

pub fn cyan_button(
    ui: &mut Ui,
    kind: IconKind,
    label: &str,
    config: &AppConfig,
) -> Response {
    let width = 28.0 + label.len() as f32 * 6.4;
    let size = Vec2::new(width.max(68.0), 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Второе акцентное семейство: клавиша воспроизведения и ввоз файлов.
    let style = ControlStyle::accent(&config.theme);
    let state = ControlState::from_response(&response);
    painter.rect_filled(rect, 5.0, style.fill(state));
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 12.0, rect.center().y),
        Vec2::splat(12.0),
    );
    draw_icon(&painter, icon, kind, style.text(state));
    painter.text(
        Pos2::new(rect.left() + 21.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    response.on_hover_text(label)
}

pub fn toggle_switch(ui: &mut Ui, on: Selection, config: &AppConfig) -> Response {
    let size = Vec2::new(34.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    // Включённое положение приходит из модели как отметка Selection::Selected.
    let state = ControlState::new(InteractionPhase::from_response(&response), on);
    let style = ControlStyle::switch(&config.theme);
    painter.rect_filled(rect, 9.0, style.fill(state));
    let x = if state.is_selected() {
        rect.right() - 9.0
    } else {
        rect.left() + 9.0
    };
    painter.circle_filled(Pos2::new(x, rect.center().y), 7.0, style.text(state));
    response
}

pub fn keyframe_diamond(ui: &mut Ui, config: &AppConfig) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Ромб ключевого кадра: серый в покое, бирюзовый под курсором.
    let state = ControlState::from_response(&response);
    let color = ControlStyle::accent_hint(&config.theme).text(state);
    draw_icon(&painter, rect.shrink(2.0), IconKind::Diamond, color);
    response.on_hover_text("Keyframe")
}

pub fn reset_button(ui: &mut Ui, config: &AppConfig) -> Response {
    icon_button(
        ui,
        18.0,
        IconKind::Reset,
        config.theme.text_secondary,
        // Сброс включается кликом, отметки модели у него нет.
        Selection::Normal,
        "Reset",
        config,
    )
}

pub fn track_slider(
    ui: &mut Ui,
    value: &mut f32,
    range: core::ops::RangeInclusive<f32>,
    width: f32,
    config: &AppConfig,
) -> Response {
    let size = Vec2::new(width, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 3.0));
    painter.rect_filled(track, 2.0, config.theme.slider_track);
    let minimum = *range.start();
    let maximum = *range.end();
    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let next = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *value = minimum + next * (maximum - minimum);
        }
    }
    let t = ((*value - minimum) / (maximum - minimum)).clamp(0.0, 1.0);
    let filled = Rect::from_min_max(
        track.left_top(),
        Pos2::new(track.left() + track.width() * t, track.bottom()),
    );
    painter.rect_filled(filled, 2.0, config.theme.slider_fill);
    let knob = Pos2::new(rect.left() + rect.width() * t, rect.center().y);
    painter.circle_filled(knob, 6.0, config.theme.slider_knob);
    response
}

pub fn value_field(
    ui: &mut Ui,
    text: &str,
    config: &AppConfig,
) -> Response {
    let size = Vec2::new(58.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, config.theme.field_bg);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.0),
        config.theme.text_primary,
    );
    response
}

pub fn pill_tab(
    ui: &mut Ui,
    label: &str,
    selection: Selection,
    config: &AppConfig,
) -> Response {
    let width = (label.len() as f32 * 7.2 + 18.0).max(58.0);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Вкладка-плашка: заливка появляется под курсором, у нажатой и у выбранной.
    let state = ControlState::new(InteractionPhase::from_response(&response), selection);
    let style = ControlStyle::tab_pill(&config.theme);
    painter.rect_filled(rect, 5.0, style.fill(state));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        style.text(state),
    );
    response
}

pub fn text_tab(
    ui: &mut Ui,
    label: &str,
    selection: Selection,
    config: &AppConfig,
) -> Response {
    let width = (label.len() as f32 * 7.4 + 12.0).max(44.0);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Вкладка одной подписью: заливки нет, цвет текста несёт всё состояние.
    let state = ControlState::new(InteractionPhase::from_response(&response), selection);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        ControlStyle::tab_text(&config.theme).text(state),
    );
    response
}

pub fn search_field(ui: &mut Ui, text: &mut String, tooltip: &str, config: &AppConfig) {
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = 6.0;
        let height = 26.0;
        let width = row.available_width();
        let (rect, _) = row.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let painter = row.painter_at(rect);
        painter.rect_filled(rect, 6.0, config.theme.field_bg);
        painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, config.theme.field_border),
            StrokeKind::Inside,
        );
        let lens = Rect::from_center_size(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Vec2::splat(12.0),
        );
        draw_icon(&painter, lens, IconKind::Search, config.theme.text_secondary);
        let field = Rect::from_min_max(
            Pos2::new(rect.left() + 26.0, rect.top() + 3.0),
            Pos2::new(rect.right() - 6.0, rect.bottom() - 3.0),
        );
        row.scope_builder(
            eframe::egui::UiBuilder::new().max_rect(field),
            |inner| {
                inner.add(
                    eframe::egui::TextEdit::singleline(text)
                        .frame(Frame::NONE)
                        .hint_text(tooltip)
                        .desired_width(field.width()),
                );
            },
        );
    });
}

pub fn logo(ui: &mut Ui, config: &AppConfig) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 5.0, config.theme.accent);
    let triangle = vec![
        Pos2::new(rect.left() + 7.0, rect.top() + 5.5),
        Pos2::new(rect.right() - 5.5, rect.center().y),
        Pos2::new(rect.left() + 7.0, rect.bottom() - 5.5),
    ];
    painter.add(eframe::egui::Shape::convex_polygon(
        triangle,
        config.theme.on_accent,
        Stroke::NONE,
    ));
}

pub fn current_clock() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let since_midnight = seconds % 86400;
    format!(
        "{:02}:{:02}:{:02}",
        since_midnight / 3600,
        (since_midnight % 3600) / 60,
        since_midnight % 60
    )
}
