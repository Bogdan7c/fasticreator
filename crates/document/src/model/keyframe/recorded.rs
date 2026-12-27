//! Движение, снятое образцами, становится ключами: их столько, сколько нужно, чтобы разницы не было
//! видно, и каждый можно править.
//!
//! Так запись рукой не оставляет ключ на каждом кадре, а связь можно разорвать, не потеряв движения.
//! Кусок тянется от своего начала так далеко, как хватает одной кривой, и там встаёт следующий ключ.
//! Поэтому ключи сами приходятся на повороты и остановки.
use super::{
    Easing, KeyValue, Keyframe, KeyframeTrack, PathPoint,
    axes::{self, Arc},
    fit::{self, Samples, share_of},
    path_point::Whisker,
};
use crate::model::{mask::MaskVector, time::Time};
use property::KnobValue;

/// Составные значения сравниваются по четырём числам: больше не бывает ни у цвета, ни у вектора.
type Parts = [f32; 4];

/// Дорожка числовой ручки. `moments` идут по порядку, по одному на значение.
pub(crate) fn number_track(moments: &[Time], values: &[f32], tolerance: f32) -> KeyframeTrack {
    let parts: Vec<Parts> = values.iter().map(|value| [*value, 0.0, 0.0, 0.0]).collect();
    track(moments, values, &pieces(&parts, tolerance))
}

/// То же для ручки эффекта. Цвет и вектор идут плавно, а то, что нельзя смешать, меняется скачком.
/// Допуск — в единицах самого значения.
pub(crate) fn knob_track(
    moments: &[Time],
    values: &[KnobValue],
    tolerance: f32,
) -> KeyframeTrack<KnobValue> {
    let parts: Option<Vec<Parts>> = values.iter().map(parts_of).collect();
    let pieces = parts.map_or_else(|| jumps(values), |parts| pieces(&parts, tolerance));
    track(moments, values, &pieces)
}

/// Путь по кадру: дуги вместо ломаной.
pub(crate) fn path_track(
    moments: &[Time],
    places: &[MaskVector],
    tolerance: f32,
) -> KeyframeTrack<PathPoint> {
    // Половина допуска — дугам, половина остаётся сглаживанию стыков: оно тоже сдвигает путь.
    let arcs = greedy(places.len(), |from, to| {
        arc_through(&places[from..=to], tolerance / 2.0)
    });
    let arcs = smoothed(arcs, places, tolerance);
    let last = places.len().saturating_sub(1);
    let mut arriving = MaskVector::ZERO;
    let mut points = Vec::with_capacity(arcs.len() + 1);
    let mut pieces = Vec::with_capacity(arcs.len() + 1);
    for (index, arc) in arcs {
        points.push((index, PathPoint::free(places[index], arriving, arc.leaving)));
        pieces.push((index, arc.easing));
        arriving = arc.arriving;
    }
    if let Some(place) = places.last() {
        points.push((last, PathPoint::free(*place, arriving, MaskVector::ZERO)));
        pieces.push((last, Easing::default()));
    }
    let keys = points.into_iter().zip(pieces);
    let keys = keys.filter_map(|((index, value), (_, easing))| {
        let at = *moments.get(index)?;
        Some(Keyframe { at, value, easing })
    });
    KeyframeTrack::from_keys(keys.collect()).unwrap_or_default()
}

/// Дуги подобраны порознь, и на стыках путь чуть ломается. Стык выравнивается, если обе его дуги
/// после этого по-прежнему проходят образцы.
fn smoothed(
    mut arcs: Vec<(usize, Arc)>,
    places: &[MaskVector],
    tolerance: f32,
) -> Vec<(usize, Arc)> {
    let last = places.len().saturating_sub(1);
    for joint in 1..arcs.len() {
        let (from, middle) = (arcs[joint - 1].0, arcs[joint].0);
        let to = arcs.get(joint + 1).map_or(last, |(index, _)| *index);
        let (mut before, mut after) = (arcs[joint - 1].1, arcs[joint].1);
        (before.arriving, after.leaving) = in_line(before.arriving, after.leaving);
        if is_near(&before, &places[from..=middle], tolerance)
            && is_near(&after, &places[middle..=to], tolerance)
        {
            arcs[joint - 1].1 = before;
            arcs[joint].1 = after;
        }
    }
    arcs
}

