//! Правка линии громкости рукой: что получится, если потянуть участок или точку.
use crate::model::volume_scale;
use crate::model::{
    keyframe::{Keyframe, KeyframeTrack},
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
    let mut keys = track.keys().to_vec();
    let lift = |key: &mut Keyframe| {
        key.value = raised(Volume::from_percent(key.value), shift.travel).percent();
    };
    match grip {
        // Участок держится на точках по бокам: вместе с ним поднимаются обе.
        VolumeGrip::Section(section) => {
            let sides = [section.checked_sub(1), Some(section)];
            for index in sides.into_iter().flatten() {
                if let Some(key) = keys.get_mut(index) {
                    lift(key);
                }
            }
        }
        VolumeGrip::Point(point) => {
            let ticks = |index: Option<usize>| index.and_then(|index| keys.get(index));
            let least = ticks(point.checked_sub(1)).map_or(0, |key| key.at.ticks() + frame.ticks());
            let most =
                ticks(Some(point + 1)).map_or(length.ticks(), |key| key.at.ticks() - frame.ticks());
            if let Some(key) = keys.get_mut(point) {
                let moved = key.at.ticks() + shift.time.ticks();
                // Между тесными соседями сдвинуться некуда: точка остаётся на месте.
                if least <= most && shift.time != Time::ZERO {
                    key.at = Time::from_ticks(moved.clamp(least, most));
                }
                lift(key);
            }
        }
    }
    line_of(keys).unwrap_or_else(|| before.clone())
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
    let mut keys = line.keys().to_vec();
    if point >= keys.len() {
        return line.clone();
    }
    let removed = keys.remove(point);
    line_of(keys).unwrap_or(VolumeLine::Level(Volume::from_percent(removed.value)))
}

fn line_of(keys: Vec<Keyframe>) -> Option<VolumeLine> {
    let track = KeyframeTrack::from_keys(keys).ok()?;
    track.is_animated().then_some(VolumeLine::Keys(track))
}

#[cfg(test)]
#[path = "volume_edit_tests.rs"]
mod tests;
