//! Эффект, отпущенный мимо клипа, ложится отдельным слоем: здесь считается его время
//! и рисуется место, куда он встанет.

use super::clips::{CLIP_VERTICAL_INSET_PX, ClipsContext};
use super::drop_creative::row_under;
use crate::library::CreativeEntry;
use crate::model::effects::EffectTarget;
use crate::model::ids::TrackId;
use crate::model::project::{MediaPlace, NewTrackPlace, Project, Seating, stream_of};
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange};
use crate::timeline::snap;
use crate::timeline::view::TimelineView;
use egui::{Align2, FontId, Pos2, Rangef, Rect, Stroke, StrokeKind, Ui};

const DEFAULT_LENGTH: Time = Time::from_ticks(5 * TICKS_PER_SECOND);
/// На мелком масштабе пять секунд — это пара точек: такой слой не увидеть и не взять мышью.
const SMALLEST_WIDTH: f32 = 120.0;
/// Полоса у верхнего края дорожки: бросок сюда кладёт слой над клипом, а не на клип.
const EDGE_ZONE: f32 = 12.0;
const GHOST_FILL_ALPHA: f32 = 0.25;
const NEW_TRACK_LINE: f32 = 4.0;

/// Время нового слоя. За конец монтажа он не выходит: иначе ролик удлинился бы чернотой.
pub fn layer_range(document: &Project, view: TimelineView, start: Time) -> TimeRange {
    let start = start.max(Time::ZERO);
    let visible = view
        .time_at_x(SMALLEST_WIDTH)
        .ticks()
        .saturating_sub(view.time_at_x(0.0).ticks());
    let length = DEFAULT_LENGTH.ticks().max(visible);
    let end = Time::from_ticks(start.ticks().saturating_add(length));
    let content = document.content_duration();
    let end = if start < content {
        end.min(content)
    } else {
        end
    };
    TimeRange::assume(start, end)
}

/// Что меняет плитка; `None` — это не эффект.
pub const fn target_of(entry: CreativeEntry) -> Option<EffectTarget> {
    match entry {
        CreativeEntry::Effect { target, .. } => Some(target),
        CreativeEntry::LutFile | CreativeEntry::Lut(_) => Some(EffectTarget::Picture),
        CreativeEntry::Title
        | CreativeEntry::Subtitle
        | CreativeEntry::TitleStyle(_)
        | CreativeEntry::Shape(_)
        | CreativeEntry::Particles(_)
        | CreativeEntry::World(_)
        | CreativeEntry::Chart(_)
        | CreativeEntry::Counter
        | CreativeEntry::Instrument(_)
        | CreativeEntry::Drawing(_)
        | CreativeEntry::Template(_)
        | CreativeEntry::Transition(_) => None,
    }
}

/// Просит ли место под указателем слой, даже если рядом лежит клип.
pub(super) fn wants_layer(ctx: ClipsContext<'_>, target: EffectTarget, y: f32) -> bool {
    let Some(index) = row_under(ctx, y) else {
        return true;
    };
    let kind = Seating::of_stream(stream_of(target)).home();
    let at_edge = ctx
        .rows
        .span(index)
        .is_some_and(|row| y - row.min < EDGE_ZONE);
    at_edge && ctx.rows.kind(index) == Some(kind)
}

/// Начало слоя под указателем: край клипа рядом притягивает, как и любой другой клип.
pub(super) fn snapped_range(ctx: ClipsContext<'_>, pointed: Time, playhead: Time) -> TimeRange {
    let on_grid = ctx
        .document
        .settings()
        .frame_rate()
        .nearest_frame_start(pointed);
    let snapped = ctx.modes.snapping.then(|| {
        let targets = snap::targets(ctx.document, playhead, &[]);
        snap::snap_time(ctx.view, pointed, &targets, ctx.modes.snap_threshold_px).target
    });
    let start = snapped.flatten().map_or(on_grid, |target| target.at);
    layer_range(ctx.document, ctx.view, start)
}

/// Дорожка под указателем, если слой просят положить именно на неё.
pub(super) fn pointed_track(ctx: ClipsContext<'_>, y: f32) -> Option<TrackId> {
    let track = ctx.document.tracks().get(row_under(ctx, y)?)?;
    Some(track.id())
}

/// Показывает будущий слой: на свободной дорожке — плашкой, на новой — линией её места.
pub(super) fn paint(
    ui: &Ui,
    ctx: ClipsContext<'_>,
    target: EffectTarget,
    range: TimeRange,
    pointed: Option<TrackId>,
    pointer: Pos2,
) {
    let theme = &ctx.config.theme;
    let painter = ui.painter().with_clip_rect(ctx.frame.clips());
    let across = Rangef::new(
        ctx.frame.screen_x(ctx.view, range.start()),
        ctx.frame.screen_x(ctx.view, range.end()),
    );
    let row_of = |id: TrackId| {
        let index = ctx.document.tracks().iter().position(|it| it.id() == id)?;
        ctx.rows.span(index)
    };
    let place = ctx.document.layer_place(stream_of(target), range, pointed);
    let label = match place {
        Ok(MediaPlace::Track(track)) => {
            if let Some(row) = row_of(track) {
                let chip = Rect::from_x_y_ranges(across, row.shrink(CLIP_VERTICAL_INSET_PX));
                painter.rect(
                    chip,
                    crate::theme::shape::CARD_RADIUS,
                    theme.accent.gamma_multiply(GHOST_FILL_ALPHA),
                    Stroke::new(2.0, theme.accent),
                    StrokeKind::Inside,
                );
            }
            "Effect layer"
        }
        Ok(MediaPlace::NewTrack(place)) => {
            let edge = match place {
                NewTrackPlace::Above(neighbour) => row_of(neighbour).map(|row| row.min),
                NewTrackPlace::Bottom => None,
            };
            if let Some(edge) = edge {
                let line = Rangef::new(edge, edge + NEW_TRACK_LINE);
                painter.rect_filled(Rect::from_x_y_ranges(across, line), 2.0, theme.accent);
            }
            "New effect layer"
        }
        Err(_) => "Add a clip first",
    };
    // Подпись у руки: место слоя бывает далеко от указателя, а понять бросок надо сразу.
    let painter = ui
        .painter()
        .with_clip_rect(ctx.frame.clips().union(ctx.frame.ruler_clips()));
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        FontId::proportional(11.0),
        theme.overlay_text,
    );
    let corner = pointer + egui::vec2(14.0, -22.0);
    let backing = Align2::LEFT_CENTER
        .anchor_size(corner, galley.size())
        .expand2(egui::vec2(6.0, 3.0));
    painter.rect_filled(backing, crate::theme::shape::SMALL_RADIUS, theme.overlay_bg);
    painter.galley(
        backing.min + egui::vec2(6.0, 3.0),
        galley,
        theme.overlay_text,
    );
}