/// Усы точки, через которую рука прошла не останавливаясь: на одной прямой, прежней длины. Резкий
/// поворот остаётся резким.
fn in_line(arriving: MaskVector, leaving: MaskVector) -> (MaskVector, MaskVector) {
    /// Косинус угла, после которого поворот считается намеренным: шестьдесят градусов.
    const SHARP: f32 = 0.5;
    let (back, forth) = (arriving.length(), leaving.length());
    if back <= f32::EPSILON || forth <= f32::EPSILON {
        return (arriving, leaving);
    }
    // Длинный ус весит больше: короткий подстраивается под него, и путь почти не сдвигается.
    let along = leaving.minus(arriving);
    let cosine = -(arriving.x * leaving.x + arriving.y * leaving.y) / (back * forth);
    let length = along.length();
    if cosine < SHARP || length <= f32::EPSILON {
        return (arriving, leaving);
    }
    let (x, y) = (along.x / length, along.y / length);
    (
        MaskVector::new(-x * back, -y * back),
        MaskVector::new(x * forth, y * forth),
    )
}

/// Дорожка на весь клип без ключей, которые повторяют соседа у самого края: до первого ключа и после
/// последнего ручка и так стоит.
pub(crate) fn without_idle_ends<V: KeyValue>(track: KeyframeTrack<V>) -> KeyframeTrack<V> {
    without_idle(track, |from, to| from == to)
}

/// То же для пути. Кольцо, которое вернулось туда, откуда вышло, — не стоянка.
pub(crate) fn path_without_idle_ends(track: KeyframeTrack<PathPoint>) -> KeyframeTrack<PathPoint> {
    let is_straight = |point: &PathPoint, side| point.whisker(side) == MaskVector::ZERO;
    without_idle(track, |from, to| {
        from.place() == to.place()
            && is_straight(from, Whisker::Leaving)
            && is_straight(to, Whisker::Arriving)
    })
}

fn without_idle<V: KeyValue>(
    track: KeyframeTrack<V>,
    is_idle: impl Fn(&V, &V) -> bool,
) -> KeyframeTrack<V> {
    let mut keys = track.keys();
    while let [first, second, ..] = keys
        && is_idle(&first.value, &second.value)
    {
        keys = &keys[1..];
    }
    while let [.., before, last] = keys
        && is_idle(&before.value, &last.value)
    {
        keys = &keys[..keys.len() - 1];
    }
    KeyframeTrack::from_keys(keys.to_vec()).unwrap_or(track)
}

/// Ведут ли такое значение рукой. Кривую и сетку меняют по точке, и плавного хода у них нет.
pub(crate) fn is_led_by_hand(value: &KnobValue) -> bool {
    parts_of(value).is_some()
}

fn parts_of(value: &KnobValue) -> Option<Parts> {
    let numbers = match value {
        KnobValue::Number(number) => return Some([*number, 0.0, 0.0, 0.0]),
        KnobValue::Color(color) => return Some(*color),
        other => other.vector()?,
    };
    let mut parts = Parts::default();
    for (part, number) in parts.iter_mut().zip(numbers) {
        *part = *number;
    }
    Some(parts)
}

/// Ключи по кускам: в начале каждого и в самом конце.
fn track<V: KeyValue>(
    moments: &[Time],
    values: &[V],
    pieces: &[(usize, Easing)],
) -> KeyframeTrack<V> {
    let last = values.len().saturating_sub(1);
    let end = (last, Easing::default());
    let is_still = pieces.len() == 1 && values.first() == values.last();
    let ends = (!is_still && last > 0).then_some(end);
    let keys = pieces.iter().copied().chain(ends);
    let keys = keys.filter_map(|(index, easing)| {
        Some(Keyframe {
            at: *moments.get(index)?,
            value: values.get(index)?.clone(),
            easing,
        })
    });
    // Времена идут по порядку, а значения взяты у самой ручки: отказа не бывает.
    KeyframeTrack::from_keys(keys.collect()).unwrap_or_default()
}

