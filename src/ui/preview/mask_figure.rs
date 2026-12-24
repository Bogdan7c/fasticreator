//! Геометрия маски на экране: где её ручки, что под указателем и что меняет перетаскивание.
//!
//! Плоскостей три: фигура (середина в нуле, поворот снят) → плоскость маски, где записано её
//! место → экран. Здесь нет ни рисования, ни ввода.
use super::canvas::ViewportTransform;
use crate::{
    editor::mask_edit::MaskChange,
    model::mask::{ContourPoint, MaskLook, MaskParameter, MaskPlane, MaskShape, MaskVector},
    state::{
        canvas::ProjectPoint,
        mask_tool::{BendEnd, MaskGesture, MaskGrip},
    },
};
use egui::{Pos2, Rect};

/// Насколько далеко от ручки её ещё можно схватить.
const GRIP_RADIUS: f32 = 8.0;
/// Ширина полосы вокруг контура и линии, которая ловит указатель.
const EDGE_RADIUS: f32 = 6.0;
/// Экранные отступы ручек, стоящих вне фигуры.
const ROTATE_OFFSET: f32 = 26.0;
const FEATHER_OFFSET: f32 = 18.0;
const SCALE_OFFSET: f32 = 12.0;
/// Плечо поворота линии: у неё нет ни верха, ни углов.
const LINE_ARM: f32 = 90.0;
/// Половина длины нарисованной линии: заведомо за краем любого окна.
const LINE_REACH: f32 = 10_000.0;
/// Отрезков на одну сторону контура и на весь эллипс.
const SIDE_STEPS: usize = 24;
const ELLIPSE_STEPS: usize = 96;
/// Шаг поворота с зажатым Shift.
const STRICT_ANGLE: f32 = 15.0;

/// Свободное движение или строгое (Shift): размер пропорционально, поворот по 15°.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DragRule {
    Free,
    Strict,
}

/// Что делать со второй ручкой точки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BendRule {
    /// Остаётся напротив, если напротив и была: изгиб не ломается.
    Smooth,
    /// Alt: вторая ручка не двигается.
    Break,
}

/// Точка контура под указателем: её ещё нет.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SidePlace {
    pub side: usize,
    pub share: f32,
    pub at: Pos2,
}

/// Что находится под указателем.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum MaskHit {
    Grip(MaskGrip),
    NewPoint(SidePlace),
}

pub(super) struct MaskFigure<'a> {
    pub look: &'a MaskLook,
    pub plane: MaskPlane,
    pub viewport: ViewportTransform,
    /// Видимая часть просмотра: внешние ручки не выходят за неё.
    pub stage: Rect,
}

/// Рамка фигуры в её собственных координатах.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: MaskVector,
    max: MaskVector,
}

pub(super) fn to_screen(viewport: ViewportTransform, plane: MaskPlane, place: MaskVector) -> Pos2 {
    let MaskVector { x, y } = plane.to_frame(place);
    viewport.project_to_viewport(ProjectPoint { x, y })
}

pub(super) fn from_screen(viewport: ViewportTransform, plane: MaskPlane, at: Pos2) -> MaskVector {
    let ProjectPoint { x, y } = viewport.viewport_to_project(at);
    plane.place_on(MaskVector::new(x, y))
}

