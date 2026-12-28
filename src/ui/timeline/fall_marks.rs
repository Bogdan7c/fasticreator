//! Физика на плашке клипа: докуда посчитано падение и когда клип обо что-то ударился.
//!
//! Тонкая полоса снизу тянется от отпускания (у воды, песка и графики, вошедшей в общий мир, — от начала) до конца клипа: светлая часть готова, оранжевая ещё считается. Звёздочка
//! стоит на каждом ударе. На инструменте, который отвечает на удары, звёздочки стоят там, где он зазвучит.
use crate::{
    model::{knowledge::KnownProject, project::Clip, time::Time},
    theme::AppTheme,
    timeline::{layout::TimelineFrame, view::TimelineView},
};
use egui::{Painter, Pos2, Rect, Stroke, Vec2};

const STRIP: f32 = 3.0;
const STAR: f32 = 4.0;
/// Ближе этого звёздочки сливаются: остаётся та, где ударились сильнее.
const APART: f32 = 9.0;

pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    (frame, view): (TimelineFrame, TimelineView),
    (document, clip): (&KnownProject<'_>, &Clip),
    theme: &AppTheme,
) {
    if let Some(hits) = clip.performance().and_then(|own| own.hits()) {
        let Some(bodies) = document.knowledge().bodies_of(document.project()) else {
            return;
        };
        let struck = hits.of.iter();
        let heard = struck.flat_map(|struck| bodies.strikes_of(*struck, clip.timeline()));
        let mut heard: Vec<_> = heard.map(|strike| (strike.at, strike.force)).collect();
        heard.sort_unstable_by_key(|(at, _)| *at);
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        stars(&painter, rect, (frame, view), &heard, theme);
        return;
    }
    let joins = clip.joins_in() && document.kept_apart(clip).is_none();
    let flows = (clip.is_matter() || joins).then(|| clip.start());
    let Some(released) = clip.released_at().or(flows) else {
        return;
    };
    let Some(bodies) = document.knowledge().bodies_of(document.project()) else {
        return;
    };
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let x_of = |at: Time| frame.screen_x(view, at);
    let strip = |from: Time, to: Time, color| {
        if from < to {
            let place =
                Rect::from_x_y_ranges(x_of(from)..=x_of(to), rect.bottom() - STRIP..=rect.bottom());
            painter.rect_filled(place, 0.0, color);
        }
    };
    let ready = bodies.readiness().map_or(released, |known| {
        known.ready.clamp(released, clip.end().max(released))
    });
    strip(released, ready, theme.slider_fill);
    strip(ready, clip.end(), theme.accent);
    let strikes = bodies.strikes_of(clip.id(), clip.timeline()).into_iter();
    let strikes: Vec<_> = strikes.map(|strike| (strike.at, strike.force)).collect();
    stars(&painter, rect, (frame, view), &strikes, theme);
}

/// Звёздочки ударов по порядку времени: момент и сила каждого.
fn stars(
    painter: &Painter,
    rect: Rect,
    (frame, view): (TimelineFrame, TimelineView),
    strikes: &[(Time, f32)],
    theme: &AppTheme,
) {
    let mut shown: Vec<(f32, f32)> = Vec::new();
    for (at, force) in strikes {
        let x = frame.screen_x(view, *at);
        match shown.last_mut() {
            Some(last) if x - last.0 < APART => {
                if *force > last.1 {
                    *last = (x, *force);
                }
            }
            _ => shown.push((x, *force)),
        }
    }
    for (x, _) in shown {
        let middle = Pos2::new(x, rect.bottom() - STRIP - STAR - 1.0);
        star(painter, middle, theme);
    }
}

fn star(painter: &Painter, middle: Pos2, theme: &AppTheme) {
    for (width, ink) in [(3.0, theme.overlay_bg), (1.0, theme.accent)] {
        for degrees in [0.0_f32, 45.0, 90.0, 135.0] {
            let way = Vec2::angled(degrees.to_radians()) * STAR;
            painter.line_segment([middle - way, middle + way], Stroke::new(width, ink));
        }
    }
}