/// Каждая перемена — ключ, который стоит до следующего.
fn jumps(values: &[KnobValue]) -> Vec<(usize, Easing)> {
    let changed = (0..values.len()).filter(|index| {
        index
            .checked_sub(1)
            .is_none_or(|before| values[before] != values[*index])
    });
    changed.map(|index| (index, Easing::Hold)).collect()
}

fn pieces(values: &[Parts], tolerance: f32) -> Vec<(usize, Easing)> {
    greedy(values.len(), |from, to| {
        easing_through(&values[from..=to], tolerance)
    })
}

/// Режет `count` образцов на самые длинные куски, которым `fit` подбирает кривую. Соседние образцы
/// соединяются всегда.
fn greedy<P>(count: usize, fit: impl Fn(usize, usize) -> Option<P>) -> Vec<(usize, P)>
where
    P: Rough,
{
    let Some(last) = count.checked_sub(1) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut from = 0;
    if last == 0 {
        found.push((0, P::rough()));
    }
    while from < last {
        // Длина удваивается, пока кривой хватает, а потом граница ищется делением пополам.
        let mut best = (from + 1, fit(from, from + 1).unwrap_or_else(P::rough));
        let mut too_far = last + 1;
        let mut length = 2;
        while from + length <= last {
            let to = from + length;
            match fit(from, to) {
                Some(piece) => best = (to, piece),
                None => {
                    too_far = to;
                    break;
                }
            }
            length *= 2;
        }
        while best.0 + 1 < too_far {
            let middle = best.0 + (too_far - best.0) / 2;
            match fit(from, middle) {
                Some(piece) => best = (middle, piece),
                None => too_far = middle,
            }
        }
        found.push((from, best.1));
        from = best.0;
    }
    found
}

/// Кусок, который подходит всегда: прямая между двумя соседними образцами.
trait Rough {
    fn rough() -> Self;
}

impl Rough for Easing {
    fn rough() -> Self {
        Self::default()
    }
}

impl Rough for Arc {
    fn rough() -> Self {
        Self::straight(Easing::default())
    }
}

/// Плавность, с которой все части значения идут от первого образца к последнему.
fn easing_through(values: &[Parts], tolerance: f32) -> Option<Easing> {
    let (first, last) = (values.first()?, values.last()?);
    let is_near = |easing: Easing| {
        values.iter().enumerate().all(|(index, value)| {
            let share = index as f64 / (values.len() - 1).max(1) as f64;
            let share = easing.progress(share) as f32;
            (0..first.len()).all(|part| {
                let shown = first[part] + (last[part] - first[part]) * share;
                (shown - value[part]).abs() <= tolerance
            })
        })
    };
    if is_near(Easing::default()) {
        return Some(Easing::default());
    }
    // Ход подбирается по части, которая прошла больше всех; остальные обязаны идти вместе с ней.
    let way = |part: &usize| (last[*part] - first[*part]).abs();
    let main = (0..first.len()).max_by(|one, another| way(one).total_cmp(&way(another)))?;
    let samples: Samples<f32> = std::array::from_fn(|step| {
        between(values, step, |from, to, share| {
            from[main] + (to[main] - from[main]) * share
        })
    });
    let easing = fit::easing(&samples, tolerance)?;
    is_near(easing).then_some(easing)
}

fn arc_through(places: &[MaskVector], tolerance: f32) -> Option<Arc> {
    let samples: Samples<MaskVector> = std::array::from_fn(|step| {
        between(places, step, |from, to, share| {
            MaskVector::new(
                from.x + (to.x - from.x) * share,
                from.y + (to.y - from.y) * share,
            )
        })
    });
    let arc = axes::arc(&samples, tolerance)?;
    // Быстрая дрожь могла проскочить между образцами подбора.
    is_near(&arc, places, tolerance).then_some(arc)
}

/// Проходит ли дуга каждый из образцов.
fn is_near(arc: &Arc, places: &[MaskVector], tolerance: f32) -> bool {
    let (Some(first), Some(last)) = (places.first(), places.last()) else {
        return true;
    };
    places.iter().enumerate().all(|(index, place)| {
        let share = index as f64 / (places.len() - 1).max(1) as f64;
        arc.place(*first, *last, share).minus(*place).length() <= tolerance * 2.0
    })
}

