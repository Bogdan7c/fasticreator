//! Место клипа в кадре и то, что у него своё в другом формате кадра.
//!
//! Монтаж у всех форматов один. Место в новом формате редактор считает сам, а здесь лежит только то, что
//! человек поправил руками.
use crate::model::weight::weighs;
use crate::model::{
    clip_style::{ClipStyle, StyleEdit},
    difference::{Detail, Property},
    inherit::{Inherit, Way, pick},
    keyframe::{ClipKeyframes, StyleParameter},
    mask::MaskVector,
    pivot::PivotSpot,
    text::TextRoom,
    time::Time,
};
use property::Id;
use std::collections::{BTreeMap, BTreeSet};

/// Что из места клипа меняют отдельно: поправленный размер не мешает месту считаться дальше.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlacePart {
    Position,
    Size,
    Rotation,
    Crop,
    /// Виден ли клип в этом формате.
    Shown,
    /// Сколько места у строк титра.
    Room,
}

essence::essence! {
    enum PlacePart { Position, Size, Rotation, Crop, Shown, Room }
}

impl PlacePart {
    /// Чем часть называется, когда она стала своей или снова общей.
    fn properties(self) -> Vec<Property> {
        match self {
            Self::Shown => vec![Property::Field("is_shown")],
            Self::Room => vec![Property::Field("room")],
            Self::Position | Self::Size | Self::Rotation | Self::Crop => {
                let knobs = self.parameters().iter();
                knobs
                    .map(|parameter| Property::Knob(parameter.described().knob().id()))
                    .collect()
            }
        }
    }
    pub const ALL: [Self; 6] = [
        Self::Position,
        Self::Size,
        Self::Rotation,
        Self::Crop,
        Self::Shown,
        Self::Room,
    ];

    /// Часть, к которой относится ручка. `None` — ручка не о месте: она у всех форматов общая.
    pub fn of(parameter: StyleParameter) -> Option<Self> {
        let parts = Self::ALL.into_iter();
        parts
            .into_iter()
            .find(|part| part.parameters().contains(&parameter))
    }

    /// Числовые ручки этой части.
    const fn parameters(self) -> &'static [StyleParameter] {
        match self {
            Self::Position => &[StyleParameter::PositionX, StyleParameter::PositionY],
            Self::Size => &[StyleParameter::Scale, StyleParameter::ScaleY],
            Self::Rotation => &[StyleParameter::Rotation],
            Self::Crop => &[
                StyleParameter::CropLeft,
                StyleParameter::CropRight,
                StyleParameter::CropTop,
                StyleParameter::CropBottom,
            ],
            Self::Shown | Self::Room => &[],
        }
    }
}

/// Где клип стоит, какого он размера и виден ли.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    /// Из вида здесь важно только место: остальное у форматов общее.
    pub style: ClipStyle,
    pub keyframes: ClipKeyframes,
    pub is_shown: bool,
    /// `None` — клип не титр.
    pub room: Option<TextRoom>,
}

essence::essence! {
    struct Placement { style, keyframes, is_shown, room }
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            style: ClipStyle::default(),
            keyframes: ClipKeyframes::default(),
            is_shown: true,
            room: None,
        }
    }
}

impl Placement {
    /// Берёт часть `part` у другого места вместе с ключами и связями.
    pub(crate) fn take(&mut self, part: PlacePart, from: &Self) {
        for parameter in part.parameters() {
            parameter.write(&mut self.style, parameter.read(&from.style));
        }
        match part {
            PlacePart::Position => {
                self.style.pivot = from.style.pivot;
                self.style.separate_axes = from.style.separate_axes;
                self.keyframes.take_place(&from.keyframes);
            }
            PlacePart::Size => {
                self.style.uniform_scale = from.style.uniform_scale;
                // Размер, который дал родитель, бывает и больше предела: обе оси ограничивают вместе, иначе файл вернул бы
                // другое место.
                let (across, down) = (from.style.scale_x(), from.style.scale_y());
                self.style.set_scale_axes(across, down);
            }
            // Края подрезки ставятся вместе: по одному они упирались бы в прежнее место соседа.
            PlacePart::Crop => self.style.crop = from.style.crop,
            PlacePart::Shown => self.is_shown = from.is_shown,
            PlacePart::Room => self.room = from.room,
            PlacePart::Rotation => {}
        }
        self.keyframes.take(part.parameters(), &from.keyframes);
    }

    pub fn has_same(&self, part: PlacePart, other: &Self) -> bool {
        // Сравниваются два пустых места, в которых есть только эта часть.
        let only = |place: &Self| {
            let mut alone = Self::default();
            alone.take(part, place);
            alone
        };
        only(self) == only(other)
    }

    pub(crate) fn change_keyframes(&mut self, change: impl FnOnce(&mut ClipKeyframes)) {
        change(&mut self.keyframes);
    }
}

