//! То, на что указала чужая программа: штриховая рамка и ярлык с её именем. С выделением не спутать: у того рамка сплошная, а
//! имени нет. Ввода здесь нет вовсе — щелчок достаётся самому клипу.
use super::variant_marks::{dashed, seen_part};
use crate::{
    config::AppConfig,
    model::time::TimeRange,
    theme::shape::SMALL_RADIUS,
    timeline::{layout::TimelineFrame, view::TimelineView},
};
use egui::{
    Align2, Context, FontId, Id, LayerId, Order, Painter, Pos2, Rangef, Rect, Shape, Stroke, Ui,
    Vec2,
    text::{LayoutJob, TextWrapping},
};

/// Отступ букв от края ярлыка.
const TAG_INSET: f32 = 5.0;
/// Полоса над отрезком на линейке: сам отрезок человека красят плотнее.
const SPAN_ALPHA: f32 = 0.18;
/// Половина ромба, которым отмечен ключ.
const KEY_HALF: f32 = 5.0;

/// `key` — где на плашке стоит ключ, если указали на него.
pub(super) fn around_clip(
    painter: &Painter,
    chip: Rect,
    name: &str,
    key: Option<f32>,
    config: &AppConfig,
) {
    let layout = &config.layout.pointing;
    let line = Stroke::new(layout.line, config.theme.accent);
    dashed(painter, chip, line, layout.dash);
    if let Some(x) = key {
        painter.vline(x, chip.y_range(), line);
        let center = Pos2::new(x, chip.center().y);
        let corners = [
            Vec2::new(0.0, -KEY_HALF),
            Vec2::new(KEY_HALF, 0.0),
            Vec2::new(0.0, KEY_HALF),
            Vec2::new(-KEY_HALF, 0.0),
        ];
        let corners = corners.map(|by| center + by).to_vec();
        painter.add(Shape::convex_polygon(
            corners,
            config.theme.accent,
            Stroke::NONE,
        ));
    }
    // В нижнем углу: имя клипа и его длина стоят сверху.
    let corner = seen_part(painter, chip).intersect(painter.clip_rect());
    tag(
        painter,
        corner.right_bottom(),
        Align2::RIGHT_BOTTOM,
        name,
        config,
    );
}

/// Переход: полоска низкая, и ярлык стоит рядом с ней.
pub(super) fn around(painter: &Painter, bar: Rect, name: &str, config: &AppConfig) {
    let layout = &config.layout.pointing;
    let line = Stroke::new(layout.line, config.theme.accent);
    dashed(painter, bar, line, layout.dash);
    let beside = bar.right_center() + Vec2::new(layout.line * 2.0, 0.0);
    tag(painter, beside, Align2::LEFT_CENTER, name, config);
}

/// Головка маркера стоит у самого верха линейки: ярлык прижат к той же кромке, иначе его срезало бы.
pub(super) fn at_marker(painter: &Painter, head: Rect, name: &str, config: &AppConfig) {
    let layout = &config.layout.pointing;
    let edge = head.expand(layout.line);
    let line = Stroke::new(layout.line, config.theme.accent);
    dashed(painter, edge, line, layout.dash);
    let beside = Pos2::new(edge.right() + layout.line * 2.0, head.top());
    tag(painter, beside, Align2::LEFT_TOP, name, config);
}

pub(super) fn over_span(
    ui: &Ui,
    (frame, view): (TimelineFrame, TimelineView),
    span: TimeRange,
    name: &str,
    config: &AppConfig,
) {
    let layout = &config.layout.pointing;
    let color = config.theme.accent;
    let [from, to] = [span.start(), span.end()].map(|at| frame.screen_x(view, at));
    let ruler = ui.painter().with_clip_rect(frame.ruler_clips());
    let band = Rect::from_x_y_ranges(Rangef::new(from, to), frame.ruler_clips().y_range());
    ruler.rect_filled(band, 0.0, color.gamma_multiply(SPAN_ALPHA));
    let tracks = ui.painter().with_clip_rect(frame.clips());
    let line = Stroke::new(layout.line, color);
    let [dash, gap] = layout.dash;
    for x in [from, to] {
        let ends = [frame.clips().top(), frame.clips().bottom()].map(|y| Pos2::new(x, y));
        tracks.extend(Shape::dashed_line(&ends, line, dash, gap));
        ruler.vline(x, band.y_range(), line);
    }
    let seen = band.intersect(frame.ruler_clips());
    tag(
        &ruler,
        seen.left_bottom(),
        Align2::LEFT_BOTTOM,
        name,
        config,
    );
}

/// Управление самого окна: рамка поверх всего, а ярлык под ней или над ней, чтобы не закрыть само управление. Щелчок достаётся управлению.
pub(in crate::ui) fn around_control(
    context: &Context,
    control: Rect,
    name: &str,
    config: &AppConfig,
) {
    let layout = &config.layout.pointing;
    let layer = LayerId::new(Order::Tooltip, Id::new("pointed-control"));
    let painter = context.layer_painter(layer);
    let edge = control.expand(layout.line);
    dashed(
        &painter,
        edge,
        Stroke::new(layout.line, config.theme.accent),
        layout.dash,
    );
    let has_room_below = edge.bottom() + layout.tag <= painter.clip_rect().bottom();
    let (at, corner) = match has_room_below {
        true => (edge.left_bottom(), Align2::LEFT_TOP),
        false => (edge.left_top(), Align2::LEFT_BOTTOM),
    };
    // У правого края ярлык не должен уехать за окно.
    let most = painter.clip_rect().right() - layout.tag_width;
    let at = Pos2::new(at.x.min(most.max(painter.clip_rect().left())), at.y);
    tag(&painter, at, corner, name, config);
}

/// Имя программы на акценте. `at` — угол, к которому ярлык прижат.
fn tag(painter: &Painter, at: Pos2, corner: Align2, name: &str, config: &AppConfig) {
    let layout = &config.layout.pointing;
    let font = FontId::proportional(layout.tag_text);
    let mut job = LayoutJob::simple_singleline(name.to_owned(), font, config.theme.on_accent);
    job.wrap = TextWrapping::truncate_at_width(layout.tag_width);
    let text = painter.layout_job(job);
    let size = Vec2::new(text.size().x + 2.0 * TAG_INSET, layout.tag);
    let place = corner.anchor_size(at, size);
    painter.rect_filled(place, SMALL_RADIUS, config.theme.accent);
    let corner = place.center() - text.size() / 2.0;
    painter.galley(corner, text, config.theme.on_accent);
}