/// Значение на шаге подбора: куски бывают любой длины, а подбор берёт образцы через равные доли.
fn between<T, R>(values: &[T], step: usize, blend: impl Fn(&T, &T, f32) -> R) -> R {
    let at = share_of(step) * (values.len() - 1) as f32;
    let index = (at.floor() as usize).min(values.len() - 1);
    let next = (index + 1).min(values.len() - 1);
    blend(&values[index], &values[next], at - index as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Тридцать образцов в секунду.
    fn moments(count: usize) -> Vec<Time> {
        let seconds = (0..count).map(|index| index as f64 / 30.0);
        seconds
            .map(|at| Time::try_from_secs_f64(at).unwrap())
            .collect()
    }

    fn farthest(track: &KeyframeTrack, moments: &[Time], values: &[f32]) -> f32 {
        let gaps = moments.iter().zip(values);
        gaps.map(|(at, value)| (track.evaluate(*at).unwrap() - value).abs())
            .fold(0.0, f32::max)
    }

    /// Плавный ход туда и обратно с остановкой: десять секунд записи — горсть ключей.
    #[test]
    fn a_smooth_move_becomes_a_few_keys() {
        let values: Vec<f32> = (0..300)
            .map(|index| match index {
                0..=99 => 50.0 - 50.0 * (index as f32 / 99.0 * std::f32::consts::PI).cos(),
                100..=199 => 100.0,
                _ => 100.0 - (index - 199) as f32,
            })
            .collect();
        let moments = moments(values.len());
        let track = number_track(&moments, &values, 0.5);
        assert!(
            (4..=7).contains(&track.keys().len()),
            "{}",
            track.keys().len()
        );
        assert!(farthest(&track, &moments, &values) <= 0.51);
    }

    /// Удар барабана не сглаживается, сколько бы тишины вокруг ни было.
    #[test]
    fn a_short_beat_is_not_lost() {
        let mut values = vec![0.0; 200];
        values[137] = 40.0;
        let moments = moments(values.len());
        let track = number_track(&moments, &values, 1.0);
        assert_eq!(track.evaluate(moments[137]), Some(40.0));
        assert!(track.keys().len() <= 5);
        assert!(farthest(&track, &moments, &values) <= 1.0);
    }

    #[test]
    fn a_still_knob_gets_one_key() {
        let track = number_track(&moments(90), &[7.0; 90], 0.1);
        assert_eq!(track.keys().len(), 1);
        assert!(!number_track(&[], &[], 0.1).is_animated());
        assert_eq!(number_track(&moments(1), &[3.0], 0.1).keys().len(), 1);
    }

    #[test]
    fn a_circle_is_a_smooth_path() {
        let places: Vec<MaskVector> = (0..=120)
            .map(|index| {
                let (sine, cosine) = (index as f32 / 120.0 * std::f32::consts::TAU).sin_cos();
                MaskVector::new(300.0 * cosine, 300.0 * sine)
            })
            .collect();
        let moments = moments(places.len());
        let track = path_track(&moments, &places, 1.0);
        assert!(
            (3..=8).contains(&track.keys().len()),
            "{}",
            track.keys().len()
        );
        for (at, place) in moments.iter().zip(&places) {
            let shown = track.evaluate(*at).unwrap().place();
            assert!(
                shown.minus(*place).length() <= 2.01,
                "{at:?}: {shown:?} и {place:?}"
            );
        }
    }

    #[test]
    fn colors_blend_and_switches_jump() {
        let red = |share: f32| KnobValue::Color([share, 0.0, 0.0, 1.0]);
        let colors: Vec<_> = (0..60).map(|index| red(index as f32 / 59.0)).collect();
        assert_eq!(knob_track(&moments(60), &colors, 0.01).keys().len(), 2);
        let flags: Vec<_> = (0..60).map(|index| KnobValue::Flag(index >= 20)).collect();
        let track = knob_track(&moments(60), &flags, 0.01);
        let kept: Vec<_> = track.keys().iter().map(|key| key.easing).collect();
        assert_eq!(kept[..2], [Easing::Hold; 2]);
        assert_eq!(
            track.evaluate(moments(60)[19]),
            Some(KnobValue::Flag(false))
        );
    }
}
