//! Ноты на плашке клипа: чёрточки там, где они звучат, выше — выше.
use crate::{
    model::project::{Clip, Project},
    theme::AppTheme,
};
use egui::{Painter, Rangef, Rect};

const LINE: f32 = 2.0;
/// Ноты ближе этого по высоте не растягивают на всю плашку: одна повторяющаяся нота стоит посередине.
const LEAST_RANGE: f32 = 7.0;
/// Чёрточка уже этого не видна.
const NARROWEST: f32 = 1.5;

/// `rect` — место начинки во всю длину клипа, даже если часть за краем панели.
pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    document: &Project,
    clip: &Clip,
    theme: &AppTheme,
) {
    let Some(placing) = document.placing(clip) else {
        return;
    };
    let pattern = placing.pattern();
    let visible = rect.intersect(painter.clip_rect());
    let pitches = pattern.notes().map(|(_, _, note)| note.pitch);
    let (lowest, highest) = pitches.fold((f32::MAX, f32::MIN), |(low, high), pitch| {
        (low.min(pitch), high.max(pitch))
    });
    if lowest > highest || !visible.is_positive() {
        return;
    }
    let (middle, range) = (
        (lowest + highest) / 2.0,
        (highest - lowest).max(LEAST_RANGE),
    );
    let room = rect.shrink2(egui::vec2(0.0, LINE * 2.0));
    let length = clip.duration().ticks().max(1) as f32;
    let x_of = |at: crate::model::time::Time| {
        let passed = (at.ticks() - clip.start().ticks()) as f32;
        rect.left() + passed / length * rect.width()
    };
    for played in placing.played() {
        let Some((_, note)) = pattern.note(played.note) else {
            continue;
        };
        let left = x_of(played.timeline.start());
        let right = x_of(played.timeline.end()).max(left + NARROWEST);
        if right < visible.left() || left > visible.right() {
            continue;
        }
        let height = (note.pitch - middle) / range;
        let y = room.center().y - height * room.height();
        let line = Rect::from_x_y_ranges(left..=right, Rangef::point(y).expand(LINE / 2.0));
        painter.rect_filled(line, LINE / 2.0, theme.clip_waveform);
    }
}
