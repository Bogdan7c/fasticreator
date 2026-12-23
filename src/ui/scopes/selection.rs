//! Выделение на приборе: протянул мышью — на кадре видно, где такие яркости или цвета.
use super::graph::{Graph, LABEL_SIZE, plot_scale};
use crate::config::AppConfig;
use crate::state::scopes::{PictureReading, ScopesState};
use crate::workspace::scopes::ScopeKind;
use egui::{Align2, FontId, Painter, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Ui, Vec2};
use media_engine::color_range::{ColorRange, chroma_of, hue_and_saturation};

/// Углов на полном круге у нарисованной дуги.
const ARC_STEPS: f32 = 64.0;
/// Плотность заливки выделенного.
const FILL: f32 = 0.16;

/// Протянутое мышью выделяет, щелчок снимает выделение.
pub(super) fn follow(
    ui: &Ui,
    response: &Response,
    plot: Rect,
    graph: &Graph,
    state: &mut ScopesState,
) {
    if response.dragged() {
        let start = ui.input(|input| input.pointer.press_origin());
        if let (Some(start), Some(now)) = (start, response.interact_pointer_pos()) {
            state.reading = PictureReading::Range(between(plot, graph, start, now));
        }
    } else if response.clicked() && matches!(state.reading, PictureReading::Range(_)) {
        state.reading = PictureReading::None;
    }
    // Кто уже выделил, тому подсказка только закрывала бы приборы.
    if !matches!(state.reading, PictureReading::Range(_)) {
        let hint = match graph.kind {
            ScopeKind::Vectorscope => "Drag to see where these colors are in the picture",
            ScopeKind::Waveform | ScopeKind::Parade | ScopeKind::Histogram => {
                "Drag to see where this brightness is in the picture"
            }
        };
        response.clone().on_hover_text(hint);
    }
}

/// Диапазон между двумя точками прибора.
fn between(plot: Rect, graph: &Graph, start: Pos2, now: Pos2) -> ColorRange {
    if graph.kind == ScopeKind::Vectorscope {
        return sector(plot, graph.zoom, start, now);
    }
    let level = |at: Pos2| {
        let share = if graph.kind == ScopeKind::Histogram {
            (at.x - plot.left()) / plot.width()
        } else {
            (plot.bottom() - at.y) / plot.height()
        };
        share.clamp(0.0, 1.0)
    };
    let (start, now) = (level(start), level(now));
    ColorRange {
        brightness: [start.min(now), start.max(now)],
        ..ColorRange::ANY
    }
}

/// Кусок кольца: дуга и расстояния от середины между двумя точками.
fn sector(plot: Rect, zoom: f32, start: Pos2, now: Pos2) -> ColorRange {
    let polar = |at: Pos2| {
        let place = (at - plot.center()) / plot_scale(plot, zoom);
        hue_and_saturation([place.x, -place.y])
    };
    let ((from, near), (to, far)) = (polar(start), polar(now));
    // Из двух дуг между точками — короткая.
    let turn = (to - from + 180.0).rem_euclid(360.0) - 180.0;
    ColorRange {
        hue_degrees: (from + turn / 2.0).rem_euclid(360.0),
        hue_width: turn.abs(),
        saturation: [near.min(far), near.max(far)].map(|share| share.min(1.0)),
        ..ColorRange::ANY
    }
}

/// Рисует выделенное на приборе, который умеет его показать.
pub(super) fn show(
    painter: &Painter,
    plot: Rect,
    graph: &Graph,
    state: &ScopesState,
    config: &AppConfig,
) {
    let PictureReading::Range(range) = state.reading else {
        return;
    };
    let is_about_color = range.hue_width < 360.0;
    match (graph.kind, is_about_color) {
        (ScopeKind::Vectorscope, true) => show_sector(painter, plot, graph, &range, config),
        (ScopeKind::Vectorscope, false) => {}
        (ScopeKind::Waveform | ScopeKind::Parade | ScopeKind::Histogram, false) => {
            show_band(painter, plot, graph.kind, range.brightness, config);
        }
        (ScopeKind::Waveform | ScopeKind::Parade | ScopeKind::Histogram, true) => {}
    }
}

