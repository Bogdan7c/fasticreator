//! Как линия громкости выглядит.
use super::VolumeLineView;
use crate::editor::volume_edit::VolumeGrip;
use crate::model::volume_scale::volume_text;
use crate::theme::fonts;
use egui::{Align2, Painter, Pos2, Rangef, Rect, Shape, Stroke, Vec2};

const LINE_WIDTH: f32 = 1.5;
const RIM_WIDTH: f32 = 1.0;
const ACTIVE_LINE_WIDTH: f32 = 2.5;
/// В покое линия не спорит с волной под ней.
const QUIET: f32 = 0.72;
const POINT_RADIUS: f32 = 3.5;
/// Через столько точек экрана проверяется изгиб между ключами.
const SAMPLE_STEP: f32 = 3.0;
/// Выше этого ступенька под указателем не бывает: наклон ловится по частям.
const STEP_HEIGHT: f32 = 6.0;
const LABEL_SIZE: f32 = 9.5;
const LABEL_PADDING: Vec2 = Vec2::new(4.0, 1.0);

/// Участок `active` подсвечен.
pub(super) fn paint_line(painter: &Painter, view: &VolumeLineView<'_>, active: Option<VolumeGrip>) {
    if !view.body.is_positive() || !painter.clip_rect().is_positive() {
        return;
    }
    let theme = &view.ctx.config.theme;
    let whole = curve(painter, view, view.body.x_range());
    let quiet = Stroke::new(LINE_WIDTH, theme.speed_line.gamma_multiply(QUIET));
    // Тёмная кайма отделяет линию от громкой волны того же тона.
    let rim = Stroke::new(LINE_WIDTH + 2.0 * RIM_WIDTH, theme.speed_shade);
    painter.add(Shape::line(whole.clone(), rim));
    painter.add(Shape::line(whole, quiet));
    if let Some(VolumeGrip::Section(section)) = active {
        let (start, end) = view.section_span(section);
        let part = Rangef::new(view.x(start), view.x(end));
        let stroke = Stroke::new(ACTIVE_LINE_WIDTH, theme.accent);
        painter.add(Shape::line(curve(painter, view, part), stroke));
    }
}

/// Точка `active` подсвечена, а рядом с тем, что `in_hand`, стоит число.
pub(super) fn paint_points(
    painter: &Painter,
    view: &VolumeLineView<'_>,
    active: Option<VolumeGrip>,
    in_hand: Option<VolumeGrip>,
) {
    if !view.body.is_positive() || !painter.clip_rect().is_positive() {
        return;
    }
    let theme = &view.ctx.config.theme;
    for (index, key) in view.line.keys().iter().enumerate() {
        let lit = active == Some(VolumeGrip::Point(index));
        let fill = if lit { theme.accent } else { theme.speed_line };
        let outline = Stroke::new(1.0, theme.speed_shade);
        painter.circle(view.center_of(key), POINT_RADIUS, fill, outline);
    }
    if let Some(grip) = in_hand {
        paint_value(painter, view, grip);
    }
}

/// Видимая часть линии. Прямой хватает двух точек, изогнутая идёт частыми отрезками.
fn curve(painter: &Painter, view: &VolumeLineView<'_>, part: Rangef) -> Vec<Pos2> {
    let shown = painter.clip_rect().x_range().intersection(part);
    if shown.span() <= 0.0 {
        return Vec::new();
    }
    let at = |x: f32| Pos2::new(x, view.y(view.line.at(view.local_at(x))));
    let mut points = vec![at(shown.min)];
    if !view.line.keys().is_empty() {
        let mut places = Vec::new();
        let mut x = shown.min + SAMPLE_STEP;
        while x < shown.max {
            places.push(x);
            x += SAMPLE_STEP;
        }
        // Излом остаётся острым, даже когда попал между шагами.
        let bends = view.line.keys().iter().map(|key| view.x(key.at));
        places.extend(bends.filter(|x| shown.contains(*x)));
        places.sort_by(f32::total_cmp);
        points.extend(places.into_iter().map(at));
    }
    points.push(at(shown.max));
    points
}

/// Ступеньки, которыми линия накрыта между `left` и `right`: места по горизонтали и высоты.
pub(super) fn steps(view: &VolumeLineView<'_>, left: f32, right: f32) -> Vec<(Rangef, Rangef)> {
    let level = |x: f32| view.y(view.line.at(view.local_at(x)));
    let mut steps: Vec<(Rangef, Rangef)> = Vec::new();
    let mut x = left;
    while x < right {
        let next = (x + SAMPLE_STEP).min(right);
        let (from, to) = (level(x), level(next));
        let heights = Rangef::new(from.min(to), from.max(to));
        match steps.last_mut() {
            Some((place, tall))
                if tall.max.max(heights.max) - tall.min.min(heights.min) <= STEP_HEIGHT =>
            {
                place.max = next;
                *tall = Rangef::new(tall.min.min(heights.min), tall.max.max(heights.max));
            }
            _ => steps.push((Rangef::new(x, next), heights)),
        }
        x = next;
    }
    steps
}

/// Число у руки: под курсором видно, до скольких децибел дотянули.
fn paint_value(painter: &Painter, view: &VolumeLineView<'_>, grip: VolumeGrip) {
    let theme = &view.ctx.config.theme;
    let pointer = painter.ctx().input(|input| input.pointer.latest_pos());
    let text = format!("{} dB", volume_text(view.volume_of(grip, pointer)));
    let text = painter.layout_no_wrap(text, fonts::digits(LABEL_SIZE), theme.text_primary);
    let size = text.size() + LABEL_PADDING * 2.0;
    let shown = view.body.intersect(painter.clip_rect());
    let x = pointer.map_or(shown.center().x, |pointer| pointer.x);
    let half = size.x / 2.0;
    let x = x.max(shown.left() + half).min(shown.right() - half);
    let level = view.y(view.volume_of(grip, pointer));
    // Число стоит по ту сторону линии, где для него есть место.
    let above = level - size.y / 2.0 - 5.0;
    let y = if above - size.y / 2.0 < shown.top() {
        level + size.y / 2.0 + 5.0
    } else {
        above
    };
    let pill = Rect::from_center_size(Pos2::new(x, y), size);
    painter.rect_filled(pill, size.y / 2.0, theme.window_bg);
    painter.text(
        pill.center(),
        Align2::CENTER_CENTER,
        text.text(),
        fonts::digits(LABEL_SIZE),
        theme.text_primary,
    );
}
