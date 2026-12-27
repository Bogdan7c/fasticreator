//! Правка скорости клипа вместе с его звуком: у пары одна кривая, иначе губы разойдутся со
//! словами.
use super::EditorCommand;
use crate::model::{
    ids::ClipId,
    project::{Clip, ClipMotion, ClipPace, GapPolicy, LinkPolicy, Project, Speed},
    speed_curve::{SPEED_RANGE, SpeedCurve},
    time::Time,
};

/// Клип и те его пары, которые до сих пор шли с ним шаг в шаг.
pub fn paced_together(document: &Project, clip: &Clip, links: LinkPolicy) -> Vec<ClipId> {
    let mut clips = vec![clip.id()];
    if links.keeps_partners() {
        clips.extend(
            document
                .linked_partners(clip.id())
                .into_iter()
                .filter(|id| {
                    document
                        .clip(*id)
                        .is_some_and(|partner| partner.shares_pace_with(clip))
                }),
        );
    }
    clips
}

pub fn set_speed(
    document: &Project,
    clip: &Clip,
    speed: &SpeedCurve,
    gap: GapPolicy,
    links: LinkPolicy,
) -> EditorCommand {
    let paces = paced_together(document, clip, links)
        .into_iter()
        .map(|clip| ClipPace {
            clip,
            speed: speed.clone(),
        });
    EditorCommand::SetClipSpeeds {
        paces: paces.collect(),
        gap,
        links,
    }
}

/// Новая точка там, где на таймлайне стоит `at`. `None` — ближе `gap` уже есть точка или край
/// клипа.
pub fn with_point_shown_at(clip: &Clip, at: Time, gap: Time) -> Option<SpeedCurve> {
    let source = clip.source_time_at(at);
    let near = |other: Time| (other.ticks() - source.ticks()).abs() < gap.ticks();
    let material = clip.source_range();
    let taken = clip.speed().points().iter().any(|point| near(point.at));
    if taken || near(material.start()) || near(material.end()) {
        return None;
    }
    clip.speed().with_point(source)
}

/// Сторона перехода во времени материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RampSide {
    Before,
    After,
}

/// За что на линии скорости взялась рука.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpeedGrip {
    /// Участок с одной скоростью: тянут вверх и вниз.
    Section(usize),
    /// Точка смены скорости: тянут влево и вправо.
    Point(usize),
    /// Край перехода: чем дальше от точки, тем плавнее.
    Ramp(usize, RampSide),
}

/// На сколько рука ушла от места, где взялась.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GripShift {
    /// Вдоль таймлайна.
    pub time: Time,
    /// Во сколько раз быстрее просит рука.
    pub times: f64,
}

/// Кривая клипа, у которого `grip` увели на `shift`. `clip` — каким он был до протяжки, `gap` —
/// ближе друг к другу и к краям клипа точки не подходят.
///
/// Точка и края перехода остаются под рукой, хотя длина клипа при этом меняется.
pub fn dragged_curve(clip: &Clip, grip: SpeedGrip, shift: GripShift, gap: Time) -> SpeedCurve {
    let curve = clip.speed();
    let material = clip.source_range();
    let wanted = |from: Time| {
        let shown = clip.timeline_time_of(from).ticks() + shift.time.ticks();
        shown - clip.start().ticks()
    };
    match grip {
        SpeedGrip::Section(section) => {
            let Some(speed) = curve.section_speed(section) else {
                return curve.clone();
            };
            curve.with_section_speed(section, handy_speed(speed, shift.times))
        }
        SpeedGrip::Point(point) => {
            let Some(at) = curve.points().get(point).map(|point| point.at) else {
                return curve.clone();
            };
            if shift.time == Time::ZERO {
                return curve.clone();
            }
            let inside = |at: i64| {
                let (low, high) = (
                    material.start().ticks() + gap.ticks(),
                    material.end().ticks() - gap.ticks(),
                );
                Time::from_ticks(at.clamp(low, high.max(low)))
            };
            let moved = |at: i64| curve.with_point_at(point, inside(at), gap);
            let place = |at: i64| {
                let curve = moved(at);
                let at = curve.points()[point].at;
                offset_of(clip, &curve, at)
            };
            let range = (material.start().ticks(), material.end().ticks());
            moved(nearest(range, wanted(at), place))
        }
        SpeedGrip::Ramp(point, side) => {
            let (Some(here), Some((start, end))) =
                (curve.points().get(point), curve.ramp_span(point))
            else {
                return curve.clone();
            };
            if shift.time == Time::ZERO {
                return curve.clone();
            }
            let room = ramp_room(clip, point, side);
            let with_reach = |reach: i64| {
                let mut ramp = here.ramp;
                match side {
                    RampSide::Before => ramp.before = Time::from_ticks(reach),
                    RampSide::After => ramp.after = Time::from_ticks(reach),
                }
                curve.with_ramp(point, ramp)
            };
            let edge = |reach: i64| match side {
                RampSide::Before => Time::from_ticks(here.at.ticks() - reach),
                RampSide::After => Time::from_ticks(here.at.ticks() + reach),
            };
            let taken = match side {
                RampSide::Before => start,
                RampSide::After => end,
            };
            let place = |reach: i64| offset_of(clip, &with_reach(reach), edge(reach));
            with_reach(nearest((0, room.ticks()), wanted(taken), place))
        }
    }
}

