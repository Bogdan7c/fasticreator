//! Полоска яркости от чёрного до белого с двумя границами: где кончаются тени и начинаются света.
use super::{chrome::report_button_accessibility, control::Availability, shapes::ShapeEdit};
use crate::widgets::clicks::Clicks as _;
use crate::{config::AppConfig, theme::shape::SMALL_RADIUS};
use egui::{Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use property::{Span, TonesKnob};

const HEIGHT: f32 = 20.0;
const BAR_HEIGHT: f32 = 10.0;
const BORDER_WIDTH: f32 = 3.0;
const BORDER_HEIGHT: f32 = 16.0;
/// Сколько отрезков в переходе от чёрного к белому.
const STEPS: u32 = 24;
const MIDDLE_GRAY: f32 = 0.18;
const HINT: &str = "Drag the borders: shadows on the left, highlights on the right. \
                    Double-click to reset";

pub fn tone_strip(
    ui: &mut Ui,
    label: &str,
    borders: [f32; 2],
    knob: &TonesKnob,
    width: f32,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<[f32; 2]> {
    let sense = if availability.is_enabled() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (place, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), sense);
    report_button_accessibility(&response, availability, label);
    let bar = Rect::from_center_size(place.center(), Vec2::new(width - BORDER_WIDTH, BAR_HEIGHT));
    let strip = Strip {
        bar,
        limits: knob.limits(),
    };
    let changed = if response.was_double_clicked() {
        Some(knob.at_rest())
    } else {
        held_border(ui, &response, &strip, borders)
            .map(|(border, stops)| moved(borders, border, stops))
    };
    let shown = changed.unwrap_or(borders);
    let painter = ui.painter_at(place);
    painter.add(Shape::mesh(strip.ramp()));
    // Чёрный конец полоски иначе сливается с панелью.
    let edge = Stroke::new(1.0, config.theme.panel_edge);
    painter.rect_stroke(bar, 0.0, edge, StrokeKind::Outside);
    for stops in shown {
        let size = Vec2::new(BORDER_WIDTH, BORDER_HEIGHT);
        let mark = Rect::from_center_size(Pos2::new(strip.x_of(stops), bar.center().y), size);
        painter.rect_filled(mark, SMALL_RADIUS, config.theme.accent);
    }
    let [shadows, highlights] = shown;
    let hint =
        format!("Shadows end at {shadows:+.1} stops, highlights begin at {highlights:+.1}\n{HINT}");
    ShapeEdit {
        changed: changed.filter(|next| *next != borders),
        response: response.on_hover_text(hint),
    }
}

/// Какую границу ведут и куда. Берётся ближайшая к нажатию.
fn held_border(
    ui: &Ui,
    response: &Response,
    strip: &Strip,
    [shadows, highlights]: [f32; 2],
) -> Option<(Border, f32)> {
    if !response.dragged() {
        return None;
    }
    let pointer = response.interact_pointer_pos()?;
    if response.drag_started() {
        let origin = ui.input(|input| input.pointer.press_origin());
        let pressed = strip.stops_at(origin.unwrap_or(pointer).x);
        // Когда границы сошлись, сторона нажатия решает, которую из них развести.
        let middle = f32::midpoint(shadows, highlights);
        let border = if pressed < middle {
            Border::Shadows
        } else {
            Border::Highlights
        };
        ui.data_mut(|kept| kept.insert_temp(response.id, border));
    }
    let border = ui.data(|kept| kept.get_temp::<Border>(response.id))?;
    Some((border, strip.stops_at(pointer.x)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Border {
    Shadows,
    Highlights,
}

/// Граница толкает соседнюю, а не упирается в неё.
fn moved([shadows, highlights]: [f32; 2], border: Border, stops: f32) -> [f32; 2] {
    match border {
        Border::Shadows => [stops, highlights.max(stops)],
        Border::Highlights => [shadows.min(stops), stops],
    }
}

/// Полоска на экране: слева самая тёмная граница, справа самая светлая.
struct Strip {
    bar: Rect,
    limits: Span,
}

impl Strip {
    fn x_of(&self, stops: f32) -> f32 {
        let share = (stops - self.limits.least) / (self.limits.most - self.limits.least);
        self.bar.left() + share * self.bar.width()
    }

    fn stops_at(&self, x: f32) -> f32 {
        let share = (x - self.bar.left()) / self.bar.width();
        let stops = self.limits.least + share * (self.limits.most - self.limits.least);
        self.limits.clamp(stops)
    }

    /// Серое, каким эта яркость видна на экране.
    fn ramp(&self) -> Mesh {
        let mut mesh = Mesh::default();
        for step in 0..=STEPS {
            let share = step as f32 / STEPS as f32;
            let x = self.bar.left() + share * self.bar.width();
            let light = MIDDLE_GRAY * self.stops_at(x).exp2();
            let signal = light.powf(1.0 / color::SCREEN_GAMMA as f32).min(1.0);
            let gray = Color32::from_gray((signal * 255.0).round() as u8);
            mesh.colored_vertex(Pos2::new(x, self.bar.top()), gray);
            mesh.colored_vertex(Pos2::new(x, self.bar.bottom()), gray);
            if step > 0 {
                let last = step * 2;
                mesh.add_triangle(last - 2, last - 1, last);
                mesh.add_triangle(last - 1, last, last + 1);
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_border_pushes_its_neighbour() {
        assert_eq!(moved([-2.0, 1.0], Border::Shadows, 2.0), [2.0, 2.0]);
        assert_eq!(moved([-2.0, 1.0], Border::Highlights, -3.0), [-3.0, -3.0]);
        assert_eq!(moved([-2.0, 1.0], Border::Highlights, 2.0), [-2.0, 2.0]);
    }
}