fn show_band(
    painter: &Painter,
    plot: Rect,
    kind: ScopeKind,
    [low, high]: [f32; 2],
    config: &AppConfig,
) {
    let band = if kind == ScopeKind::Histogram {
        plot.with_min_x(plot.left() + plot.width() * low)
            .with_max_x(plot.left() + plot.width() * high)
    } else {
        plot.with_min_y(plot.bottom() - plot.height() * high)
            .with_max_y(plot.bottom() - plot.height() * low)
    };
    let theme = &config.theme;
    painter.rect_filled(band, 0.0, theme.accent.gamma_multiply(FILL));
    let edge = Stroke::new(1.0, theme.accent);
    painter.rect_stroke(band, 0.0, edge, StrokeKind::Middle);
    let text = format!("{:.0}–{:.0}%", low * 100.0, high * 100.0);
    let font = FontId::proportional(LABEL_SIZE + 1.0);
    let at = band.left_top() + Vec2::new(5.0, 3.0);
    painter.text(at, Align2::LEFT_TOP, text, font, theme.overlay_text);
}

fn show_sector(
    painter: &Painter,
    plot: Rect,
    graph: &Graph,
    range: &ColorRange,
    config: &AppConfig,
) {
    let scale = plot_scale(plot, graph.zoom);
    let place = |hue: f32, saturation: f32| {
        let [blue, red] = chroma_of(hue, saturation);
        plot.center() + Vec2::new(blue, -red) * scale
    };
    let steps = (range.hue_width / 360.0 * ARC_STEPS).ceil().max(1.0) as usize;
    let first = range.hue_degrees - range.hue_width / 2.0;
    let hue = |step: usize| first + range.hue_width * step as f32 / steps as f32;
    let [near, far] = range.saturation;
    let painter = painter.with_clip_rect(plot);
    let theme = &config.theme;
    let fill = theme.accent.gamma_multiply(FILL);
    // Кусок кольца вогнутый, поэтому заливается по одному четырёхугольнику на шаг дуги.
    for step in 0..steps {
        let (one, other) = (hue(step), hue(step + 1));
        let corners = vec![
            place(one, near),
            place(one, far),
            place(other, far),
            place(other, near),
        ];
        painter.add(Shape::convex_polygon(corners, fill, Stroke::NONE));
    }
    let outer = (0..=steps).map(|step| place(hue(step), far));
    let inner = (0..=steps).rev().map(|step| place(hue(step), near));
    let edge = Stroke::new(1.0, theme.accent);
    painter.add(Shape::closed_line(outer.chain(inner).collect(), edge));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scopes::ScopePlace;
    use media_engine::color_range::{hue_degrees, saturation};
    use media_engine::scopes::chroma;

    #[test]
    fn a_sector_around_a_colour_contains_it() {
        let plot = Rect::from_min_size(Pos2::new(40.0, 60.0), Vec2::splat(300.0));
        let zoom = 2.0;
        let color = [0.6, 0.45, 0.38];
        let [blue, red] = chroma(color);
        let at = plot.center() + Vec2::new(blue, -red) * plot_scale(plot, zoom);
        let graph = Graph {
            place: ScopePlace::Panel(0),
            kind: ScopeKind::Vectorscope,
            zoom,
            detail: super::super::graph::Detail::Full,
        };
        let away = Vec2::new(9.0, 9.0);
        let range = between(plot, &graph, at - away, at + away);
        let gap = (hue_degrees(color) - range.hue_degrees + 180.0).rem_euclid(360.0) - 180.0;
        assert!(gap.abs() < range.hue_width / 2.0, "{range:?}");
        assert!(range.hue_width < 90.0, "{range:?}");
        let [near, far] = range.saturation;
        assert!((near..=far).contains(&saturation(color)), "{range:?}");
    }
}