/// Как клип встаёт в кадр другого формата.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Съёмка на весь кадр снова закрывает кадр, титр и плашка держатся за свой край.
    #[default]
    Auto,
    /// Закрывает кадр целиком, лишнее уходит за край.
    Fill,
    /// Видно целиком, по краям остаётся место.
    Whole,
    /// Держится за край, угол или середину свободного места.
    Hold(PivotSpot),
}

essence::essence! {
    enum Fit { Auto, Fill, Whole, Hold(part) }
}

/// Что у клипа своё в одном формате.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnPlace {
    pub fit: Fit,
    parts: BTreeSet<PlacePart>,
    place: Placement,
}

essence::essence! {
    struct OwnPlace { fit, parts, place }
}

impl OwnPlace {
    /// Что своё стало другим. Часть, которую взяли в руки или вернули на посчитанное место, названа всеми своими
    /// ручками: посчитанного места здесь не знают.
    fn changed_since(&self, before: &Self, detail: Detail) -> BTreeSet<Property> {
        let Self { fit, parts, place } = self;
        let retaken = parts.symmetric_difference(&before.parts);
        let mut changed: BTreeSet<_> = retaken.flat_map(|part| part.properties()).collect();
        changed.extend((*fit != before.fit).then_some(Property::Field("fit")));
        let was = &before.place.style;
        let looks = match detail {
            Detail::Report => place.style.edits_since(was),
            Detail::Writes => place.style.settled_on(was).edits_since(was),
        };
        changed.extend(looks.iter().map(StyleEdit::property));
        changed.extend(
            place
                .keyframes
                .changed_since(&before.place.keyframes, detail),
        );
        let shown = (place.is_shown != before.place.is_shown).then_some(PlacePart::Shown);
        let room = (place.room != before.place.room).then_some(PlacePart::Room);
        let rest = shown.into_iter().chain(room);
        changed.extend(rest.flat_map(PlacePart::properties));
        changed
    }
    /// Своё место из файла проекта.
    pub(crate) fn restored(fit: Fit, parts: BTreeSet<PlacePart>, place: &Placement) -> Self {
        let mut own = Self {
            fit,
            ..Self::default()
        };
        for part in parts {
            own.keep(part, place);
        }
        own
    }

    pub fn parts(&self) -> impl Iterator<Item = PlacePart> {
        self.parts.iter().copied()
    }

    pub fn has(&self, part: PlacePart) -> bool {
        self.parts.contains(&part)
    }

    /// Действуют только части из [`OwnPlace::parts`].
    pub const fn place(&self) -> &Placement {
        &self.place
    }

    pub(crate) fn keep(&mut self, part: PlacePart, place: &Placement) {
        self.parts.insert(part);
        self.place.take(part, place);
    }

    pub(crate) fn forget(&mut self, part: PlacePart) {
        if self.parts.remove(&part) {
            self.place.take(part, &Placement::default());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.fit == Fit::Auto && self.parts.is_empty()
    }
}

/// Клип, показанный в другом формате: откуда он взялся. Есть только у документа для показа.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fitted {
    pub(crate) format: Id,
    /// Место в основном кадре.
    pub(crate) base: Placement,
    /// Место, которое посчитал редактор.
    pub(crate) auto: Placement,
    /// Место на экране: посчитанное и поверх него своё.
    pub(crate) shown: Placement,
    pub(crate) refit: Refit,
}

essence::essence! {
    struct Fitted { format, base, auto, shown, refit }
}

/// Своё у клипа во всех форматах.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FramePlaces {
    own: BTreeMap<Id, OwnPlace>,
    pub(crate) fitted: Option<Box<Fitted>>,
}

essence::essence! {
    struct FramePlaces { own, fitted }
}

/// Место, которое поправил один, и место, которое поправил другой: каждая часть и каждая её ручка сходятся порознь.
impl Inherit for OwnPlace {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let parts = PlacePart::ALL.into_iter().filter(|part| {
            let [own, then, now] = [self, then, now].map(|place| place.parts.contains(part));
            if own == then { now } else { own }
        });
        let place = Placement {
            style: self
                .place
                .style
                .inherited(&then.place.style, &now.place.style, way),
            keyframes: self.place.keyframes.inherited(
                &then.place.keyframes,
                &now.place.keyframes,
                way,
            ),
            is_shown: pick(
                &self.place.is_shown,
                &then.place.is_shown,
                &now.place.is_shown,
            ),
            room: pick(&self.place.room, &then.place.room, &now.place.room),
        };
        Self::restored(
            pick(&self.fit, &then.fit, &now.fit),
            parts.collect(),
            &place,
        )
    }
}

impl Inherit for FramePlaces {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        if way == Way::Look {
            return pick(self, then, now);
        }
        let formats: BTreeSet<Id> = [self, then, now]
            .into_iter()
            .flat_map(|places| places.own.keys().copied())
            .collect();
        let nothing = OwnPlace::default();
        let own = formats.into_iter().filter_map(|format| {
            let [own, then, now] =
                [self, then, now].map(|places| places.own(format).unwrap_or(&nothing));
            let merged = own.inherited(then, now, way);
            (!merged.is_empty()).then_some((format, merged))
        });
        Self::restored(own.collect())
    }
}

