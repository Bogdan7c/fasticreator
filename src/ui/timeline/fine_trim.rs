//! Инструмент точной подрезки на дорожках: что схвачено, вид указателя и подсказка в движении.
//!
//! Край на склейке двигает склейку, тело клипа — материал внутри него, тело с Alt — сам клип
//! между соседями. Край без соседа обрезается как обычно.

use super::clips::ClipsContext;
use super::gesture;
use super::grab::{ClipGrab, grab_at};
use crate::model::ids::ClipId;
use crate::model::project::{Clip, ClipEdge, FineTrim, FineTrimKind};
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::drag::TimelineDrag;
use crate::state::timeline::TimelineTool;
use egui::{Align2, CursorIcon, FontId, Painter, Pos2, Rangef, Rect, Response, Stroke, Vec2};

const LABEL_FONT_PX: f32 = 11.0;
const LABEL_PADDING: Vec2 = Vec2::new(5.0, 2.0);
const GUIDE_WIDTH: f32 = 2.0;
/// Рамка всего материала: видно, сколько его осталось по бокам клипа.
const MATERIAL_STROKE: f32 = 1.5;
const MATERIAL_FILL_ALPHA: f32 = 0.12;

/// Какую правку начнёт нажатие. `None` — инструмент другой или край без соседа.
pub(super) fn kind_at(
    ctx: &ClipsContext<'_>,
    state: &UiState,
    clip: &Clip,
    grab: ClipGrab,
    response: &Response,
) -> Option<FineTrimKind> {
    if state.timeline.tool != TimelineTool::Trim {
        return None;
    }
    let clip = clip.id();
    match grab {
        ClipGrab::Body if response.ctx.input(|input| input.modifiers.alt) => {
            Some(FineTrimKind::Slide { clip })
        }
        ClipGrab::Body => Some(FineTrimKind::Slip { clip }),
        ClipGrab::Edge(edge) => {
            let neighbour = ctx.document.neighbour(clip, edge)?;
            let (left, right) = match edge {
                ClipEdge::Start => (neighbour, clip),
                ClipEdge::End => (clip, neighbour),
            };
            Some(FineTrimKind::Roll { left, right })
        }
    }
}

/// Начинает жест; причину отказа показывает пользователю.
pub(super) fn begin(
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    clip: ClipId,
    kind: FineTrimKind,
    pointer_time: Time,
) -> bool {
    if state.timeline.drag().is_some() {
        return false;
    }
    let begun = gesture::begin_fine_trim(
        state,
        ctx.view,
        ctx.document,
        clip,
        kind,
        pointer_time,
        ctx.modes,
    );
    if let Err(error) = begun {
        state.notify(crate::ui::notices::clip_error_text(error));
    }
    begun.is_ok()
}

pub(super) fn show_cursor(
    ctx: &ClipsContext<'_>,
    state: &UiState,
    clip: &Clip,
    hit: Rangef,
    response: &Response,
) {
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let grab = grab_at(hit.min, hit.max, pointer.x);
    let icon = match kind_at(ctx, state, clip, grab, response) {
        Some(FineTrimKind::Roll { .. }) => CursorIcon::ResizeColumn,
        Some(FineTrimKind::Slip { .. }) => CursorIcon::ResizeHorizontal,
        Some(FineTrimKind::Slide { .. }) => CursorIcon::Move,
        None => return,
    };
    response.ctx.set_cursor_icon(icon);
}

/// Линии склеек или рамка материала и сдвиг в кадрах.
pub(super) fn draw(
    painter: &Painter,
    ctx: &ClipsContext<'_>,
    drag: &TimelineDrag,
    trim: &FineTrim,
) {
    let theme = &ctx.config.theme;
    let Some(clip) = ctx.document.clip(drag.primary()) else {
        return;
    };
    let Some(row) = row_of(ctx, clip.id()) else {
        return;
    };
    let x = |at: Time| ctx.frame.screen_x(ctx.view, at);
    let edges = gesture::moving_edges(ctx.document, trim.kind());
    for edge in &edges {
        painter.vline(
            x(*edge),
            ctx.frame.playhead_span(),
            Stroke::new(GUIDE_WIDTH, theme.accent_teal),
        );
    }
    if let FineTrimKind::Slip { .. } = trim.kind()
        && let Ok(room) = ctx.document.fine_trim_room(trim)
    {
        let shifted = |at: Time, by: Time| Time::from_ticks(at.ticks() - by.ticks());
        let material = Rect::from_x_y_ranges(
            Rangef::new(
                x(shifted(clip.start(), room.forward)),
                x(shifted(clip.end(), room.back)),
            ),
            row,
        );
        painter.rect(
            material,
            0.0,
            theme.accent_teal.gamma_multiply(MATERIAL_FILL_ALPHA),
            Stroke::new(MATERIAL_STROKE, theme.accent_teal),
            egui::StrokeKind::Inside,
        );
    }
    let visible =
        Rangef::new(x(clip.start()), x(clip.end())).intersection(painter.clip_rect().x_range());
    let anchor = match trim.kind() {
        FineTrimKind::Roll { .. } => edges.first().map_or(visible.center(), |cut| x(*cut)),
        FineTrimKind::Slip { .. } | FineTrimKind::Slide { .. } => visible.center(),
    };
    let label = painter.layout_no_wrap(
        shift_label(ctx, drag.time_shift()),
        FontId::proportional(LABEL_FONT_PX),
        theme.text_primary,
    );
    let place = Align2::CENTER_CENTER.anchor_size(
        Pos2::new(anchor, row.min + label.size().y / 2.0),
        label.size(),
    );
    painter.rect_filled(place.expand2(LABEL_PADDING), 3.0, theme.window_bg);
    painter.galley(place.min, label, theme.text_primary);
}

fn shift_label(ctx: &ClipsContext<'_>, shift: Time) -> String {
    let frame = ctx.document.settings().frame_rate().frame_duration();
    let frames = (shift.ticks() as f64 / frame.ticks() as f64).round() as i64;
    let unit = if frames.abs() == 1 { "frame" } else { "frames" };
    format!("{frames:+} {unit}")
}

fn row_of(ctx: &ClipsContext<'_>, clip: ClipId) -> Option<Rangef> {
    let track = ctx.document.track_of_clip(clip)?.id();
    let index = ctx
        .document
        .tracks()
        .iter()
        .position(|other| other.id() == track)?;
    ctx.rows.span(index)
}