impl MaskFigure<'_> {
    fn value(&self, parameter: MaskParameter) -> f32 {
        self.look.values.get(parameter)
    }

    /// Точка фигуры на экране.
    fn show(&self, local: MaskVector) -> Pos2 {
        to_screen(self.viewport, self.plane, from_local(self.look, local))
    }

    /// Точка контура вместе с ручками изгиба, с учётом размера контура.
    fn contour_points(&self) -> impl ExactSizeIterator<Item = ContourPoint> {
        let scale = self.value(MaskParameter::Scale) / 100.0;
        let grown = move |place: MaskVector| MaskVector::new(place.x * scale, place.y * scale);
        let points = self.look.contour.points().iter();
        points.map(move |point| ContourPoint {
            position: grown(point.position),
            handle_in: grown(point.handle_in),
            handle_out: grown(point.handle_out),
        })
    }

    fn bounds(&self) -> Bounds {
        let half = match self.look.shape {
            MaskShape::Ellipse | MaskShape::Rectangle => MaskVector::new(
                self.value(MaskParameter::Width) / 2.0,
                self.value(MaskParameter::Height) / 2.0,
            ),
            // У маски по цвету и у предмета своего места нет: в просмотре их правят иначе.
            MaskShape::Line | MaskShape::Color | MaskShape::Object => MaskVector::ZERO,
            MaskShape::Contour => {
                let start = Bounds {
                    min: MaskVector::new(f32::MAX, f32::MAX),
                    max: MaskVector::new(f32::MIN, f32::MIN),
                };
                return self.contour_points().fold(start, |edge, point| {
                    let MaskVector { x, y } = point.position;
                    Bounds {
                        min: MaskVector::new(edge.min.x.min(x), edge.min.y.min(y)),
                        max: MaskVector::new(edge.max.x.max(x), edge.max.y.max(y)),
                    }
                });
            }
        };
        Bounds {
            min: MaskVector::ZERO.minus(half),
            max: half,
        }
    }

    /// Место на `gap` экранных точек дальше `edge` в сторону `direction`.
    fn beyond(&self, edge: MaskVector, direction: MaskVector, gap: f32) -> Pos2 {
        let (start, next) = (self.show(edge), self.show(edge.plus(direction)));
        let step = next - start;
        self.within_stage(start + step.normalized() * gap)
    }

    fn within_stage(&self, place: Pos2) -> Pos2 {
        // Прижатая к краю окна ручка доступна, даже когда фигура больше кадра.
        let safe = self.stage.shrink(GRIP_RADIUS);
        if safe.is_positive() {
            place.clamp(safe.min, safe.max)
        } else {
            place
        }
    }

    /// Ручки в порядке важности: первая под указателем и берётся.
    pub fn handles(&self) -> Vec<(MaskGrip, Pos2)> {
        let mut handles = Vec::new();
        let edge = self.bounds();
        let middle = |from: f32, to: f32| (from + to) / 2.0;
        let (center_x, up, down) = (
            middle(edge.min.x, edge.max.x),
            MaskVector::new(0.0, -1.0),
            MaskVector::new(0.0, 1.0),
        );
        match self.look.shape {
            MaskShape::Contour => {
                for (index, point) in self.contour_points().enumerate() {
                    for (end, handle) in [
                        (BendEnd::In, point.handle_in),
                        (BendEnd::Out, point.handle_out),
                    ] {
                        if handle != MaskVector::ZERO {
                            let grip = MaskGrip::Bend { point: index, end };
                            handles.push((grip, self.show(point.position.plus(handle))));
                        }
                    }
                    handles.push((MaskGrip::Point(index), self.show(point.position)));
                }
                handles.push((MaskGrip::Scale, self.within_stage(self.contour_box()[2])));
            }
            MaskShape::Ellipse | MaskShape::Rectangle => {
                for (horizontal, vertical) in [
                    (-1, -1),
                    (1, -1),
                    (1, 1),
                    (-1, 1),
                    (0, -1),
                    (1, 0),
                    (0, 1),
                    (-1, 0),
                ] {
                    let place = MaskVector::new(
                        edge.max.x * f32::from(horizontal),
                        edge.max.y * f32::from(vertical),
                    );
                    let grip = MaskGrip::Side {
                        horizontal,
                        vertical,
                    };
                    handles.push((grip, self.show(place)));
                }
            }
            MaskShape::Line => {}
            MaskShape::Color | MaskShape::Object => return handles,
        }
        let rotate = if self.look.shape == MaskShape::Line {
            self.beyond(MaskVector::ZERO, MaskVector::new(1.0, 0.0), LINE_ARM)
        } else {
            let top = MaskVector::new(center_x, edge.min.y - self.soft_reach());
            self.beyond(top, up, ROTATE_OFFSET)
        };
        handles.push((MaskGrip::Rotate, rotate));
        // Ручка мягкости стоит на дальнем краю размытия и уезжает вместе с ним.
        let soft_edge = MaskVector::new(center_x, edge.max.y + self.soft_reach());
        handles.push((
            MaskGrip::Feather,
            self.beyond(soft_edge, down, FEATHER_OFFSET),
        ));
        handles
    }

    /// Рамка вокруг контура с отступом от точек: за её угол контур тянут целиком.
    /// Углы идут по кругу от левого верхнего.
    fn contour_box(&self) -> [Pos2; 4] {
        let Bounds { min, max } = self.bounds();
        let start = self.show(MaskVector::ZERO);
        // Отступ задан на экране, а рамка — в координатах фигуры.
        let gap = |x, y| SCALE_OFFSET / (self.show(MaskVector::new(x, y)) - start).length();
        let (across, along) = (gap(1.0, 0.0), gap(0.0, 1.0));
        let (left, right) = (min.x - across, max.x + across);
        let (top, bottom) = (min.y - along, max.y + along);
        [(left, top), (right, top), (right, bottom), (left, bottom)]
            .map(|(x, y)| self.show(MaskVector::new(x, y)))
    }

    /// Рамка вокруг контура; у остальных фигур её заменяет сама обводка.
    pub fn frame(&self) -> Option<[Pos2; 4]> {
        (self.look.shape == MaskShape::Contour).then(|| self.contour_box())
    }

    /// Плечо от фигуры к ручке поворота.
    pub fn rotation_arm(&self) -> [Pos2; 2] {
        let edge = self.bounds();
        let start = MaskVector::new((edge.min.x + edge.max.x) / 2.0, edge.min.y);
        let mut handles = self.handles().into_iter();
        let end = handles.find(|(grip, _)| *grip == MaskGrip::Rotate);
        let start = self.show(start);
        [start, end.map_or(start, |(_, place)| place)]
    }

    /// Насколько мягкий край выходит за нарисованную фигуру.
    fn soft_reach(&self) -> f32 {
        let reach = self.value(MaskParameter::Expansion) + self.value(MaskParameter::Feather) / 2.0;
        reach.max(0.0)
    }

    /// Обводка фигуры ломаной; у линии — её концы.
    pub fn outline(&self) -> Vec<Pos2> {
        self.outline_grown(0.0)
    }

    /// Где мягкий край кончается. `None` — край резкий и второй обводки нет.
    pub fn soft_outline(&self) -> Option<Vec<Pos2>> {
        // У контура нет точной второй обводки: ширину края показывает только его ручка.
        let reach = self.soft_reach();
        (reach > 0.0 && self.look.shape != MaskShape::Contour).then(|| self.outline_grown(reach))
    }

    fn outline_grown(&self, by: f32) -> Vec<Pos2> {
        let half = self.bounds().max;
        let (width, height) = (half.x + by, half.y + by);
        match self.look.shape {
            MaskShape::Line => [-LINE_REACH, LINE_REACH]
                .map(|x| self.show(MaskVector::new(x, by)))
                .to_vec(),
            MaskShape::Ellipse => (0..ELLIPSE_STEPS)
                .map(|step| {
                    let angle = std::f32::consts::TAU * step as f32 / ELLIPSE_STEPS as f32;
                    self.show(MaskVector::new(width * angle.cos(), height * angle.sin()))
                })
                .collect(),
            MaskShape::Rectangle => self.rounded_rectangle(half, by),
            MaskShape::Color | MaskShape::Object => Vec::new(),
            MaskShape::Contour => {
                let sides = 0..self.look.contour.points().len();
                sides.flat_map(|side| self.side_places(side)).collect()
            }
        }
    }

    /// Скругление — та же доля короткой стороны, что и в движке.
    fn rounded_rectangle(&self, half: MaskVector, by: f32) -> Vec<Pos2> {
        let share = self.value(MaskParameter::Roundness) / 100.0;
        let radius = half.x.min(half.y) * share;
        let steps = if radius + by > 0.0 { SIDE_STEPS / 2 } else { 0 };
        let quarter = std::f32::consts::FRAC_PI_2;
        let corners = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
        let mut places = Vec::new();
        for (index, (x, y)) in corners.into_iter().enumerate() {
            let center = MaskVector::new(x * (half.x - radius), y * (half.y - radius));
            for step in 0..=steps {
                let turn = step as f32 / steps.max(1) as f32;
                let angle = quarter * (index as f32 + turn);
                let arm = MaskVector::new(angle.cos(), angle.sin());
                let reach = radius + by;
                places.push(self.show(center.plus(MaskVector::new(arm.x * reach, arm.y * reach))));
            }
        }
        places
    }

    /// Сторона контура ломаной, без последней точки: с неё начинается следующая сторона.
    fn side_places(&self, side: usize) -> impl Iterator<Item = Pos2> {
        let scale = self.value(MaskParameter::Scale) / 100.0;
        let shares = (0..SIDE_STEPS).map(|step| step as f32 / SIDE_STEPS as f32);
        shares.filter_map(move |share| {
            let place = self.look.contour.point_on_side(side, share)?;
            Some(self.show(MaskVector::new(place.x * scale, place.y * scale)))
        })
    }

    pub fn hit(&self, pointer: Pos2) -> Option<MaskHit> {
        let handles = self.handles();
        let near = handles
            .iter()
            .filter(|(_, place)| place.distance(pointer) <= GRIP_RADIUS);
        // Из ручек в одной куче берётся ближняя, при равенстве — более важная.
        let nearest =
            near.min_by(|(_, a), (_, b)| a.distance(pointer).total_cmp(&b.distance(pointer)));
        if let Some((grip, _)) = nearest {
            return Some(MaskHit::Grip(*grip));
        }
        let outline = self.outline();
        match self.look.shape {
            MaskShape::Contour => {
                if let Some(place) = self.nearest_side(&outline, pointer) {
                    return Some(MaskHit::NewPoint(place));
                }
                contains(&outline, pointer).then_some(MaskHit::Grip(MaskGrip::Body))
            }
            MaskShape::Color | MaskShape::Object => None,
            MaskShape::Line => {
                let near = distance_to_segment(pointer, outline[0], outline[1]).0 <= EDGE_RADIUS;
                near.then_some(MaskHit::Grip(MaskGrip::Body))
            }
            MaskShape::Ellipse | MaskShape::Rectangle => {
                contains(&outline, pointer).then_some(MaskHit::Grip(MaskGrip::Body))
            }
        }
    }

    fn nearest_side(&self, outline: &[Pos2], pointer: Pos2) -> Option<SidePlace> {
        let next = outline.iter().cycle().skip(1);
        let pieces = outline.iter().zip(next).enumerate();
        let (distance, index, along) = pieces
            .map(|(index, (from, to))| {
                let (distance, along) = distance_to_segment(pointer, *from, *to);
                (distance, index, along)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        (distance <= EDGE_RADIUS).then(|| {
            let from = outline[index];
            let to = outline[(index + 1) % outline.len()];
            SidePlace {
                side: index / SIDE_STEPS,
                share: ((index % SIDE_STEPS) as f32 + along) / SIDE_STEPS as f32,
                at: from.lerp(to, along),
            }
        })
    }

    pub fn center(&self) -> Pos2 {
        self.show(MaskVector::ZERO)
    }

    /// Ручка точки на экране и сама точка: между ними рисуется плечо.
    pub fn bend_arms(&self) -> Vec<[Pos2; 2]> {
        let arms = self.contour_points().flat_map(|point| {
            [point.handle_in, point.handle_out]
                .into_iter()
                .filter(|handle| *handle != MaskVector::ZERO)
                .map(move |handle| (point.position, point.position.plus(handle)))
        });
        arms.map(|(from, to)| [self.show(from), self.show(to)])
            .collect()
    }

    pub fn pointer_on_plane(&self, at: Pos2) -> MaskVector {
        from_screen(self.viewport, self.plane, at)
    }

    /// Видна половина, где точка фигуры лежит выше линии: туда смотрит стрелка.
    pub fn line_arrow(&self) -> Option<[Pos2; 2]> {
        if self.look.shape != MaskShape::Line {
            return None;
        }
        let kept = if self.look.settings.inverted {
            1.0
        } else {
            -1.0
        };
        let direction = MaskVector::new(0.0, kept);
        Some([
            self.center(),
            self.beyond(MaskVector::ZERO, direction, ROTATE_OFFSET),
        ])
    }
}

fn from_local(look: &MaskLook, local: MaskVector) -> MaskVector {
    let (sin, cos) = angle(look).sin_cos();
    let turned = MaskVector::new(cos * local.x - sin * local.y, sin * local.x + cos * local.y);
    turned.plus(center(look))
}

fn to_local(look: &MaskLook, place: MaskVector) -> MaskVector {
    let (sin, cos) = angle(look).sin_cos();
    let MaskVector { x, y } = place.minus(center(look));
    MaskVector::new(cos * x + sin * y, cos * y - sin * x)
}

fn angle(look: &MaskLook) -> f32 {
    look.values.get(MaskParameter::Rotation).to_radians()
}

fn center(look: &MaskLook) -> MaskVector {
    MaskVector::new(
        look.values.get(MaskParameter::PositionX),
        look.values.get(MaskParameter::PositionY),
    )
}

/// Что должно стать с маской, когда указатель дошёл до `pointer` в плоскости маски.
pub(super) fn dragged(
    gesture: &MaskGesture,
    pointer: MaskVector,
    rule: DragRule,
    bend_rule: BendRule,
) -> MaskChange {
    let look = &gesture.start;
    let value = |parameter| look.values.get(parameter);
    let (from, to) = (
        to_local(look, gesture.start_pointer),
        to_local(look, pointer),
    );
    let moved = to.minus(from);
    match gesture.grip {
        MaskGrip::Body => {
            let place = center(look).plus(pointer.minus(gesture.start_pointer));
            MaskChange {
                values: vec![
                    (MaskParameter::PositionX, place.x),
                    (MaskParameter::PositionY, place.y),
                ],
                contour: None,
            }
        }
        MaskGrip::Side {
            horizontal,
            vertical,
        } => {
            // Середина стоит на месте, поэтому сторона уносит с собой и противоположную.
            let grown = |size: f32, sign: i8, by: f32| (size + 2.0 * f32::from(sign) * by).max(1.0);
            let (width, height) = (value(MaskParameter::Width), value(MaskParameter::Height));
            let mut size = (
                grown(width, horizontal, moved.x),
                grown(height, vertical, moved.y),
            );
            if rule == DragRule::Strict {
                let (across, along) = (size.0 / width, size.1 / height);
                let factor = match (horizontal, vertical) {
                    (_, 0) => across,
                    (0, _) => along,
                    _ => across.max(along),
                };
                size = (width * factor, height * factor);
            }
            MaskChange {
                values: vec![
                    (MaskParameter::Width, size.0),
                    (MaskParameter::Height, size.1),
                ],
                contour: None,
            }
        }
        MaskGrip::Rotate => {
            let turn = (to.y.atan2(to.x) - from.y.atan2(from.x)).to_degrees();
            // Короткой дорогой: переход через ±180° не прокручивает маску лишний раз.
            let turn = (turn + 180.0).rem_euclid(360.0) - 180.0;
            let mut angle = value(MaskParameter::Rotation) + turn;
            if rule == DragRule::Strict {
                angle = (angle / STRICT_ANGLE).round() * STRICT_ANGLE;
            }
            MaskChange::value(MaskParameter::Rotation, angle)
        }
        MaskGrip::Scale => {
            let factor = to.length() / from.length().max(f32::EPSILON);
            MaskChange::value(MaskParameter::Scale, value(MaskParameter::Scale) * factor)
        }
        // Край размывается поровну в обе стороны, ручка стоит на внешней.
        MaskGrip::Feather => {
            let feather = value(MaskParameter::Feather) + 2.0 * moved.y;
            MaskChange::value(MaskParameter::Feather, feather.max(0.0))
        }
        MaskGrip::Point(index) => changed_point(look, index, |point| {
            point.position = point.position.plus(unscaled(look, moved));
        }),
        MaskGrip::Bend { point: index, end } => changed_point(look, index, |point| {
            let handle = unscaled(look, to).minus(point.position);
            let opposite = MaskVector::ZERO.minus(handle);
            let was_smooth =
                point.handle_in.plus(point.handle_out).length() <= 0.01 * point.handle_out.length();
            let keeps_smooth = was_smooth && bend_rule == BendRule::Smooth;
            let (moved, other) = match end {
                BendEnd::In => (&mut point.handle_in, &mut point.handle_out),
                BendEnd::Out => (&mut point.handle_out, &mut point.handle_in),
            };
            *moved = handle;
            if keeps_smooth {
                *other = opposite;
            }
        }),
    }
}

/// Место на фигуре → место в записи контура, где его размер ещё не применён.
fn unscaled(look: &MaskLook, place: MaskVector) -> MaskVector {
    let scale = look.values.get(MaskParameter::Scale) / 100.0;
    MaskVector::new(place.x / scale, place.y / scale)
}

fn changed_point(
    look: &MaskLook,
    index: usize,
    change: impl FnOnce(&mut ContourPoint),
) -> MaskChange {
    let contour = look.contour.points().get(index).and_then(|point| {
        let mut point = *point;
        change(&mut point);
        look.contour.with_changed_point(index, point)
    });
    MaskChange {
        values: Vec::new(),
        contour,
    }
}

/// Делает угол плавным и наоборот. Плавная точка выгнута вдоль линии между соседями.
pub(super) fn toggled_corner(look: &MaskLook, index: usize) -> MaskChange {
    let points = look.contour.points();
    let count = points.len();
    if index >= count {
        return MaskChange::default();
    }
    let neighbour = |step: usize| points[(index + step) % count].position;
    let along = neighbour(1).minus(neighbour(count - 1));
    changed_point(look, index, |point| {
        if point.is_corner() {
            // Шестая часть: столько даёт сглаженная кривая через три точки.
            point.handle_out = MaskVector::new(along.x / 6.0, along.y / 6.0);
            point.handle_in = MaskVector::ZERO.minus(point.handle_out);
        } else {
            *point = ContourPoint::corner(point.position);
        }
    })
}

/// Расстояние до отрезка и доля пути по нему до ближайшего места.
fn distance_to_segment(point: Pos2, from: Pos2, to: Pos2) -> (f32, f32) {
    let along = to - from;
    let length = along.length_sq();
    let share = if length <= f32::EPSILON {
        0.0
    } else {
        ((point - from).dot(along) / length).clamp(0.0, 1.0)
    };
    (point.distance(from + along * share), share)
}

fn contains(outline: &[Pos2], point: Pos2) -> bool {
    let next = outline.iter().cycle().skip(1);
    let crossings = outline.iter().zip(next).filter(|(from, to)| {
        (from.y > point.y) != (to.y > point.y)
            && point.x < from.x + (to.x - from.x) * (point.y - from.y) / (to.y - from.y)
    });
    crossings.count() % 2 == 1
}

#[cfg(test)]
#[path = "mask_figure_tests.rs"]
mod tests;