impl FramePlaces {
    /// Что у клипа стало другим в каждом из форматов.
    pub(crate) fn changed_since(&self, before: &Self, detail: Detail) -> Vec<(Id, Vec<Property>)> {
        let formats: BTreeSet<Id> = self.own.keys().chain(before.own.keys()).copied().collect();
        let nothing = OwnPlace::default();
        let changed = formats.into_iter().map(|format| {
            let [now, was] = [self, before].map(|places| places.own(format).unwrap_or(&nothing));
            (format, now.changed_since(was, detail).into_iter().collect())
        });
        changed.collect()
    }

    /// Берёт у `now` своё в выбранных форматах: в каждом целиком.
    pub(crate) fn take(&mut self, now: &Self, is_wanted: impl Fn(Id) -> bool) {
        let formats: BTreeSet<Id> = self.own.keys().chain(now.own.keys()).copied().collect();
        for format in formats.into_iter().filter(|format| is_wanted(*format)) {
            match now.own.get(&format) {
                Some(own) => self.own.insert(format, own.clone()),
                None => self.own.remove(&format),
            };
        }
    }

    pub(crate) fn restored(own: BTreeMap<Id, OwnPlace>) -> Self {
        Self { own, fitted: None }
    }

    pub fn own(&self, format: Id) -> Option<&OwnPlace> {
        self.own.get(&format)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Id, &OwnPlace)> {
        self.own.iter().map(|(format, own)| (*format, own))
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.own.is_empty()
    }

    /// Меняет своё в формате. Опустевшее забывается.
    pub(crate) fn change(&mut self, format: Id, change: impl FnOnce(&mut OwnPlace)) {
        let mut own = self.own.remove(&format).unwrap_or_default();
        change(&mut own);
        if !own.is_empty() {
            self.own.insert(format, own);
        }
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(Id) -> bool) {
        self.own.retain(|format, _| keep(*format));
    }

    /// Время ключей сменилось: своё едет вместе с клипом. Так половинки разрезанного клипа сохраняют и
    /// общее место, и своё у каждого формата.
    pub(crate) fn change_keyframes(&mut self, change: impl Fn(&mut ClipKeyframes)) {
        for own in self.own.values_mut() {
            own.place.change_keyframes(&change);
        }
        if let Some(fitted) = &mut self.fitted {
            for place in [&mut fitted.base, &mut fitted.auto, &mut fitted.shown] {
                place.change_keyframes(&change);
            }
        }
    }

    /// Останавливает движение на том, что видно в момент `local`.
    pub(crate) fn freeze_at(&mut self, local: Time) {
        let freeze = |place: &mut Placement| {
            place.style = place.keyframes.evaluate_style(&place.style, local);
            place.keyframes = ClipKeyframes::default();
        };
        for own in self.own.values_mut() {
            freeze(&mut own.place);
        }
        if let Some(fitted) = &mut self.fitted {
            for place in [&mut fitted.base, &mut fitted.auto, &mut fitted.shown] {
                freeze(place);
            }
        }
    }
}

/// Перевод места из основного кадра в другой: рост и сдвиг, одинаковые у всей связки клипов.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Refit {
    pub(crate) growth: f32,
    pub(crate) shift: MaskVector,
}

essence::essence! {
    struct Refit { growth, shift }
}

impl Refit {
    pub(crate) const NONE: Self = Self {
        growth: 1.0,
        shift: MaskVector::ZERO,
    };

    pub(crate) fn point(self, place: MaskVector) -> MaskVector {
        place.times(self.growth).plus(self.shift)
    }

    pub(crate) fn back(self) -> Self {
        let growth = 1.0 / self.growth;
        Self {
            growth,
            shift: self.shift.times(-growth),
        }
    }

    pub(crate) fn place(self, from: &Placement) -> Placement {
        let mut place = from.clone();
        // Место отсчитано от точки вращения, а она меряется самим клипом и не растёт.
        let pivot = from.style.pivot.times(self.growth - 1.0);
        let refit = Self {
            shift: self.shift.plus(pivot),
            ..self
        };
        let stands = refit.point(MaskVector::new(from.style.pos_x, from.style.pos_y));
        (place.style.pos_x, place.style.pos_y) = (stands.x, stands.y);
        place.style.scale *= self.growth;
        place.style.scale_y *= self.growth;
        place.keyframes.refit(refit);
        place
    }
}

weighs!(FramePlaces {
    heap: [own, fitted],
    lists: [],
    plain: [],
    shared: [],
});
weighs!(OwnPlace {
    heap: [place],
    lists: [parts],
    plain: [fit],
    shared: [],
});
weighs!(Fitted {
    heap: [base, auto, shown],
    lists: [],
    plain: [format, refit],
    shared: [],
});
weighs!(Placement {
    heap: [style, keyframes],
    lists: [],
    plain: [is_shown, room],
    shared: [],
});
