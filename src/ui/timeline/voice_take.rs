//! Дубль, который пишется прямо сейчас: растущая полоса с живой волной на своей дорожке.
use super::clips::ClipsContext;
use crate::state::voice::VoiceView;
use egui::{Painter, Pos2, Rangef, Rect, Stroke, StrokeKind};

/// Поля полосы внутри дорожки.
const INSET: f32 = 2.0;
const RADIUS: f32 = 2.0;
/// Расстояние между столбиками волны.
const BAR_STEP: f32 = 2.0;
/// Высота полосы, пока дорожки для неё нет.
const NEW_TRACK_HEIGHT: f32 = 36.0;

pub(super) fn show(painter: &Painter, ctx: ClipsContext<'_>, voice: &VoiceView) {
    let Ok(end) = voice.start.checked_add(voice.elapsed) else {
        return;
    };
    let frame = ctx.frame;
    let columns = Rangef::new(
        frame.screen_x(ctx.view, voice.start),
        frame.screen_x(ctx.view, end),
    );
    // Полоса не заезжает на колонку заголовков.
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(frame.clips()));
    let rect = Rect::from_x_y_ranges(columns, row_of(ctx, voice).shrink(INSET));
    let theme = &ctx.config.theme;
    painter.rect_filled(rect, RADIUS, theme.clip_audio);
    draw_wave(&painter, rect, voice.shown_peaks(), theme.clip_waveform);
    let border = Stroke::new(1.0, theme.accent);
    painter.rect_stroke(rect, RADIUS, border, StrokeKind::Inside);
}

/// Строка дубля. Новая дорожка появится внизу, там он и виден.
fn row_of(ctx: ClipsContext<'_>, voice: &VoiceView) -> Rangef {
    let tracks = ctx.document.tracks();
    let known = voice
        .track
        .and_then(|track| tracks.iter().position(|row| row.id() == track))
        .and_then(|index| ctx.rows.span(index));
    known.unwrap_or_else(|| {
        let last = tracks.len().checked_sub(1);
        let bottom = last.and_then(|index| ctx.rows.span(index));
        // Дорожки заполнили панель: полоса прижимается к её низу, а не прячется под ним.
        let lowest = ctx.frame.tracks().bottom() - NEW_TRACK_HEIGHT;
        let top = bottom
            .map_or(ctx.frame.tracks().top(), |row| row.max)
            .min(lowest);
        Rangef::new(top, top + NEW_TRACK_HEIGHT)
    })
}

/// Рисует только видимую часть: длинная запись не должна стоить больше короткой.
fn draw_wave(painter: &Painter, rect: Rect, peaks: &[f32], ink: egui::Color32) {
    let seen = rect.intersect(painter.clip_rect());
    if peaks.is_empty() || !seen.is_positive() {
        return;
    }
    let per_pixel = peaks.len() as f32 / rect.width();
    let first = ((seen.left() - rect.left()) / BAR_STEP).floor() as usize;
    let last = ((seen.right() - rect.left()) / BAR_STEP).ceil() as usize;
    for bar in first..last {
        let from = (bar as f32 * BAR_STEP * per_pixel) as usize;
        let to = ((bar + 1) as f32 * BAR_STEP * per_pixel).ceil() as usize;
        let covered = peaks.get(from..to.min(peaks.len())).unwrap_or_default();
        let peak = covered.iter().copied().fold(0.0, f32::max).min(1.0);
        let half = (peak * rect.height() / 2.0).max(0.5);
        let x = rect.left() + (bar as f32 + 0.5) * BAR_STEP;
        let (top, bottom) = (rect.center().y - half, rect.center().y + half);
        painter.line_segment(
            [Pos2::new(x, top), Pos2::new(x, bottom)],
            Stroke::new(1.0, ink),
        );
    }
}
