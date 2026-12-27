//! Правка линии громкости рукой: что получится, если потянуть участок или точку.
use super::EditorCommand;
use crate::model::volume_scale;
use crate::model::{
    clip_style::StyleEdit,
    ids::ClipId,
    keyframe::{Keyframe, KeyframeParameter, KeyframeTrack, StyleParameter, TimeShift},
    project::VolumeLine,
    sound_mix::Volume,
    time::Time,
};

/// За что взялись. Номера — по порядку точек слева направо.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolumeGrip {
    /// Участок перед точкой с этим номером; последний идёт после всех точек.
    Section(usize),
    Point(usize),
}

/// Насколько рука ушла от места нажатия.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeShift {
    pub time: Time,
    /// Доля хода ползунка вверх.
    pub travel: f32,
}

/// Громкость, до которой дотянули. Около нуля децибел линия чуть прилипает.
pub fn raised(volume: Volume, travel: f32) -> Volume {
    if travel == 0.0 {
        return volume;
    }
    volume_scale::volume_at(volume_scale::share_of(volume) + travel)
}

/// Линия после протяжки. `length` — длина клипа, `frame` — ближе этого точки не сходятся.
pub fn dragged_line(
    before: &VolumeLine,
    grip: VolumeGrip,
    shift: VolumeShift,
    (length, frame): (Time, Time),
) -> VolumeLine {
    let track = match before {
        VolumeLine::Level(volume) => return VolumeLine::Level(raised(*volume, shift.travel)),
        VolumeLine::Keys(track) => track,
    };
    let keys = track.keys();
    let mut dragged = track.clone();
    // Громкость округляется до сотой децибела, а точка от разреза стоит где придётся. Руку вернули — значение прежнее.
    let lifted = |key: &Keyframe| {
        if shift.travel == 0.0 {
            return key.value;
        }
        raised(Volume::from_percent(key.value), shift.travel).percent()
    };
    let done = match grip {
        // Участок держится на точках по бокам: вместе с ним поднимаются обе.
        VolumeGrip::Section(section) => {
            let sides = [section.checked_sub(1), Some(section)];
            let mut sides = sides
                .into_iter()
                .flatten()
                .filter_map(|side| keys.get(side));
            sides.try_for_each(|key| dragged.upsert(key.at, lifted(key)))
        }
        VolumeGrip::Point(point) => keys.get(point).map_or(Ok(()), |key| {
            let beside = |index: Option<usize>| index.and_then(|index| keys.get(index));
            let least =
                beside(point.checked_sub(1)).map_or(0, |one| one.at.ticks() + frame.ticks());
            let most = beside(Some(point + 1))
                .map_or(length.ticks(), |one| one.at.ticks() - frame.ticks());
            let moved = key.at.ticks() + shift.time.ticks();
            // Между тесными соседями сдвинуться некуда: точка остаётся на месте.
            if least > most || shift.time == Time::ZERO {
                return dragged.upsert(key.at, lifted(key));
            }
            let at = Time::from_ticks(moved.clamp(least, most));
            dragged.shift_keys(&[key.at], TimeShift::between(key.at, at))?;
            dragged.upsert(at, lifted(key))
        }),
    };
    // Место между соседями свободно, а громкость — всегда число: отказать здесь нечему.
    done.map_or_else(|_| before.clone(), |()| VolumeLine::Keys(dragged))
}

/// Новая точка на линии. Сам звук от неё не меняется. `None` — точка там уже стоит.
pub fn with_point_at(line: &VolumeLine, at: Time) -> Option<VolumeLine> {
    let track = match line {
        VolumeLine::Level(volume) => {
            let mut track = KeyframeTrack::default();
            track.upsert(at, volume.percent()).ok()?;
            track
        }
        VolumeLine::Keys(keys) => {
            let mut track = keys.clone();
            track.mark(at).ok()?.then_some(track)?
        }
    };
    Some(VolumeLine::Keys(track))
}

/// Линия без точки. Без последней точки громкость одна и та же, какой была в ней.
pub fn without_point(line: &VolumeLine, point: usize) -> VolumeLine {
    let VolumeLine::Keys(track) = line else {
        return line.clone();
    };
    let Some(key) = track.keys().get(point) else {
        return line.clone();
    };
    let mut left = track.clone();
    match left.remove(key.at) {
        Ok(removed) if !left.is_animated() => {
            VolumeLine::Level(Volume::from_percent(removed.value))
        }
        Ok(_) => VolumeLine::Keys(left),
        Err(_) => line.clone(),
    }
}

/// Команды, после которых линия `before` клипа становится `after`. Называют они только сдвинутое: точка, которую тем
/// временем поправили в другом месте, остаётся на своей новой громкости.
pub fn commands_for_line(
    clip: ClipId,
    before: &VolumeLine,
    after: &VolumeLine,
) -> Vec<EditorCommand> {
    const VOLUME: StyleParameter = StyleParameter::Volume;
    let parameter = KeyframeParameter::Style(VOLUME);
    let level = match (before, after) {
        (VolumeLine::Level(_), VolumeLine::Level(volume)) => {
            let edits = vec![StyleEdit::Number(VOLUME, volume.percent().into())];
            return vec![EditorCommand::EditClipStyle { clip, edits }];
        }
        (VolumeLine::Keys(_), VolumeLine::Level(volume)) => Some(volume.percent().into()),
        (_, VolumeLine::Keys(_)) => None,
    };
    if let Some(value) = level {
        return vec![EditorCommand::StopClipAnimation {
            clip,
            parameter,
            value,
        }];
    }
    let put = |key: &Keyframe| EditorCommand::SetClipKeyframe {
        clip,
        parameter,
        at: key.at,
        value: key.value.into(),
    };
    let (before, after) = (before.keys(), after.keys());
    // Точек столько же, и порядок их прежний: сдвинутая узнаётся по месту в ряду.
    if before.len() == after.len() {
        let pairs = before.iter().zip(after);
        return pairs
            .flat_map(|(was, now)| {
                let moved = (was.at != now.at).then(|| EditorCommand::MoveClipKeyframes {
                    clip,
                    keys: vec![(parameter, was.at)],
                    by: TimeShift::between(was.at, now.at),
                });
                let louder = (was.value != now.value).then(|| put(now));
                moved.into_iter().chain(louder)
            })
            .collect();
    }
    let is_in = |keys: &[Keyframe], at: Time| keys.iter().any(|key| key.at == at);
    let gone = before.iter().filter(|key| !is_in(after, key.at));
    let gone = gone.map(|key| EditorCommand::DeleteClipKeyframe {
        clip,
        parameter,
        at: key.at,
    });
    let new = after.iter().filter(|key| !is_in(before, key.at));
    gone.chain(new.map(put)).collect()
}

#[cfg(test)]
#[path = "volume_edit_tests.rs"]
mod tests;
