//! Один прибор: плашка, след с видеокарты, сетка и отметки.
use super::selection;
use crate::config::AppConfig;
use crate::state::scopes::{ScopePlace, ScopeWish, ScopesState};
use crate::theme::UNTINTED;
use crate::theme::shape::SMALL_RADIUS;
use crate::workspace::scopes::ScopeKind;
use egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use media_engine::scopes::{PARADE_MARGIN, chroma};

/// Место подписей слева от волны.
const AXIS_WIDTH: f32 = 28.0;
const PADDING: f32 = 8.0;
pub(super) const LABEL_SIZE: f32 = 10.0;
const MARK_RADIUS: f32 = 3.5;
/// Направление кожи на векторскопе: у людей с любым цветом кожи оно почти одно.
const SKIN_ANGLE_DEGREES: f32 = 123.0;
/// Чистые цвета испытательной таблицы и их буквы.
const TARGETS: [(&str, [f32; 3]); 6] = [
    ("R", [0.75, 0.0, 0.0]),
    ("Y", [0.75, 0.75, 0.0]),
    ("G", [0.0, 0.75, 0.0]),
    ("C", [0.0, 0.75, 0.75]),
    ("B", [0.0, 0.0, 0.75]),
    ("M", [0.75, 0.0, 0.75]),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    /// С подписями и выделением мышью.
    Full,
    /// Только след и сетка.
    Bare,
}

pub(super) struct Graph {
    pub(super) place: ScopePlace,
    pub(super) kind: ScopeKind,
    pub(super) zoom: f32,
    pub(super) detail: Detail,
}

pub(super) fn show(
    ui: &mut Ui,
    rect: Rect,
    graph: &Graph,
    state: &mut ScopesState,
    config: &AppConfig,
) {
    let theme = &config.theme;
    ui.painter().rect_filled(rect, SMALL_RADIUS, theme.scope_bg);
    let plot = plot_of(rect, graph);
    if plot.width() < 1.0 || plot.height() < 1.0 {
        return;
    }
    let scale = ui.pixels_per_point();
    let wish = ScopeWish {
        kind: graph.kind,
        pixels: [plot.width(), plot.height()].map(|side| (side * scale).round() as u32),
        zoom: graph.zoom,
    };
    state.wishes.insert(graph.place, wish);
    let painter = ui.painter().with_clip_rect(rect);
    if let Some(trace) = state.shown.traces.get(&graph.place) {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(*trace, plot, whole, UNTINTED);
    }
    match graph.kind {
        ScopeKind::Waveform | ScopeKind::Parade => levels_grid(&painter, plot, graph, config),
        ScopeKind::Histogram => histogram_grid(&painter, plot, graph, config),
        ScopeKind::Vectorscope => color_grid(&painter, plot, graph, config),
    }
    if graph.detail == Detail::Full {
        let id = ui.id().with(("scope-range", graph.place));
        let response = ui.interact(plot, id, Sense::click_and_drag());
        selection::follow(ui, &response, plot, graph, state);
        selection::show(&painter, plot, graph, state, config);
    }
    if let (Some(color), Some(pointer)) = (state.shown.probed, state.pointer) {
        mark_color(&painter, plot, graph, color, pointer, config);
    }
}

/// Где на плашке лежит сам след.
fn plot_of(rect: Rect, graph: &Graph) -> Rect {
    let inner = rect.shrink(if graph.detail == Detail::Full {
        PADDING
    } else {
        PADDING / 2.0
    });
    match (graph.detail, graph.kind) {
        (Detail::Full, ScopeKind::Waveform | ScopeKind::Parade) => {
            inner.with_min_x(rect.left() + AXIS_WIDTH)
        }
        (Detail::Full, ScopeKind::Histogram) => inner.with_max_y(inner.bottom() - LABEL_SIZE),
        _ => inner,
    }
}

fn levels_grid(painter: &Painter, plot: Rect, graph: &Graph, config: &AppConfig) {
    let line = Stroke::new(1.0, config.theme.scope_grid);
    for percent in [0u8, 25, 50, 75, 100] {
        let y = plot.bottom() - plot.height() * f32::from(percent) / 100.0;
        painter.hline(plot.x_range(), y, line);
        if graph.detail == Detail::Full {
            let at = Pos2::new(plot.left() - 5.0, y);
            label(
                painter,
                at,
                Align2::RIGHT_CENTER,
                &percent.to_string(),
                config,
            );
        }
    }
}

