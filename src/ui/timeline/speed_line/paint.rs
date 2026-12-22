//! Как линия скорости выглядит.
use super::{SpeedLineView, speed_label};
use crate::editor::speed_edit::{RampSide, SpeedGrip};
use crate::model::{project::Speed, time::Time};
use crate::theme::fonts;
use crate::widgets::diamond::{DiamondFill, paint_diamond};
use egui::{Align2, Color32, Mesh, Painter, Pos2, Rangef, Rect, Shape, Stroke, Vec2};

const LINE_WIDTH: f32 = 1.5;
const ACTIVE_LINE_WIDTH: f32 = 2.5;
/// Насколько видно, где клип медленнее или быстрее обычного.
const TINT: f32 = 0.34;
const RAMP_GRIP: Vec2 = Vec2::new(4.0, 11.0);
const LABEL_PADDING: Vec2 = Vec2::new(4.0, 1.0);
const LABEL_SIZE: f32 = 9.5;
/// Столько свободной линии остаётся по бокам числа.
const LABEL_SIDES: f32 = 10.0;

pub(super) fn paint(painter: &Painter, line: &SpeedLineView<'_>, active: Option<SpeedGrip>) {
    if !line.body.is_positive() || !painter.clip_rect().is_positive() {
        return;
    }
    let theme = &line.ctx.config.theme;
    painter.rect_filled(line.body, 0.0, theme.speed_shade);
    let normal = line.y(1.0);
    painter.hline(
        line.body.x_range(),
        normal,
        Stroke::new(1.0, theme.speed_line.gamma_multiply(0.25)),
    );
    paint_curve(painter, line, normal);
    let color = |grip: SpeedGrip, usual: Color32| {
        if active == Some(grip) {
            theme.accent
        } else {
            usual
        }
    };
    for section in 0..=line.curve().points().len() {
        let grip = SpeedGrip::Section(section);
        if active == Some(grip) {
            let stroke = Stroke::new(ACTIVE_LINE_WIDTH, theme.accent);
            painter.hline(line.section_x(section), line.level(section), stroke);
        }
        paint_label(painter, line, section, color(grip, theme.clip_label));
    }
    for grip in line.grips() {
        match grip {
            SpeedGrip::Section(_) => {}
            SpeedGrip::Ramp(point, side) => {
                paint_ramp_grip(painter, line, (point, side), color(grip, theme.speed_line));
            }
            SpeedGrip::Point(point) => {
                let fill = color(grip, theme.speed_line);
                paint_diamond(painter, line.center_of(point), fill, DiamondFill::Solid);
            }
        }
    }
}

/// Сама линия и заливка между ней и обычной скоростью.
fn paint_curve(painter: &Painter, line: &SpeedLineView<'_>, normal: f32) {
    let theme = &line.ctx.config.theme;
    let shown = line.body.x_range();
    let start = line.clip.start().ticks();
    let stretches = line.clip.stretches();
    let x_of = |offset: Time| {
        let at = Time::from_ticks(start.saturating_add(offset.ticks()));
        let x = line.ctx.frame.screen_x(line.ctx.view, at);
        x.clamp(shown.min, shown.max)
    };
    let mut tint = Mesh::default();
    let mut points = Vec::with_capacity(stretches.len() * 2);
    for (index, stretch) in stretches.iter().enumerate() {
        // Крайние отрезки продолжаются за края клипа.
        let left = if index == 0 {
            shown.min
        } else {
            x_of(stretch.offset)
        };
        let right = stretches
            .get(index + 1)
            .map_or(shown.max, |next| x_of(next.offset));
        if right <= left {
            continue;
        }
        let speed = stretch.speed.abs();
        let level = line.y(speed);
        points.extend([Pos2::new(left, level), Pos2::new(right, level)]);
        if level != normal {
            let color = if speed < Speed::NORMAL.ratio().as_f64() {
                theme.accent
            } else {
                theme.speed_line
            };
            let area = Rect::from_x_y_ranges(
                left..=right,
                Rangef::new(level.min(normal), level.max(normal)),
            );
            tint.add_colored_rect(area, color.gamma_multiply(TINT));
        }
    }
    painter.add(tint);
    painter.add(Shape::line(
        points,
        Stroke::new(LINE_WIDTH, theme.speed_line),
    ));
}

/// Число стоит посреди видимой части участка: у длинного клипа оно не уезжает за край.
fn paint_label(painter: &Painter, line: &SpeedLineView<'_>, section: usize, color: Color32) {
    let theme = &line.ctx.config.theme;
    let place = line.section_x(section);
    let shown = painter.clip_rect().x_range();
    let (left, right) = (place.min.max(shown.min), place.max.min(shown.max));
    let Some(speed) = line.curve().section_speed(section) else {
        return;
    };
    let text = painter.layout_no_wrap(speed_label(speed), fonts::digits(LABEL_SIZE), color);
    let size = text.size() + LABEL_PADDING * 2.0;
    if right - left < size.x + LABEL_SIDES {
        return;
    }
    // Подпись целиком остаётся внутри клипа, даже когда линия у самого края.
    let half = size.y / 2.0;
    let level = line.level(section);
    let level = level
        .min(line.body.bottom() - half)
        .max(line.body.top() + half);
    let pill = Rect::from_center_size(Pos2::new((left + right) / 2.0, level), size);
    painter.rect_filled(pill, half, theme.window_bg);
    painter.text(
        pill.center(),
        Align2::CENTER_CENTER,
        text.text(),
        fonts::digits(LABEL_SIZE),
        color,
    );
}

fn paint_ramp_grip(
    painter: &Painter,
    line: &SpeedLineView<'_>,
    (point, side): (usize, RampSide),
    color: Color32,
) {
    let center = line.ramp_grip_center(point, side);
    let bar = Rect::from_center_size(center, RAMP_GRIP);
    painter.rect_filled(bar.expand(1.0), 2.0, line.ctx.config.theme.speed_shade);
    painter.rect_filled(bar, 1.5, color);
}
