//! Круг цвета с сеткой: узел ведут мышью, и его цвет едет туда же.
//!
//! Круг повёрнут как векторскоп: синее справа, красное сверху. Середина — серое, она неподвижна.
use super::{Gesture, ShapeEdit, gesture, hint, paint_handle, sense};
use crate::{
    config::AppConfig,
    theme::{AppTheme, shape::SMALL_RADIUS},
    widgets::{chrome::report_button_accessibility, control::Availability},
};
use effect_catalog::{Grid, WarperKnob};
use egui::{Color32, Mesh, Painter, Pos2, Shape, Stroke, Ui, Vec2};
use media_engine::scopes::with_chroma;
use std::f32::consts::TAU;

/// Поле вокруг круга: узел можно вывести за край.
const MARGIN: f32 = 16.0;
const LARGEST: f32 = 300.0;
const SEGMENTS: usize = 72;
/// На сколько отрезков делится линия сетки между узлами кольца.
const RING_STEPS: usize = 6;
/// Яркость цветов на круге и насколько они видны.
const LUMA: f32 = 0.5;
const SHARE: f32 = 0.5;
const HINT: &str = "Drag a point to move its color, right-click to put it back";

pub fn color_warper(
    ui: &mut Ui,
    label: &str,
    grid: &Grid,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<Grid> {
    let theme = &config.theme;
    let width = ui.available_width();
    let size = Vec2::new(width, width.min(LARGEST));
    let (place, response) = ui.allocate_exact_size(size, sense(availability));
    report_button_accessibility(&response, availability, label);
    let circle = Circle {
        center: place.center(),
        radius: size.min_elem() / 2.0 - MARGIN,
        size: grid.size(),
    };
    let shifts = grid.shifts().iter().enumerate();
    let nodes: Vec<Pos2> = shifts
        .map(|(index, shift)| circle.shown(index, *shift))
        .collect();
    let changed = match gesture(ui, &response, &nodes) {
        Some(Gesture::Move { index, to }) => {
            let shift = circle.shift(index, to);
            grid.with_shift(index, shift.map(|part| WarperKnob::SHIFTS.clamp(part)))
        }
        Some(Gesture::Remove(index)) => grid.with_shift(index, [0.0; 2]),
        // Число узлов задаёт эффект.
        Some(Gesture::Add(_) | Gesture::Take(_)) | None => None,
    };

    let painter = ui.painter_at(place);
    painter.rect_filled(place, SMALL_RADIUS, theme.lane_bg);
    circle.paint(&painter, theme);
    circle.paint_net(&painter, &nodes, theme);
    for (index, node) in nodes.iter().enumerate() {
        let is_moved = grid.shifts()[index] != [0.0; 2];
        if is_moved {
            // Откуда цвет увели.
            let home = circle.shown(index, [0.0; 2]);
            painter.line_segment([home, *node], Stroke::new(1.5, theme.accent));
        }
        paint_handle(&painter, *node, response.hover_pos(), theme);
    }
    ShapeEdit {
        changed: changed.filter(|next| next != grid),
        response: hint(
            response,
            grid.shifts().iter().all(|shift| *shift == [0.0; 2]),
            HINT,
        ),
    }
}

/// Где узлы стоят, пока их не сдвинули.
struct Circle {
    center: Pos2,
    radius: f32,
    size: [usize; 2],
}

impl Circle {
    /// Место узла `[к синему, к красному]` в радиусах круга.
    fn home(&self, index: usize) -> [f32; 2] {
        let [hues, rings] = self.size;
        let turn = (index % hues) as f32 / hues as f32 * TAU;
        let reach = (index / hues + 1) as f32 / rings as f32;
        [turn.cos() * reach, turn.sin() * reach]
    }

    /// Красное сверху, а на экране вниз — это плюс.
    fn at(&self, [blue, red]: [f32; 2]) -> Pos2 {
        self.center + Vec2::new(blue, -red) * self.radius
    }

    fn shown(&self, index: usize, [blue, red]: [f32; 2]) -> Pos2 {
        let home = self.home(index);
        self.at([home[0] + blue, home[1] + red])
    }

    fn shift(&self, index: usize, to: Pos2) -> [f32; 2] {
        let home = self.home(index);
        let place = (to - self.center) / self.radius;
        [place.x - home[0], -place.y - home[1]]
    }

    fn paint(&self, painter: &Painter, theme: &AppTheme) {
        let mut mesh = Mesh::default();
        mesh.colored_vertex(self.center, self.color([0.0; 2], theme));
        for step in 0..=SEGMENTS {
            let (red, blue) = (step as f32 / SEGMENTS as f32 * TAU).sin_cos();
            mesh.colored_vertex(self.at([blue, red]), self.color([blue, red], theme));
            if step > 0 {
                mesh.add_triangle(0, step as u32, step as u32 + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
    }

    /// Цвет этого места на векторскопе, приглушённый до фона.
    fn color(&self, place: [f32; 2], theme: &AppTheme) -> Color32 {
        let shown = with_chroma(LUMA, place.map(|part| part * WarperKnob::REACH));
        let [red, green, blue] = shown.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        theme
            .lane_bg
            .lerp_to_gamma(Color32::from_rgb(red, green, blue), SHARE)
    }

    /// Кольца и лучи между узлами.
    fn paint_net(&self, painter: &Painter, nodes: &[Pos2], theme: &AppTheme) {
        let line = Stroke::new(1.0, theme.text_secondary);
        let [hues, _] = self.size;
        for (index, node) in nodes.iter().enumerate() {
            let inner = index
                .checked_sub(hues)
                .map_or(self.center, |inner| nodes[inner]);
            painter.line_segment([inner, *node], line);
            let ring = index / hues * hues;
            let around = |step: usize| nodes[ring + (index % hues + hues + step - 1) % hues];
            let corners = [around(0), *node, around(2), around(3)];
            let arc = (0..=RING_STEPS).map(|step| smooth(corners, step as f32 / RING_STEPS as f32));
            painter.add(Shape::line(arc.collect(), line));
        }
    }
}

/// Точка плавной линии между средними из четырёх узлов: тот же сплайн, что в шейдере.
fn smooth(nodes: [Pos2; 4], along: f32) -> Pos2 {
    let [before, from, to, after] = nodes.map(Pos2::to_vec2);
    let (square, cube) = (along * along, along * along * along);
    let place = before * (2.0 * square - along - cube)
        + from * (2.0 - 5.0 * square + 3.0 * cube)
        + to * (along + 4.0 * square - 3.0 * cube)
        + after * (cube - square);
    (place * 0.5).to_pos2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_stays_under_the_mouse_and_red_is_on_top() {
        let circle = Circle {
            center: Pos2::new(100.0, 80.0),
            radius: 60.0,
            size: [12, 3],
        };
        // Четвёртый столбец — четверть круга от синего: чисто красное направление.
        let red = circle.shown(12 * 2 + 3, [0.0; 2]);
        assert!((red - Pos2::new(100.0, 20.0)).length() < 1e-3, "{red:?}");
        let [blue, red] = circle.shift(17, circle.shown(17, [0.25, -0.1]));
        assert!((blue - 0.25).abs() < 1e-5 && (red + 0.1).abs() < 1e-5);
    }

    #[test]
    fn the_line_goes_through_its_nodes() {
        let nodes = [[0.0, 0.0], [1.0, 2.0], [3.0, 1.0], [4.0, 4.0]].map(Pos2::from);
        assert_eq!(smooth(nodes, 0.0), nodes[1]);
        assert_eq!(smooth(nodes, 1.0), nodes[2]);
    }
}