fn histogram_grid(painter: &Painter, plot: Rect, graph: &Graph, config: &AppConfig) {
    let line = Stroke::new(1.0, config.theme.scope_grid);
    for percent in [0u8, 25, 50, 75, 100] {
        let x = plot.left() + plot.width() * f32::from(percent) / 100.0;
        painter.vline(x, plot.y_range(), line);
        if graph.detail == Detail::Full {
            let align = match percent {
                0 => Align2::LEFT_TOP,
                100 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            let at = Pos2::new(x, plot.bottom() + 2.0);
            label(painter, at, align, &percent.to_string(), config);
        }
    }
}

fn color_grid(painter: &Painter, plot: Rect, graph: &Graph, config: &AppConfig) {
    let painter = painter.with_clip_rect(plot);
    let line = Stroke::new(1.0, config.theme.scope_grid);
    let center = plot.center();
    let whole = plot.width().min(plot.height()) / 2.0;
    for share in [0.5, 1.0] {
        painter.circle_stroke(center, whole * share, line);
    }
    painter.hline(plot.x_range(), center.y, line);
    painter.vline(center.x, plot.y_range(), line);
    let (sin, cos) = SKIN_ANGLE_DEGREES.to_radians().sin_cos();
    let skin = Stroke::new(1.0, config.theme.accent);
    painter.line_segment([center, center + Vec2::new(cos, -sin) * whole], skin);
    if graph.detail == Detail::Bare {
        return;
    }
    for (letter, color) in TARGETS {
        let at = color_place(plot, graph.zoom, color);
        let mark = Rect::from_center_size(at, Vec2::splat(8.0));
        painter.rect_stroke(mark, 1.0, line, StrokeKind::Middle);
        let away = (at - center).normalized() * 11.0;
        label(&painter, at + away, Align2::CENTER_CENTER, letter, config);
    }
}

fn label(painter: &Painter, at: Pos2, align: Align2, text: &str, config: &AppConfig) {
    let font = FontId::proportional(LABEL_SIZE);
    painter.text(at, align, text, font, config.theme.scope_text);
}

/// Место цвета на векторскопе: вправо — синее, вверх — краснее. Так же раскладывает и шейдер.
fn color_place(plot: Rect, zoom: f32, color: [f32; 3]) -> Pos2 {
    let [blue, red] = chroma(color);
    plot.center() + Vec2::new(blue, -red) * plot_scale(plot, zoom)
}

/// Сколько точек экрана приходится на единицу цветности.
pub(super) fn plot_scale(plot: Rect, zoom: f32) -> f32 {
    plot.width().min(plot.height()) * zoom
}

/// Точка кадра под указателем на приборе.
fn mark_color(
    painter: &Painter,
    plot: Rect,
    graph: &Graph,
    color: [f32; 3],
    [across, _]: [f32; 2],
    config: &AppConfig,
) {
    let theme = &config.theme;
    let inks = [theme.scope_red, theme.scope_green, theme.scope_blue];
    let mark = |at: Pos2, ink| {
        painter.circle(at, MARK_RADIUS, ink, Stroke::new(1.0, theme.overlay_text));
    };
    match graph.kind {
        ScopeKind::Waveform | ScopeKind::Parade => {
            for (part, (level, ink)) in color.into_iter().zip(inks).enumerate() {
                let share = if graph.kind == ScopeKind::Parade {
                    let inside = PARADE_MARGIN + across * (1.0 - 2.0 * PARADE_MARGIN);
                    (part as f32 + inside) / 3.0
                } else {
                    across
                };
                let x = plot.left() + plot.width() * share;
                mark(Pos2::new(x, plot.bottom() - plot.height() * level), ink);
            }
        }
        ScopeKind::Histogram => {
            for (level, ink) in color.into_iter().zip(inks) {
                let x = plot.left() + plot.width() * level;
                painter.vline(x, plot.y_range(), Stroke::new(1.5, ink));
            }
        }
        ScopeKind::Vectorscope => {
            let at = color_place(plot, graph.zoom, color);
            painter.circle_stroke(
                plot.clamp(at),
                MARK_RADIUS + 1.0,
                Stroke::new(1.5, theme.overlay_text),
            );
        }
    }
}
