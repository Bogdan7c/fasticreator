//! Копии документа на языке движка.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::{
        copies::{Copies, CopiesArrange, CopiesKnob as Knob},
        mask::MaskVector,
        time::Time,
    },
};
use media_engine::timeline::{
    Arrangement, CopiesLook, CopiesSource, CopyLook, CopyScatter, Moment,
};
use std::sync::Arc;

/// Клип, у которого есть копии.
#[derive(Debug)]
struct ClipCopies(PlaybackClip);

pub(super) fn source_of(clip: &PlaybackClip) -> Arc<dyn CopiesSource> {
    Arc::new(ClipCopies(clip.clone()))
}

impl CopiesSource for ClipCopies {
    fn copies_at(&self, at: Moment<'_>) -> CopiesLook {
        let clip = self.0.worn_at(at);
        let local = clip.local_time(to_project_time(at.at));
        // Источник есть только у клипа с копиями, а связи их не выключают.
        clip.copies().map_or_else(
            || look_at(&Copies::default(), local),
            |copies| look_at(copies, local),
        )
    }
}

/// Вид копий в момент `at` от начала клипа.
pub(in crate::engine) fn look_at(copies: &Copies, at: Time) -> CopiesLook {
    let number = |knob| f64::from(copies.number_at(knob, at));
    let vector = |knob| {
        let MaskVector { x, y } = copies.vector_at(knob, at);
        [x, y].map(f64::from)
    };
    let share = |knob| number(knob) / 100.0;
    let whole = |knob| number(knob).round().max(0.0) as u32;
    let (count, arrangement) = match copies.arrange_at(at) {
        CopiesArrange::Grid => {
            let (columns, rows) = (whole(Knob::Columns).max(1), whole(Knob::Rows));
            let spacing = vector(Knob::Spacing);
            let grid = Arrangement::Grid { columns, spacing };
            (columns.saturating_mul(rows), grid)
        }
        CopiesArrange::Circle => (
            whole(Knob::Count),
            Arrangement::Circle {
                radius: number(Knob::Radius),
                start_degrees: number(Knob::Start),
                arc_degrees: number(Knob::Arc),
                turns_along: copies.flag_at(Knob::Along, at),
            },
        ),
    };
    CopiesLook {
        count,
        arrangement,
        each: CopyLook {
            offset: vector(Knob::EachShift),
            turn_degrees: number(Knob::EachTurn),
            size: share(Knob::EachSize),
            opacity: share(Knob::EachOpacity),
        },
        next: CopyLook {
            offset: vector(Knob::NextShift),
            turn_degrees: number(Knob::NextTurn),
            size: share(Knob::NextSize),
            opacity: share(Knob::NextOpacity),
        },
        scatter: CopyScatter {
            offset: vector(Knob::RandomShift),
            turn_degrees: number(Knob::RandomTurn),
            size: share(Knob::RandomSize),
            opacity: share(Knob::RandomOpacity),
            seed: copies.number_at(Knob::Seed, at),
        },
    }
}
