//! Ключи вида клипа: числовые ручки и путь по кадру.
//!
//! Место клипа — одна ручка, поэтому обычно анимирован путь. Тот, кто развёл оси, получает вместо
//! него две числовые дорожки; одновременно путь и дорожки осей не живут.
use super::{
    CropEdges, KeyframeError, KeyframeTrack, MotionPath, ParameterTracks, Retime, StyleParameter,
    axes::{self, Axes},
    settled,
};
use crate::model::difference::{Detail, Property};
use crate::model::wanted::Wanted;
use crate::model::weight::weighs;
use crate::model::{
    clip_style::ClipStyle, frame_place::Refit, inherit::inherits, knobs, lead::Lead,
    mask::MaskVector, time::Time,
};

/// Подрезка хранится долями, а в ручках и ключах живёт в процентах.
use super::PERCENT;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipKeyframes {
    numbers: ParameterTracks<StyleParameter>,
    path: MotionPath,
    /// Кто ведёт место клипа. У разведённых осей связи свои, среди числовых ручек.
    place_lead: Option<Lead>,
}

essence::essence! {
    struct ClipKeyframes { numbers, path, place_lead }
}

inherits!(ClipKeyframes { place_lead; numbers, path });

impl ClipKeyframes {
    /// Чьи ключи отличаются от `before`. Путь — одна ручка на обе оси.
    pub(in crate::model) fn changed_since(&self, before: &Self, detail: Detail) -> Vec<Property> {
        let id = |parameter: StyleParameter| parameter.described().knob().id();
        let mut changed = self.numbers.curves_since(&before.numbers, detail, id);
        let is_led_alike = self.place_lead == before.place_lead;
        if self.path == before.path && is_led_alike {
            return changed;
        }
        let (path, was) = (self.path.track(), before.path.track());
        if detail == Detail::Writes && is_led_alike && path.is_built_like(was) {
            let place = knobs::POSITION.id();
            let moments = self.path.moments_since(&before.path).into_iter();
            changed.extend(moments.map(|at| Property::Key("", place, at)));
        } else {
            changed.push(Property::Field("path"));
        }
        changed
    }

    /// Берёт у `now` выбранные кривые. Путь — одна ручка на обе оси, и ведущая у него тоже одна.
    pub(in crate::model) fn take_wanted(&mut self, now: &Self, wanted: Wanted<'_>) {
        let id = |parameter: StyleParameter| parameter.described().knob().id();
        self.numbers.take(&now.numbers, id, wanted);
        if wanted.has_field("path") {
            self.path = now.path.clone();
            self.place_lead.clone_from(&now.place_lead);
        } else {
            let place = knobs::POSITION.id();
            self.path
                .take(&now.path, |at| wanted.has(Property::Key("", place, at)));
        }
    }
}

impl ClipKeyframes {
    pub fn new(numbers: ParameterTracks<StyleParameter>, path: MotionPath) -> Self {
        Self {
            numbers,
            path,
            place_lead: None,
        }
    }

    /// То же, а место ведёт `lead`.
    #[must_use]
    pub fn with_place_lead(self, lead: Option<Lead>) -> Self {
        Self {
            place_lead: lead,
            ..self
        }
    }

    pub const fn place_lead(&self) -> Option<&Lead> {
        self.place_lead.as_ref()
    }

    pub(crate) const fn place_lead_mut(&mut self) -> &mut Option<Lead> {
        &mut self.place_lead
    }

    /// Связи числовых ручек.
    pub fn leads(&self) -> impl Iterator<Item = (StyleParameter, &Lead)> {
        self.numbers.leads()
    }

    pub fn lead(&self, parameter: StyleParameter) -> Option<&Lead> {
        self.numbers.lead(parameter)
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

    /// Решают ли за ручку ключи, свои или общие ключи пути, или та, что её ведёт.
    pub fn drives(&self, parameter: StyleParameter) -> bool {
        let is_place = StyleParameter::PLACE.contains(&parameter);
        let of_place = self.path.is_animated() || self.place_lead.is_some();
        self.numbers.moving().any(|moving| moving == parameter) || (is_place && of_place)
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

    /// Берёт у другого клипа ключи и связи ручек `parameters`.
    pub(crate) fn take(&mut self, parameters: &[StyleParameter], from: &Self) {
        for parameter in parameters {
            let track = from.numbers.track(*parameter).cloned();
            self.numbers.replace(*parameter, track.unwrap_or_default());
            self.numbers
                .set_lead(*parameter, from.numbers.lead(*parameter).cloned());
        }
    }

    /// Берёт у другого клипа путь по кадру и того, кто его ведёт.
    pub(crate) fn take_place(&mut self, from: &Self) {
        self.path.clone_from(&from.path);
        self.place_lead.clone_from(&from.place_lead);
    }

    /// Переносит место и размер в другой кадр.
    pub(crate) fn refit(&mut self, refit: Refit) {
        self.path.refit(refit);
        let moved = |parameter, value: f32| match parameter {
            StyleParameter::PositionX => value * refit.growth + refit.shift.x,
            StyleParameter::PositionY => value * refit.growth + refit.shift.y,
            StyleParameter::Scale | StyleParameter::ScaleY => value * refit.growth,
            _ => value,
        };
        let tracks: Vec<_> = self
            .numbers
            .iter()
            .map(|(parameter, track)| {
                (
                    parameter,
                    track.with_values(|key| moved(parameter, key.value)),
                )
            })
            .collect();
        for (parameter, track) in tracks {
            self.numbers.replace(parameter, track);
        }
    }

    pub(crate) fn window(&self, start: Time, end: Time) -> Self {
        Self {
            numbers: self.numbers.window(start, end),
            path: self.path.window(start, end),
            place_lead: self.place_lead.clone(),
        }
    }

    pub(crate) fn retime(&mut self, moved: &Retime<'_>) {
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
        if self.path.is_animated() || self.place_lead.is_some() {
            let own = MaskVector::new(constant.pos_x, constant.pos_y);
            let own = super::PathPoint::new(own, super::Bend::Corner);
            let track = Some(self.path.track());
            let lead = self.place_lead.as_ref();
            let place = settled(&knobs::POSITION, &own, track, lead, at).place();
            (style.pos_x, style.pos_y) = (place.x, place.y);
        }
        // Края подрезки ставятся вместе: по одному они упирались бы в прежнее место соседа.
        let mut crop = None;
        for parameter in self.numbers.moving() {
            let own = parameter.read(constant);
            let knob = parameter.described().knob();
            let value = self.numbers.settle(parameter, knob, &own, at);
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

weighs!(ClipKeyframes {
    heap: [numbers, path, place_lead],
    lists: [],
    plain: [],
    shared: [],
});
