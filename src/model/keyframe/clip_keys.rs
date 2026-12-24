//! Ключи вида клипа: числовые ручки и путь по кадру.
//!
//! Место клипа — одна ручка, поэтому обычно анимирован путь. Тот, кто развёл оси, получает вместо
//! него две числовые дорожки; одновременно путь и дорожки осей не живут.
use super::{
    CropEdges, KeyframeError, KeyframeTrack, MotionPath, ParameterTracks, StyleParameter,
    axes::{self, Axes},
    settled,
};
use crate::model::{clip_style::ClipStyle, knobs, mask::MaskVector, time::Time};

/// Подрезка хранится долями, а в ручках и ключах живёт в процентах.
use super::PERCENT;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipKeyframes {
    numbers: ParameterTracks<StyleParameter>,
    path: MotionPath,
}

impl ClipKeyframes {
    pub fn new(numbers: ParameterTracks<StyleParameter>, path: MotionPath) -> Self {
        Self { numbers, path }
    }

    pub const fn path(&self) -> &MotionPath {
        &self.path
    }

    pub(crate) const fn path_mut(&mut self) -> &mut MotionPath {
        &mut self.path
    }

    pub(crate) fn numbers_mut(&mut self) -> &mut ParameterTracks<StyleParameter> {
        &mut self.numbers
    }

    /// Дорожка числовой ручки. Анимированный путь виден здесь только через [`Self::drives`].
    pub fn track(&self, parameter: StyleParameter) -> Option<&KeyframeTrack> {
        self.numbers.track(parameter)
    }

    pub fn iter(&self) -> impl Iterator<Item = (StyleParameter, &KeyframeTrack)> {
        self.numbers.iter()
    }

    pub fn is_animated(&self) -> bool {
        self.numbers.is_animated() || self.path.is_animated()
    }

    /// Решают ли за ручку ключи: свои или общие ключи пути.
    pub fn drives(&self, parameter: StyleParameter) -> bool {
        let is_place = StyleParameter::PLACE.contains(&parameter);
        self.numbers.track(parameter).is_some() || (is_place && self.path.is_animated())
    }

    /// Разводит место на две дорожки. Движение остаётся прежним.
    pub(crate) fn separate_axes(&mut self) {
        if self.path.is_animated() {
            let tracks = axes::separated(&self.path);
            for (parameter, track) in StyleParameter::PLACE.into_iter().zip(tracks) {
                self.numbers.replace(parameter, track);
            }
            self.path = MotionPath::default();
        }
    }

    /// Собирает место обратно в одну ручку. Движение остаётся прежним. `still` — вид клипа без
    /// ключей: оттуда берётся ось, которая стояла.
    pub(crate) fn join_axes(&mut self, still: &ClipStyle) {
        let tracks = StyleParameter::PLACE.map(|parameter| self.numbers.track(parameter));
        if tracks.iter().all(Option::is_none) {
            return;
        }
        let still = StyleParameter::PLACE.map(|parameter| parameter.read(still));
        self.path = axes::joined(&Axes { tracks, still });
        for parameter in StyleParameter::PLACE {
            self.numbers.replace(parameter, KeyframeTrack::default());
        }
    }

    pub(crate) fn window(&self, start: Time, end: Time) -> Self {
        Self {
            numbers: self.numbers.window(start, end),
            path: self.path.window(start, end),
        }
    }

    pub(crate) fn retime(&mut self, moved: &impl Fn(Time) -> Time) {
        self.numbers.retime(moved);
        self.path.track_mut().retime(moved);
    }

    pub(crate) fn shift_right(&mut self, amount: Time) {
        self.numbers.shift_right(amount);
        self.path.track_mut().shift_right(amount);
    }

    pub(crate) fn validate_duration(&self, duration: Time) -> Result<(), KeyframeError> {
        self.numbers.validate_duration(duration)?;
        self.path.track().validate_duration(duration)
    }

    /// Вид клипа в момент `at`: постоянные свойства и значения анимированных.
    pub fn evaluate_style(&self, constant: &ClipStyle, at: Time) -> ClipStyle {
        let mut style = constant.clone();
        if self.path.is_animated() {
            let own = MaskVector::new(constant.pos_x, constant.pos_y);
            let own = super::PathPoint::new(own, super::Bend::Corner);
            let track = Some(self.path.track());
            let place = settled(&knobs::POSITION, &own, track, at).place();
            (style.pos_x, style.pos_y) = (place.x, place.y);
        }
        // Края подрезки ставятся вместе: по одному они упирались бы в прежнее место соседа.
        let mut crop = None;
        for (parameter, track) in self.numbers.iter() {
            let own = parameter.read(constant);
            let value = settled(parameter.described().knob(), &own, Some(track), at);
            match parameter.crop_edge() {
                Some(edge) => crop
                    .get_or_insert_with(|| CropEdges::of(constant))
                    .set(edge, value / PERCENT),
                None => parameter.write(&mut style, value),
            }
        }
        if let Some(crop) = crop {
            style.set_crop(crop.insets());
        }
        style
    }
}