/// Сколько материала есть у края перехода: до соседнего перехода и до края клипа.
fn ramp_room(clip: &Clip, point: usize, side: RampSide) -> Time {
    let curve = clip.speed();
    let at = curve.points()[point].at.ticks();
    let material = clip.source_range();
    let neighbour = match side {
        RampSide::Before => point.checked_sub(1),
        RampSide::After => Some(point + 1),
    };
    let ramp = neighbour.and_then(|index| curve.ramp_span(index));
    let room = match side {
        RampSide::Before => {
            let start = ramp.map_or(0, |(_, end)| end.ticks());
            at - start.max(material.start().ticks())
        }
        RampSide::After => {
            let end = ramp.map_or(i64::MAX, |(start, _)| start.ticks());
            end.min(material.end().ticks()) - at
        }
    };
    Time::from_ticks(room.max(0))
}

/// Где от начала клипа виден момент материала, если клип пойдёт по `curve`.
fn offset_of(clip: &Clip, curve: &SpeedCurve, source: Time) -> i64 {
    let material = clip.source_range();
    let passed = match clip.motion() {
        ClipMotion::Reverse => curve.length_between(source, material.end()),
        ClipMotion::Forward | ClipMotion::Hold => curve.length_between(material.start(), source),
    };
    passed.ticks()
}

/// Число из `range`, при котором `place` ближе всего к `wanted`. Чем дальше число, тем дальше
/// и место, но в какую сторону — зависит от направления клипа.
fn nearest(range: (i64, i64), wanted: i64, place: impl Fn(i64) -> i64) -> i64 {
    let (mut low, mut high) = range;
    let rising = place(low) <= place(high);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if (place(middle) <= wanted) == rising {
            low = middle;
        } else {
            high = middle;
        }
    }
    let miss = |at: i64| (place(at) - wanted).abs();
    if miss(low) <= miss(high) { low } else { high }
}

/// Скорость в `times` раз больше прежней, округлённая до двух значащих цифр: `1.3`, `0.35`.
/// Рядом с обычной скоростью линия к ней прилипает.
fn handy_speed(speed: Speed, times: f64) -> Speed {
    /// Во сколько раз можно промахнуться мимо единицы.
    const NORMAL_PULL: f64 = 1.06;
    if times == 1.0 {
        return speed;
    }
    let (slowest, fastest) = (*SPEED_RANGE.start(), *SPEED_RANGE.end());
    let wanted = (speed.ratio().as_f64() * times).clamp(f64::from(slowest), f64::from(fastest));
    if (1.0 / NORMAL_PULL..=NORMAL_PULL).contains(&wanted) {
        return Speed::NORMAL;
    }
    let digit = 10.0_f64.powf(wanted.log10().floor() - 1.0);
    Speed::from_multiplier(((wanted / digit).round() * digit) as f32).unwrap_or(speed)
}

#[cfg(test)]
#[path = "speed_edit_tests.rs"]
mod tests;
