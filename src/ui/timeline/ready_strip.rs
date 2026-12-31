//! Тонкая полоса под линейкой: что из монтажа играет с диска, что готовится и что ждёт очереди.
//! Там, где полосы нет, компьютер успевает сам.
use crate::{
    config::AppConfig,
    model::time::Time,
    state::ready_strip::{Readiness, ReadyStrip},
    timeline::{layout::TimelineFrame, view::TimelineView},
};
use egui::{Rangef, Rect, Sense, Ui, WidgetInfo, WidgetType};

const HEIGHT: f32 = 3.0;
/// Мышью в три точки не попасть: подсказка отзывается и рядом.
const REACH: f32 = 4.0;
/// Очередь видна, но не спорит с готовым.
const WAITING_ALPHA: f32 = 0.35;

pub(super) fn show(
    ui: &mut Ui,
    frame: TimelineFrame,
    view: TimelineView,
    strip: &ReadyStrip,
    config: &AppConfig,
) {
    if strip.is_empty() {
        return;
    }
    let ruler = frame.ruler_clips();
    let line = ruler.with_min_y(ruler.bottom() - HEIGHT);
    let theme = &config.theme;
    let painter = ui.painter().with_clip_rect(line);
    let stretch =
        |from: Time, to: Time| Rangef::new(frame.screen_x(view, from), frame.screen_x(view, to));
    for (range, readiness) in strip.spans() {
        let whole = stretch(range.start(), range.end());
        let paint = |place: Rangef, color| {
            painter.rect_filled(Rect::from_x_y_ranges(place, line.y_range()), 0.0, color);
        };
        match readiness {
            Readiness::Ready => paint(whole, theme.slider_fill),
            Readiness::Waiting => paint(whole, theme.slider_fill.gamma_multiply(WAITING_ALPHA)),
            Readiness::Rendering(done) => {
                paint(whole, theme.slider_fill.gamma_multiply(WAITING_ALPHA));
                let end = whole.min + whole.span() * done;
                paint(Rangef::new(whole.min, end), theme.accent);
            }
        }
    }
    explain(ui, line, strip, |at| {
        let is_under = |place: Rangef| place.contains(at);
        let mut spans = strip.spans();
        let span = spans.find(|(range, _)| is_under(stretch(range.start(), range.end())))?;
        Some(span.1)
    });
}

/// Подсказка под мышью. Щелчки полоса не забирает: под ней линейка.
fn explain(
    ui: &mut Ui,
    line: Rect,
    strip: &ReadyStrip,
    readiness_at: impl Fn(f32) -> Option<Readiness>,
) {
    let near = line.expand2(egui::Vec2::new(0.0, REACH));
    let response = ui.interact(near, ui.id().with("ready-strip"), Sense::hover());
    response.widget_info(|| {
        let is_ready = |span: &(_, Readiness)| span.1 == Readiness::Ready;
        let ready = strip.spans().filter(is_ready).count();
        let label = format!("Rendered ahead: {ready} of {}", strip.spans().count());
        WidgetInfo::labeled(WidgetType::Label, true, label)
    });
    let Some(readiness) = response.hover_pos().and_then(|at| readiness_at(at.x)) else {
        return;
    };
    // Полоса тянется во всю ширину: подсказка нужна там, куда смотрят, а не у её начала.
    response.on_hover_text_at_pointer(match readiness {
        Readiness::Ready => "Ready: plays from disk".to_owned(),
        Readiness::Waiting if strip.is_stuck => {
            "The cache is full. Give it more space in Settings › Storage".to_owned()
        }
        Readiness::Waiting => "Waiting to be rendered".to_owned(),
        Readiness::Rendering(done) => format!("Rendering… {:.0}%", done * 100.0),
    });
}
