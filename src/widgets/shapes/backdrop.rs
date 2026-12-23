//! Фон графиков цвета: по нему видно, какой цвет стоит под каждой точкой кривой.
use crate::theme::AppTheme;
use effect_catalog::CurveAxis;
use egui::{Color32, Mesh, Painter, Rect, Shape};
use media_engine::{color_range::chroma_of, scopes::with_chroma};
use std::sync::LazyLock;

/// Из скольких отрезков сложен круг оттенков.
const HUES: usize = 48;
/// Яркость и цветность круга в Oklab: такие экран показывает почти у всех оттенков, поэтому ни один
/// не выделяется пятном.
const LIGHTNESS: f64 = 0.7;
const CHROMA: f64 = 0.15;
/// Насколько оттенки видны на фоне: яркие спорили бы с картинкой и с самой кривой.
const HUE_SHARE: f32 = 0.34;
/// Полоска у нижнего края графика яркости и насыщенности.
const STRIP: f32 = 4.0;

/// Яркость и насыщенность полосы оттенков векторскопа: такие есть у каждого оттенка.
const SCOPE_LUMA: f32 = 0.55;
const SCOPE_SATURATION: f32 = 0.42;

static HUE_COLORS: LazyLock<[Color32; HUES]> =
    LazyLock::new(|| std::array::from_fn(|index| exact_hue(index as f64 / HUES as f64)));

fn exact_hue(place: f64) -> Color32 {
    let [red, green, blue] = color::color_of_hue(place, LIGHTNESS, CHROMA)
        .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(red, green, blue)
}

/// Цвет места на круге оттенков; 0 и 1 — красный.
pub fn hue_color(place: f32) -> Color32 {
    let along = place.rem_euclid(1.0) * HUES as f32;
    let index = along as usize % HUES;
    let next = HUE_COLORS[(index + 1) % HUES];
    HUE_COLORS[index].lerp_to_gamma(next, along.fract())
}

/// Полоса оттенков в порядке векторскопа: от красного через жёлтый и зелёный обратно к красному.
pub fn paint_scope_hues(painter: &Painter, area: Rect) {
    ramp(painter, area, HUES, |along| {
        let place = chroma_of(along * 360.0, SCOPE_SATURATION);
        let [red, green, blue] =
            with_chroma(SCOPE_LUMA, place).map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        Color32::from_rgb(red, green, blue)
    });
}

/// Закрашивает график под кривой. Обычной кривой фон не нужен.
pub(super) fn paint_axis(painter: &Painter, area: Rect, axis: CurveAxis, theme: &AppTheme) {
    let strip = area.with_min_y(area.bottom() - STRIP);
    match axis {
        CurveAxis::Plain => {}
        CurveAxis::Hue => ramp(painter, area, HUES, |along| {
            theme.lane_bg.lerp_to_gamma(hue_color(along), HUE_SHARE)
        }),
        CurveAxis::Tone => ramp(painter, strip, 1, |along| {
            theme.lane_bg.lerp_to_gamma(theme.slider_knob, along)
        }),
        CurveAxis::Saturation => ramp(painter, strip, 1, |along| {
            theme.border_control.lerp_to_gamma(hue_color(0.0), along)
        }),
    }
}

/// Полоса, цвет которой меняется слева направо.
fn ramp(painter: &Painter, area: Rect, steps: usize, color: impl Fn(f32) -> Color32) {
    let mut mesh = Mesh::default();
    for step in 0..=steps {
        let along = step as f32 / steps as f32;
        let x = area.left() + area.width() * along;
        mesh.colored_vertex(egui::pos2(x, area.top()), color(along));
        mesh.colored_vertex(egui::pos2(x, area.bottom()), color(along));
        if step > 0 {
            let right = step as u32 * 2;
            mesh.add_triangle(right - 2, right - 1, right);
            mesh.add_triangle(right - 1, right, right + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_circle_of_hues_closes() {
        assert_eq!(hue_color(0.0), hue_color(1.0));
        let red = hue_color(0.0);
        let blue = hue_color(0.65);
        assert!(red.r() > red.b() && blue.b() > blue.r());
    }
}
