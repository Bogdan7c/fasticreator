//! Круг цветокоррекции: диск с точкой цвета и ползунок яркости рядом.
//!
//! Оттенки стоят так же, как на векторскопе: куда потянули точку, туда уйдёт и след.
use super::{
    chrome::{draw_focus_ring, report_button_accessibility, slider_grip},
    control::{Availability, ControlState, Selection, allocate_control_with_id},
    shapes::ShapeEdit,
};
use crate::widgets::clicks::Clicks as _;
use crate::{config::AppConfig, theme::AppTheme};
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo,
};
use media_engine::scopes::with_chroma;
use property::Span;
use std::f32::consts::TAU;

/// Ширина места под ползунок яркости.
pub const BRIGHTNESS_WIDTH: f32 = 18.0;
/// Толщина цветного кольца по краю диска.
const RING: f32 = 4.0;
/// Из скольких отрезков сложено кольцо: углов не видно и на большом круге.
const SEGMENTS: u32 = 72;
/// Яркость и насыщенность кольца, в долях сигнала.
const RING_LUMA: f32 = 0.52;
const RING_CHROMA: f32 = 0.26;
/// Насколько диск внутри подкрашен к краю.
const DISC_TINT: f32 = 0.16;
/// Насколько кольцо видно на фоне панели: яркое спорило бы с картинкой.
const RING_SHARE: f32 = 0.7;
const PUCK_RADIUS: f32 = 5.0;
const GRIP_RADIUS: f32 = 5.5;
/// С Shift точка идёт во столько раз медленнее мыши.
const FINE: f32 = 0.2;
const DISC_HINT: &str = "Drag to tint, hold Shift for small steps, double-click to reset the color";
const BRIGHTNESS_HINT: &str = "Brightness in stops, double-click to reset";

/// Диск диаметром `diameter`. Значение — сдвиг `[к синему, к красному]` в круге радиусом 1.
pub fn color_disc(
    ui: &mut Ui,
    label: &str,
    tint: [f32; 2],
    diameter: f32,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<[f32; 2]> {
    let response = placed(ui, "disc", Vec2::splat(diameter), availability);
    let place = response.rect;
    let radius = diameter / 2.0;
    let name = format!("{label} color");
    report_button_accessibility(&response, availability, &name);
    let changed = if response.was_double_clicked() {
        Some([0.0; 2])
    } else {
        dragged_tint(ui, &response, tint, radius - RING)
    };
    let shown = changed.unwrap_or(tint);
    paint_disc(ui.painter(), place, shown, &config.theme);
    let state = ControlState::of(&response, Selection::Normal, availability);
    draw_focus_ring(ui, place, radius, state, config);
    ShapeEdit {
        changed: changed.filter(|next| *next != tint),
        response: response.on_hover_text(DISC_HINT),
    }
}

/// Куда ушла точка. Она двигается вместе с мышью, где бы мышь ни взялась за диск, поэтому
/// нажатие само по себе цвет не меняет.
fn dragged_tint(ui: &Ui, response: &Response, tint: [f32; 2], reach: f32) -> Option<[f32; 2]> {
    if !response.dragged() {
        return None;
    }
    let speed = if ui.input(|input| input.modifiers.shift) {
        FINE
    } else {
        1.0
    };
    // Путь мыши копится отдельно от значения: за краем круга точка ждёт, пока мышь вернётся.
    let [blue, red] = if response.drag_started() {
        let origin = ui.input(|input| input.pointer.press_origin());
        let moved = response.interact_pointer_pos().zip(origin);
        let moved = moved.map_or(Vec2::ZERO, |(now, origin)| now - origin);
        shifted(tint, moved * speed / reach)
    } else {
        let path = ui.data(|kept| kept.get_temp::<[f32; 2]>(response.id))?;
        shifted(path, response.drag_delta() * speed / reach)
    };
    ui.data_mut(|kept| kept.insert_temp(response.id, [blue, red]));
    let beyond = blue.hypot(red).max(1.0);
    Some([blue / beyond, red / beyond])
}

/// Синее справа, красное сверху, а на экране вниз — это плюс.
fn shifted([blue, red]: [f32; 2], by: Vec2) -> [f32; 2] {
    [blue + by.x, red - by.y]
}

fn paint_disc(painter: &Painter, place: Rect, [blue, red]: [f32; 2], theme: &AppTheme) {
    let (center, outer) = (place.center(), place.width() / 2.0);
    let inner = outer - RING;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, theme.lane_bg);
    for step in 0..=SEGMENTS {
        let angle = step as f32 / SEGMENTS as f32 * TAU;
        let direction = Vec2::new(angle.cos(), -angle.sin());
        let hue = hue([angle.cos(), angle.sin()]);
        let tinted = theme.lane_bg.lerp_to_gamma(hue, DISC_TINT);
        let ring = theme.lane_bg.lerp_to_gamma(hue, RING_SHARE);
        // Три точки на угол: край диска и обе стороны кольца.
        mesh.colored_vertex(center + direction * inner, tinted);
        mesh.colored_vertex(center + direction * inner, ring);
        mesh.colored_vertex(center + direction * outer, ring);
        if step > 0 {
            let [disc, near, far] = [1, 2, 3].map(|part| step * 3 + part);
            mesh.add_triangle(0, disc - 3, disc);
            mesh.add_triangle(near - 3, far - 3, far);
            mesh.add_triangle(near - 3, far, near);
        }
    }
    painter.add(Shape::mesh(mesh));
    let line = Stroke::new(1.0, theme.panel_edge);
    painter.hline(center.x - inner..=center.x + inner, center.y, line);
    painter.vline(center.x, center.y - inner..=center.y + inner, line);
    let puck = center + Vec2::new(blue, -red) * inner;
    painter.line_segment([center, puck], Stroke::new(1.0, theme.text_secondary));
    let edge = Stroke::new(1.5, theme.panel_bg);
    painter.circle(puck, PUCK_RADIUS, theme.slider_knob, edge);
}

