//! Рисование сетки: строки нот, доли такта, склейки и удары, сами ноты.
use super::{Score, plot::Plot};
use crate::{
    model::{pattern::Note, project::TrackKind, time::Time},
    theme::{AppTheme, fonts},
    ui::note_names::{is_tonic, name_of},
};
use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, vec2};
use sound::{Anchor, Beat};

const ROUNDING: f32 = 3.0;
const LABEL: f32 = 11.0;
const DASH: f32 = 4.0;
/// Подписи событий ближе этого наезжают друг на друга.
const LABEL_APART: f32 = 48.0;
/// Самая тихая нота всё равно видна.
const FAINTEST: f32 = 0.35;

pub(super) fn rows(ui: &Ui, body: Rect, plot: &Plot<'_>, score: &Score<'_>) {
    let theme = &score.config.theme;
    let key = score.document.music().key;
    let names = ui.painter().with_clip_rect(body);
    for (pitch, y) in plot.rows.iter() {
        let row = Rect::from_x_y_ranges(plot.area.x_range(), y).shrink2(vec2(0.0, 0.5));
        let is_tonic = is_tonic(pitch, key);
        // Тоника выделена: от неё начинают и к ней возвращаются.
        let fill = if is_tonic {
            theme.surface_selected
        } else {
            theme.field_bg
        };
        names.rect_filled(row, 0.0, fill);
        let at = Pos2::new(plot.area.left() - 10.0, y.center());
        let name = name_of(pitch, key);
        if is_tonic {
            let text = fonts::strong(&name, LABEL, theme.text_primary);
            let galley = egui::WidgetText::from(text).into_galley(
                ui,
                None,
                f32::INFINITY,
                egui::TextStyle::Small,
            );
            let corner = at - vec2(galley.size().x, galley.size().y / 2.0);
            names.galley(corner, galley, theme.text_primary);
        } else {
            let font = FontId::proportional(LABEL);
            names.text(at, Align2::RIGHT_CENTER, name, font, theme.text_secondary);
        }
    }
    // За краями клипа нот не слышно: там сетка притушена.
    let clip = plot.x_of(plot.clip.start())..=plot.x_of(plot.clip.end());
    let painter = ui.painter().with_clip_rect(plot.area);
    for outside in [
        plot.area.with_max_x(*clip.start()),
        plot.area.with_min_x(*clip.end()),
    ] {
        if outside.is_positive() {
            painter.rect_filled(outside, 0.0, theme.lane_bg.gamma_multiply(0.75));
        }
    }
}

/// Доли такта от начала круга. Когда они сливаются, остаются доли крупнее, потом такты.
pub(super) fn beats(ui: &Ui, plot: &Plot<'_>, score: &Score<'_>) {
    let theme = &score.config.theme;
    let painter = ui.painter().with_clip_rect(plot.area);
    let bar = score.document.music().meter().bar().places();
    let quarter = Beat::new(1, 0, 1).places();
    let fine = plot.grid.step().map_or(quarter, Beat::places);
    let [left, right] = [plot.area.left(), plot.area.right()].map(|x| {
        let at = plot.time_at(x);
        at.clamp(plot.clip.start(), plot.clip.end())
    });
    let least = score.config.layout.notes.least_step;
    let (first, last) = {
        let (from, _) = plot.placing.beat_at(left);
        let (to, _) = plot.placing.beat_at(right);
        (from.min(to), from.max(to))
    };
    for round in first..=last {
        let x = |places: i64| {
            let anchor = Anchor::Beat(Beat::from_places(places));
            plot.x_of(plot.placing.moment_of(round, anchor))
        };
        let step = [fine, quarter, bar].into_iter().find(|step| {
            let width = (x(*step) - x(0)).abs();
            width >= least
        });
        let Some(step) = step else { continue };
        let [one, other] = [left, right].map(|at| plot.placing.beat_in(round, at).places());
        let shown = one.min(other).max(0)..=one.max(other);
        let end = plot.placing.round_length(round);
        let end = end.map_or(i64::MAX, Beat::places);
        let mut at = shown.start().div_euclid(step) * step;
        while at <= *shown.end() && at < end {
            let color = if at % bar == 0 {
                theme.text_disabled
            } else if at % quarter == 0 {
                theme.border_control
            } else {
                theme.border_control.gamma_multiply(0.5)
            };
            let stroke = Stroke::new(1.0, color);
            painter.vline(x(at), plot.area.y_range(), stroke);
            at += step;
        }
        // Круг начинается заново: граница видна и там, где с тактом она не совпала.
        if round != first {
            let edge = Stroke::new(1.0, theme.accent.gamma_multiply(0.6));
            painter.vline(x(0), plot.area.y_range(), edge);
        }
    }
}

/// Что происходит в кадре: склейки картинки и удары предметов. Под них и подгоняют ноты.
pub(super) fn events(ui: &Ui, plot: &Plot<'_>, score: &Score<'_>) {
    let theme = &score.config.theme;
    let document = score.document;
    let mut events: Vec<(Time, &str)> = Vec::new();
    let pictures = document.tracks().iter();
    let pictures = pictures.filter(|track| track.kind() == TrackKind::Video);
    let clips = pictures.flat_map(|track| track.clips());
    events.extend(clips.map(|clip| (clip.start(), "cut")));
    if let Some(bodies) = document.knowledge().bodies_of(document.project()) {
        for clip in document.tracks().iter().flat_map(|track| track.clips()) {
            let strikes = bodies.strikes_of(clip.id(), clip.timeline());
            events.extend(strikes.into_iter().map(|strike| (strike.at, "hit")));
        }
    }
    events.retain(|(at, _)| plot.clip.contains(*at) && *at > plot.clip.start());
    events.sort_unstable();
    events.dedup();
    let painter = ui.painter().with_clip_rect(plot.area);
    let stroke = Stroke::new(1.0, theme.text_secondary);
    let (mut last_line, mut last_label) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (at, name) in events {
        let x = plot.x_of(at);
        // Частые удары слились бы в стену.
        if x - last_line < DASH {
            continue;
        }
        last_line = x;
        let ends = [
            Pos2::new(x, plot.area.top()),
            Pos2::new(x, plot.area.bottom()),
        ];
        painter.extend(Shape::dashed_line(&ends, stroke, DASH, DASH));
        if x - last_label >= LABEL_APART {
            last_label = x;
            let font = FontId::proportional(10.0);
            let place = ends[0] + vec2(4.0, 1.0);
            painter.text(place, Align2::LEFT_TOP, name, font, theme.text_secondary);
        }
    }
}

/// Одна нота. Чем она сильнее, тем ярче.
pub(super) fn note(
    painter: &Painter,
    place: Rect,
    note: &Note,
    is_selected: bool,
    theme: &AppTheme,
) {
    let light = FAINTEST + (1.0 - FAINTEST) * note.strength.clamp(0.0, 1.0);
    painter.rect_filled(place, ROUNDING, theme.lane_bg);
    painter.rect_filled(place, ROUNDING, theme.accent.gamma_multiply(light));
    if is_selected {
        let edge = Stroke::new(1.5, theme.text_primary);
        painter.rect_stroke(place, ROUNDING, edge, StrokeKind::Inside);
    }
}

pub(super) fn playhead(ui: &Ui, plot: &Plot<'_>, at: Time, theme: &AppTheme) {
    let painter = ui.painter().with_clip_rect(plot.area);
    let line = Stroke::new(1.5, theme.accent);
    painter.vline(plot.x_of(at), plot.area.y_range(), line);
}
