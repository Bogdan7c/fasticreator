//! Правка вырезанного предмета прямо на картинке: кисть и край, который тянут за линию.
use super::{hint, track_canvas::Brush};
use crate::widgets::hand::hand_modifiers;
use crate::{
    model::{
        mask::{FixAction, FixFigure, FixStroke},
        project::PictureSpot,
    },
    state::object_fix::{FixTool, ObjectFixing, Snapping},
};
use egui::{CursorIcon, Event, Mesh, MouseWheelUnit, Pos2, Rect, Response, Shape, Stroke, Ui};

/// С такого расстояния на экране ещё берутся за край.
const GRAB: f32 = 14.0;
/// Плотность мазка: картинка под ним должна быть видна.
const PAINT: f32 = 0.35;
/// Высота полоски, которыми закрашен мазок.
const STRIP: f32 = 2.0;
/// Столько точек прокрутки меняют кисть на один шаг.
const SCROLL_STEP: f32 = 40.0;

const NOT_READY: &str = "Wait until this frame is cut out";
const BRUSH_HINT: &str = "Paint over the picture · scroll changes the brush";
const OUTLINE_HINT: &str =
    "Drag the outline, it finds the real edge · Alt keeps it exactly where you put it";

pub(super) fn show(
    ui: &Ui,
    response: &Response,
    brush: &Brush<'_>,
    stage: Rect,
    fixing: &mut ObjectFixing,
    tool: FixTool,
) {
    let Some(spot) = fixing.scene.spot.clone() else {
        fixing.drop_unfinished();
        return;
    };
    let easel = Easel {
        brush,
        spot,
        reach: fixing.scene.reach,
    };
    for stroke in &fixing.pending {
        easel.stroke(stroke.action, &stroke.points, width_of(stroke, easel.reach));
    }
    if fixing.scene.outline.is_empty() {
        fixing.drop_unfinished();
        hint::paint(&brush.painter, stage, NOT_READY, brush.config);
        return;
    }
    resize_brush(ui, response, fixing);
    match tool.action() {
        Some(action) => paint(ui, response, &easel, fixing, action),
        None => pull(ui, response, &easel, fixing),
    }
    let text = match tool.action() {
        Some(_) => BRUSH_HINT,
        None => OUTLINE_HINT,
    };
    // Подсказка не должна закрывать место, где уже работают.
    if fixing.path().is_empty() && fixing.pull().is_none() {
        hint::paint(&brush.painter, stage, text, brush.config);
    }
}

/// Полуширина, которой нарисовать готовый мазок. У потянутого края её нет: он закрашен целиком.
const fn width_of(stroke: &FixStroke, usual: f32) -> Option<f32> {
    match stroke.figure {
        FixFigure::Brush { reach } => Some(reach.min(usual.max(reach))),
        FixFigure::Pulled { .. } => None,
    }
}

fn paint(
    ui: &Ui,
    response: &Response,
    easel: &Easel<'_>,
    fixing: &mut ObjectFixing,
    action: FixAction,
) {
    let is_pressed = ui.input(|input| input.pointer.primary_pressed());
    let is_down = ui.input(|input| input.pointer.primary_down());
    let is_ours = response.is_pointer_button_down_on() || response.clicked();
    let pointer = response.interact_pointer_pos();
    // Нажать и отпустить могли между двумя кадрами окна: одного касания достаточно для мазка.
    if let Some(at) = pointer.filter(|_| is_ours && (is_pressed || !fixing.path().is_empty())) {
        fixing.draw(easel.share_of(at));
    }
    easel.stroke(action, fixing.path(), Some(easel.reach));
    if !is_down && !fixing.path().is_empty() {
        fixing.finish(Snapping::On);
    }
    if let Some(at) = response.hover_pos().or(pointer) {
        ui.set_cursor_icon(CursorIcon::None);
        easel.circle(at);
    }
}

fn pull(ui: &Ui, response: &Response, easel: &Easel<'_>, fixing: &mut ObjectFixing) {
    let is_pressed = ui.input(|input| input.pointer.primary_pressed());
    let is_down = ui.input(|input| input.pointer.primary_down());
    let reach = GRAB / easel.pixels_per_height().max(f32::EPSILON);
    let pointer = response.interact_pointer_pos();
    if let Some(at) = pointer.filter(|_| response.is_pointer_button_down_on()) {
        let at = easel.share_of(at);
        if is_pressed && fixing.pull().is_none() {
            fixing.grab(at, reach);
        }
        fixing.pull_to(at);
    }
    for ring in &fixing.scene.outline {
        easel.ring(ring, fixing.pull().is_some());
    }
    if let Some(pull) = fixing.pull() {
        easel.ring(pull.line(), false);
        ui.set_cursor_icon(CursorIcon::Grabbing);
        if !is_down {
            let is_exact = ui.input(hand_modifiers).alt;
            fixing.finish(if is_exact {
                Snapping::Off
            } else {
                Snapping::On
            });
        }
    } else if let Some(at) = response.hover_pos()
        && let Some(near) = easel.nearest(&fixing.scene.outline, at)
    {
        ui.set_cursor_icon(CursorIcon::Grab);
        easel.brush.handle(near);
    }
}

/// Прокрутка меняет кисть, пока рука над кадром.
fn resize_brush(ui: &Ui, response: &Response, fixing: &mut ObjectFixing) {
    if !response.hovered() {
        return;
    }
    let steps = ui.input(|input| {
        let notches = input.events.iter().filter_map(|event| match event {
            Event::MouseWheel { unit, delta, .. } => Some(match unit {
                MouseWheelUnit::Point => delta.y / SCROLL_STEP,
                MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
            }),
            _ => None,
        });
        notches.sum::<f32>()
    });
    fixing.resize(steps);
}