/// Цвет, в который уводит это направление.
fn hue([blue, red]: [f32; 2]) -> Color32 {
    let color = with_chroma(RING_LUMA, [blue * RING_CHROMA, red * RING_CHROMA]);
    let [red, green, blue] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(red, green, blue)
}

/// Стоячий ползунок яркости: вверх — светлее, посередине — без изменений.
pub fn brightness_slider(
    ui: &mut Ui,
    label: &str,
    stops: f32,
    limits: Span,
    height: f32,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<f32> {
    let theme = &config.theme;
    let size = Vec2::new(BRIGHTNESS_WIDTH, height);
    let response = placed(ui, "brightness", size, availability);
    let place = response.rect;
    // Дорожка короче места на радиус ручки: в крайних положениях ручка видна целиком.
    let track = Rect::from_center_size(place.center(), Vec2::new(3.0, height - 2.0 * GRIP_RADIUS));
    let span = limits.most - limits.least;
    let y_of = |stops: f32| track.bottom() - (stops - limits.least) / span * track.height();
    let grip = slider_grip(ui, &response, y_of(stops), |at| at.y);
    let pointed = grip.zip(response.interact_pointer_pos()).map(|(grip, at)| {
        let share = (track.bottom() - (at.y - grip)) / track.height();
        limits.clamp(limits.least + share * span)
    });
    let changed = if response.was_double_clicked() {
        Some(0.0)
    } else {
        pointed
    };
    let shown = changed.unwrap_or(stops);
    let painter = ui.painter_at(place);
    painter.rect_filled(track, 2.0, theme.slider_track);
    let (rest, knob) = (y_of(0.0), y_of(shown));
    let filled = Rect::from_x_y_ranges(track.x_range(), rest.min(knob)..=rest.max(knob));
    painter.rect_filled(filled, 2.0, theme.slider_fill);
    painter.hline(
        place.x_range().shrink(4.0),
        rest,
        Stroke::new(1.0, theme.slider_fill),
    );
    let center = Pos2::new(track.center().x, knob);
    painter.circle_filled(center, GRIP_RADIUS, theme.slider_knob);
    let state = ControlState::of(&response, Selection::Normal, availability);
    draw_focus_ring(ui, place, 4.0, state, config);
    let name = format!("{label} brightness");
    response.widget_info(|| WidgetInfo::slider(availability.is_enabled(), f64::from(shown), &name));
    ShapeEdit {
        changed: changed.filter(|next| *next != stops),
        response: response.on_hover_text(BRIGHTNESS_HINT),
    }
}

/// Место под деталь круга с постоянным именем.
///
/// Имя из разметки сдвинулось бы, когда от самой правки рядом появляется кнопка сброса, и мышь
/// потеряла бы круг посреди движения.
fn placed(ui: &mut Ui, part: &str, size: Vec2, availability: Availability) -> Response {
    let id = ui.make_persistent_id(part);
    allocate_control_with_id(ui, id, size, Sense::click_and_drag(), availability)
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::scopes::chroma;

    #[test]
    fn the_ring_is_painted_like_the_vectorscope() {
        for angle in [0.3_f32, 1.9, 3.4, 5.5] {
            let [red, green, blue, _] = hue([angle.cos(), angle.sin()]).to_array();
            let [to_blue, to_red] = chroma([red, green, blue].map(|part| f32::from(part) / 255.0));
            let found = to_red.atan2(to_blue).rem_euclid(TAU);
            assert!((found - angle).abs() < 0.05, "{angle}: {found}");
        }
    }

    #[test]
    fn up_is_red_and_right_is_blue() {
        assert_eq!(shifted([0.0, 0.0], Vec2::new(0.5, -0.25)), [0.5, 0.25]);
    }
}
