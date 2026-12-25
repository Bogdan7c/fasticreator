//! Рисование графика: сетка, кривые, повторы, пунктир движений и подпись у ключа.
use super::{LaneContext, plot::Plot};
use crate::{
    model::{
        keyframe::{Graph, Height, KeyframeParameter},
        time::Time,
    },
    state::key_desk::CurveKind,
    theme::shape::SMALL_RADIUS,
};
use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};

/// Подписи шкалы стоят не чаще.
const TICK_GAP: f32 = 34.0;

pub(super) fn paint_grid(ui: &Ui, plot: &Plot<'_>, active: KeyframeParameter, kind: CurveKind) {
    let theme = &plot.context.config.theme;
    let painter = ui.painter_at(plot.area);
    let graph = plot.context.clip.keyframe_track(active).map(Graph::of);
    let unit = plot.context.clip.parameter_unit(active);
    // У цвета и формы высоты нет: числа на шкале ничего бы не значили.
    let is_told = graph.is_some_and(|graph| graph.height() != Height::Steps);
    for tick in plot.ticks(TICK_GAP) {
        let y = plot.y(tick);
        let color = if tick == 0.0 && kind == CurveKind::Speed {
            theme.border_control
        } else {
            theme.panel_edge
        };
        painter.hline(plot.area.x_range(), y, Stroke::new(1.0, color));
        if is_told {
            painter.text(
                Pos2::new(plot.area.left() + 4.0, y - 1.0),
                Align2::LEFT_BOTTOM,
                told(tick, unit, kind),
                FontId::proportional(9.0),
                theme.text_disabled,
            );
        }
    }
}

/// Число со своей единицей; лишних нулей после точки нет.
pub(super) fn told(height: f64, unit: &str, kind: CurveKind) -> String {
    let rounded = (height * 100.0).round() / 100.0;
    let per = match kind {
        CurveKind::Value => "",
        CurveKind::Speed => "/s",
    };
    format!("{rounded}{unit}{per}")
}

pub(super) fn paint_line(ui: &Ui, plot: &Plot<'_>, graph: &Graph, kind: CurveKind, stroke: Stroke) {
    let keys = graph.keys();
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return;
    };
    let clip = plot.context.clip;
    let still = |level: f64| match kind {
        CurveKind::Value => level,
        CurveKind::Speed => 0.0,
    };
    let painter = ui.painter_at(plot.area);
    // До первого ключа и после последнего значение стоит.
    let edge = |at: Time, level: f64| Pos2::new(plot.context.x_of(at), plot.y(still(level)));
    let mut points = vec![edge(Time::ZERO, first.level), edge(first.at, first.level)];
    for (index, key) in keys.iter().enumerate() {
        let detail = key.easing.detail();
        let steps = (0..=detail).map(|step| f64::from(step) / f64::from(detail));
        let line = steps.filter_map(|share| graph.point(index, share));
        points.extend(line.map(|tip| plot.at(tip, kind)));
    }
    points.push(edge(last.at, last.level));
    if graph.cycle().is_some() {
        painter.add(Shape::line(points, stroke));
        paint_repeats(&painter, plot, graph, kind, stroke);
        return;
    }
    points.push(edge(clip.duration(), last.level));
    painter.add(Shape::line(points, stroke));
}

/// Повторы после последнего ключа: та же линия бледнее. Правят только первый проход.
fn paint_repeats(
    painter: &Painter,
    plot: &Plot<'_>,
    graph: &Graph,
    kind: CurveKind,
    stroke: Stroke,
) {
    let Some(last) = graph.keys().last() else {
        return;
    };
    let clip = plot.context.clip;
    let from = plot.context.x_of(last.at).max(plot.area.left());
    let to = plot.context.x_of(clip.duration()).min(plot.area.right());
    let steps = (to - from).max(0.0) as u32;
    let points = (0..=steps).filter_map(|step| {
        let seconds = plot.seconds_at(from + step as f32);
        let at = Time::try_from_secs_f64(seconds).ok()?;
        Some(plot.at(graph.at(at)?, kind))
    });
    let color = stroke.color.gamma_multiply(0.45);
    painter.add(Shape::line(
        points.collect(),
        Stroke::new(stroke.width, color),
    ));
}

