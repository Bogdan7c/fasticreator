//! Копии документа на языке движка.
use crate::{
    engine::{plan::track::PlaybackClip, to_project_time},
    model::{
        copies::{Copies, CopiesArrange, CopiesKnob as Knob, Zone, ZoneShape},
        lead as model_lead,
        mask::MaskVector,
        time::Time,
    },
};
use media_engine::timeline::{
    Arrangement, CopiesLook, CopiesSource, CopyCourse, CopyFormula, CopyFormulas, CopyLane,
    CopyLook, CopyScatter, CopyZone, Guide, Moment, ZoneOutline,
};
use property::{KnobKind, Unit};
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
        let at = to_project_time(at.at);
        let moment = CopiesMoment {
            at: clip.local_time(at),
            length: clip.timeline().duration(),
            guide: clip.copies_guide_at(at),
        };
        // Источник есть только у клипа с копиями, а связи их не выключают.
        let mut look = clip.copies().map_or_else(
            || look_at(&Copies::default(), moment.clone()),
            |copies| look_at(copies, moment.clone()),
        );
        look.waves = clip.copy_waves_at(at, look.count);
        let zones = clip
            .copies()
            .map(|copies| copies.zones_at(clip.local_time(at)));
        look.zones = zones.iter().flatten().map(engine_zone).collect();
        look
    }
}

/// Всё, что копиям нужно знать о клипе в один момент.
#[derive(Clone)]
pub(in crate::engine) struct CopiesMoment {
    /// От начала клипа.
    pub(in crate::engine) at: Time,
    /// Длина клипа.
    pub(in crate::engine) length: Time,
    /// Чужая фигура, по которой стоять. `None` — её не выбрали.
    pub(in crate::engine) guide: Option<Arc<Guide>>,
}

/// Вид копий в такой момент, пока движения и зоны их не тронули.
pub(in crate::engine) fn look_at(copies: &Copies, moment: CopiesMoment) -> CopiesLook {
    let CopiesMoment { at, length, guide } = moment;
    let number = |knob| f64::from(copies.number_at(knob, at));
    let vector = |knob| {
        let MaskVector { x, y } = copies.vector_at(knob, at);
        [x, y].map(f64::from)
    };
    let share = |knob| number(knob) / 100.0;
    let whole = |knob| number(knob).round().max(0.0) as u32;
    let (count, arrangement) = match (copies.arrange_at(at), guide) {
        (CopiesArrange::Path, Some(guide)) => (
            whole(Knob::Count),
            Arrangement::Along {
                guide,
                slide: share(Knob::Slide),
                turns_along: copies.flag_at(Knob::Along, at),
            },
        ),
        (CopiesArrange::Fill, Some(guide)) => {
            let spacing = vector(Knob::Spacing);
            let arrangement = Arrangement::inside(guide, spacing);
            (arrangement.usual_count(), arrangement)
        }
        // Фигуру ещё не выбрали: клип стоит один на своём месте.
        (CopiesArrange::Path | CopiesArrange::Fill, None) => {
            let spacing = [0.0; 2];
            (
                1,
                Arrangement::Grid {
                    columns: 1,
                    spacing,
                },
            )
        }
        (CopiesArrange::Grid, _) => {
            let (columns, rows) = (whole(Knob::Columns).max(1), whole(Knob::Rows));
            let spacing = vector(Knob::Spacing);
            let grid = Arrangement::Grid { columns, spacing };
            (columns.saturating_mul(rows), grid)
        }
        (CopiesArrange::Circle, _) => (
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
        formulas: CopyFormulas {
            offset: formula_at(copies, Knob::EachShift, (at, length)),
            turn: formula_at(copies, Knob::EachTurn, (at, length)),
            size: formula_at(copies, Knob::EachSize, (at, length)),
            opacity: formula_at(copies, Knob::EachOpacity, (at, length)),
        },
        waves: Vec::new(),
        zones: Vec::new(),
    }
}

fn engine_zone(zone: &Zone) -> CopyZone {
    let pair = |place: MaskVector| [place.x, place.y].map(f64::from);
    CopyZone {
        outline: match zone.shape {
            ZoneShape::Circle { .. } => ZoneOutline::Ellipse,
            ZoneShape::Box { .. } => ZoneOutline::Box,
        },
        place: pair(zone.place),
        reach: pair(zone.reach()),
        soft: f64::from(zone.soft),
        is_outside: zone.is_outside,
        look: CopyLook {
            offset: pair(zone.shift),
            turn_degrees: f64::from(zone.turn_degrees),
            size: f64::from(zone.size),
            opacity: f64::from(zone.opacity),
        },
        paint: zone.color.unwrap_or([0.0; 4]),
    }
}

/// Формула ручки, у которой каждая копия получает своё значение. `None` — оно у всех одно.
fn formula_at(copies: &Copies, knob: Knob, (at, length): (Time, Time)) -> Option<CopyFormula> {
    let told = copies.per_copy_at(knob, at, length)?;
    let (limits, unit) = match knob.knob().kind() {
        KnobKind::Number(number) => {
            let share = if number.unit() == Unit::Percent {
                0.01
            } else {
                1.0
            };
            (number.limits(), share)
        }
        KnobKind::Vector(vector) => (vector.limits(), 1.0),
        _ => return None,
    };
    let lanes = told.lanes.into_iter().map(|lane| match lane {
        model_lead::CopyLane::Index => CopyLane::Index,
        model_lead::CopyLane::Count => CopyLane::Count,
        model_lead::CopyLane::Same(number) => CopyLane::Same(number),
    });
    let courses = told.courses.into_iter().map(|course| CopyCourse {
        from: course.from,
        step: course.step,
        samples: course.samples,
    });
    Some(CopyFormula {
        formula: told.formula,
        lanes: lanes.collect(),
        courses: courses.collect(),
        limits: [limits.least, limits.most],
        unit,
    })
}