/// Какие отрезки строки `y` накрывает мазок: по одному от каждого колена, соседние слиты.
fn covered(path: &[Pos2], reach: f32, y: f32) -> Vec<[f32; 2]> {
    let ends = path.windows(2).map(|pair| [pair[0], pair[1]]);
    let tap = path.first().filter(|_| path.len() == 1);
    let mut spans: Vec<[f32; 2]> = ends
        .chain(tap.map(|at| [*at, *at]))
        .filter_map(|[from, to]| {
            // Места вдоль колена стоят чаще, чем его полуширина: отрезок строки выходит сплошным.
            let steps = (from.distance(to) / (reach * 0.25).max(0.5))
                .ceil()
                .max(1.0) as u32;
            let places = (0..=steps).map(|step| from.lerp(to, step as f32 / steps as f32));
            places
                .filter_map(|at| {
                    let half = (reach * reach - (at.y - y).powi(2)).max(0.0).sqrt();
                    (half > 0.0).then_some([at.x - half, at.x + half])
                })
                .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
        })
        .collect();
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut merged: Vec<[f32; 2]> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span[0] <= last[1] => last[1] = last[1].max(span[1]),
            _ => merged.push(span),
        }
    }
    merged
}

/// Кадр файла на экране.
struct Easel<'a> {
    brush: &'a Brush<'a>,
    spot: PictureSpot,
    /// Половина ширины кисти в долях высоты кадра файла.
    reach: f32,
}

impl Easel<'_> {
    fn share_of(&self, at: Pos2) -> [f32; 2] {
        self.spot.share_near(self.brush.in_project(at))
    }

    fn on_screen(&self, at: [f32; 2]) -> Pos2 {
        self.brush.on_screen(self.spot.place_of(at))
    }

    /// Сколько точек экрана в высоте кадра файла, посередине картинки.
    fn pixels_per_height(&self) -> f32 {
        let [middle, below] = [0.5, 0.6].map(|y| self.on_screen([0.5, y]));
        middle.distance(below) * 10.0
    }

    /// Мазок шириной в две `reach`, а без неё — закрашенное место.
    fn stroke(&self, action: FixAction, points: &[[f32; 2]], reach: Option<f32>) {
        let theme = &self.brush.config.theme;
        let color = match action {
            FixAction::Add => theme.accent,
            FixAction::Remove => theme.stage_bg,
            FixAction::Hair => theme.overlay_text,
        };
        let color = color.gamma_multiply(PAINT);
        let path: Vec<Pos2> = points.iter().map(|at| self.on_screen(*at)).collect();
        if path.is_empty() {
            return;
        }
        let Some(reach) = reach.map(|reach| reach * self.pixels_per_height()) else {
            // Место между двумя линиями невыпуклое, поэтому красим его линией: оно узкое.
            let line = Stroke::new(3.0, color);
            self.brush.painter.add(Shape::closed_line(path, line));
            return;
        };
        // Полупрозрачная толстая линия темнела бы там, где находит сама на себя, поэтому красим полосками.
        let around = Rect::from_points(&path).expand(reach);
        let mut mesh = Mesh::default();
        let rows = (around.height() / STRIP).ceil() as u32;
        for row in 0..rows {
            let top = around.top() + row as f32 * STRIP;
            for [left, right] in covered(&path, reach, top + STRIP / 2.0) {
                let strip = Rect::from_x_y_ranges(left..=right, top..=top + STRIP);
                mesh.add_colored_rect(strip, color);
            }
        }
        self.brush.painter.add(mesh);
    }

    fn circle(&self, at: Pos2) {
        let theme = &self.brush.config.theme;
        let radius = self.reach * self.pixels_per_height();
        let shade = Stroke::new(3.0, theme.stage_bg.gamma_multiply(PAINT));
        let line = Stroke::new(1.0, theme.overlay_text);
        for stroke in [shade, line] {
            self.brush.painter.circle_stroke(at, radius, stroke);
        }
    }

    fn ring(&self, ring: &[[f32; 2]], is_old: bool) {
        let mut path: Vec<Pos2> = ring.iter().map(|at| self.on_screen(*at)).collect();
        path.extend(path.first().copied());
        if is_old {
            for pair in path.windows(2) {
                self.brush.faint(pair[0], pair[1]);
            }
        } else {
            self.brush.contour(path);
        }
    }

    /// Ближайшее место края, за которое отсюда можно взяться.
    fn nearest(&self, rings: &[Vec<[f32; 2]>], at: Pos2) -> Option<Pos2> {
        let points = rings.iter().flatten().map(|point| self.on_screen(*point));
        let near = points.min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))?;
        (near.distance(at) <= GRAB).then_some(near)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_covers_every_row_once() {
        let at = |x: f32, y: f32| Pos2::new(x, y);
        let tap = covered(&[at(50.0, 50.0)], 10.0, 50.0);
        assert_eq!(tap, [[40.0, 60.0]]);
        assert!(covered(&[at(50.0, 50.0)], 10.0, 61.0).is_empty());
        // Галочка: внизу колена слиты, наверху между ними пусто.
        let check = [at(0.0, 0.0), at(50.0, 100.0), at(100.0, 0.0)];
        assert_eq!(covered(&check, 10.0, 95.0).len(), 1);
        let top = covered(&check, 10.0, 5.0);
        assert_eq!(top.len(), 2);
        assert!(top[0][1] < top[1][0]);
    }
}