/// Каким значение становится вместе с ведущей ручкой и движениями из раздела Animate: `count` точек
/// по всему клипу, у каждой секунды и высота. Пусто — кроме ключей, ручку ничто не двигает.
pub(super) fn moved_line<'a>(
    context: &'a LaneContext<'_>,
    active: KeyframeParameter,
    graph: &'a Graph,
    kind: CurveKind,
    count: u32,
) -> impl Iterator<Item = (f64, f64)> + 'a {
    let clip = context.clip;
    let length = clip.duration().as_secs_f64();
    let lead = clip.lead(active);
    let style = match active {
        KeyframeParameter::Style(parameter) => Some(parameter),
        _ => None,
    };
    let is_moved = lead.is_some() || style.is_some();
    let is_shown = is_moved && kind == CurveKind::Value && graph.height() == Height::Value;
    let steps = is_shown.then_some(0..=count).into_iter().flatten();
    steps.filter_map(move |step| {
        let seconds = length * f64::from(step) / f64::from(count);
        let local = Time::try_from_secs_f64(seconds).ok()?;
        let own = graph.at(local)?.level as f32;
        let led = lead.and_then(|lead| lead.shown(&own.into(), local)?.number());
        let moved = style.and_then(|parameter| {
            clip.moved_value(parameter, local, led.unwrap_or(own), context.frame_size)
        });
        Some((seconds, f64::from(moved.or(led)?)))
    })
}

/// Столько точек хватает, чтобы найти высоту движений.
pub(super) const WHOLE_CLIP_POINTS: u32 = 400;

/// Пунктир: итоговое значение вместе с движениями.
pub(super) fn paint_motions(
    ui: &Ui,
    plot: &Plot<'_>,
    active: KeyframeParameter,
    graph: &Graph,
    kind: CurveKind,
) {
    let context = plot.context;
    let width = context.x_of(context.clip.duration()) - context.x_of(Time::ZERO);
    // Одна точка на пару точек экрана: чаще тряска превратилась бы в случайный зигзаг. Предел —
    // для клипа, растянутого далеко за окно.
    let count = (width / 2.0).clamp(1.0, 8000.0) as u32;
    let line = moved_line(context, active, graph, kind, count);
    let points = line.map(|(seconds, moved)| Pos2::new(plot.x(seconds), plot.y(moved)));
    let shown = plot.area.x_range().expand(8.0);
    let points: Vec<Pos2> = points.filter(|point| shown.contains(point.x)).collect();
    let stroke = Stroke::new(1.0, context.config.theme.text_secondary);
    ui.painter_at(plot.area)
        .extend(Shape::dashed_line(&points, stroke, 4.0, 3.0));
}

/// Время и значение рядом с ключом.
pub(super) fn tag(ui: &Ui, plot: &Plot<'_>, place: Pos2, text: &str) {
    let theme = &plot.context.config.theme;
    let painter = ui.painter_at(plot.area);
    let font = FontId::proportional(10.0);
    let written = painter.layout_no_wrap(text.to_owned(), font, theme.text_primary);
    let size = written.size() + Vec2::new(8.0, 4.0);
    // Над ключом, а у верхнего и правого края — с другой стороны.
    let left = (place.x + 8.0).min(plot.area.right() - size.x);
    let above = place.y - size.y - 6.0;
    let top = if above < plot.area.top() {
        place.y + 8.0
    } else {
        above
    };
    let frame = Rect::from_min_size(Pos2::new(left, top), size);
    painter.rect_filled(frame, SMALL_RADIUS, theme.panel_bg);
    painter.galley(frame.min + Vec2::new(4.0, 2.0), written, theme.text_primary);
}
