//! Фигура: прямоугольник, круг, звезда и другие, нарисованные самим редактором.
//!
//! Ручки фигуры описаны тем же текстом, что и ручки эффектов, поэтому цвет, градиент, ключи, связи и
//! запись рукой достаются ей готовыми.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `kind` | Виды фигур и описания ручек |
//! | `look` | Фигура в один момент: контур, цвета, обводка, место |
mod kind;
mod look;

pub use kind::ShapeKind;
pub use look::{ShapeFill, ShapeForm, ShapeKnob};

use super::{
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit, changes_smoothly},
    mask::MaskVector,
    settings::FrameSize,
    time::Time,
};
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue};

/// Высота кадра, под которую подобраны заводские размеры.
const USUAL_FRAME: f32 = 1080.0;

/// Одна фигура со значениями ручек и их ключами.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    kind: ShapeKind,
    /// По значению на каждую ручку вида. Значения чужих ручек тоже хранятся: фигуру могут вернуть к
    /// прежнему виду.
    values: KnobValues,
    keyframes: KnobKeyframes,
}

/// Правка фигуры.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeEdit {
    /// Стать другим видом. Общие ручки остаются как были.
    Become(ShapeKind),
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Вернуть заводской вид вместе с анимацией; размер остаётся.
    Reset,
}

impl Shape {
    pub fn new(kind: ShapeKind) -> Self {
        Self::restored(kind, KnobValues::new(), KnobKeyframes::default())
    }

    /// Новая фигура того же вида на глаз в любом кадре: в 4K она вдвое больше, чем в 1080p.
    pub fn fitting(kind: ShapeKind, frame: FrameSize) -> Self {
        let mut shape = Self::new(kind);
        let ratio = frame.width().min(frame.height()) as f32 / USUAL_FRAME;
        if (ratio - 1.0).abs() < f32::EPSILON {
            return shape;
        }
        for knob in kind.knobs() {
            let is_measured = match knob.kind() {
                property::KnobKind::Number(number) => number.unit() == property::Unit::Pixels,
                property::KnobKind::Vector(vector) => vector.unit() == property::Unit::Pixels,
                _ => false,
            };
            if is_measured {
                let grown = knob.default().map(|part| (part * ratio).round());
                shape.set_constant(knob.id(), &grown);
            }
        }
        shape
    }

    /// Фигура, которую обвели мышью: её рамка — `size`, а хвост выноски растёт вместе с рамкой.
    pub fn drawn(kind: ShapeKind, frame: FrameSize, size: MaskVector) -> Self {
        let mut shape = Self::fitting(kind, frame);
        let usual = shape.own_size();
        for (knob, side) in ShapeKnob::SIZE.into_iter().zip([size.x, size.y]) {
            shape.set_constant(knob.id(), &side.into());
        }
        let tail = ShapeKnob::Tail.id();
        if let Some(&[x, y]) = shape.constant(tail).and_then(KnobValue::vector) {
            let (across, down) = (size.x / usual.x, size.y / usual.y);
            let grown = KnobValue::Vector2([(x * across).round(), (y * down).round()]);
            shape.set_constant(tail, &grown);
            let width = ShapeKnob::TailWidth.id();
            if let Some(own) = shape.constant(width).and_then(KnobValue::number) {
                shape.set_constant(width, &(own * across).round().into());
            }
        }
        shape
    }

    /// Значения из файла. Ручка без значения или со значением не своего вида получает заводское.
    pub fn restored(kind: ShapeKind, saved: KnobValues, keyframes: KnobKeyframes) -> Self {
        let mut values = saved;
        for knob in kind.knobs() {
            let known = values.get(&knob.id());
            let known = known.and_then(|value| knob.accepted(value));
            values.insert(knob.id(), known.unwrap_or_else(|| knob.default()));
        }
        Self {
            kind,
            values,
            keyframes,
        }
    }

    pub const fn kind(&self) -> ShapeKind {
        self.kind
    }

    /// Все хранимые значения, в том числе ручек других видов.
    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub fn knob(&self, key: Id) -> Option<&'static Knob> {
        self.kind.knob(key)
    }

    /// Меняются ли ручки со временем. Нет — достаточно посчитать их один раз.
    pub fn changes_over_time(&self) -> bool {
        self.keyframes.changes_over_time()
    }

    /// Постоянное значение ручки. `None` — такой ручки у вида нет.
    pub fn constant(&self, key: Id) -> Option<&KnobValue> {
        self.knob(key)?;
        self.values.get(&key)
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой ручки нет.
    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let knob = self.knob(key)?;
        let own = self.values.get(&key)?;
        Some(self.keyframes.settle(key, knob, own, at))
    }

    /// Ручки, которые сейчас на что-то влияют, в порядке показа.
    pub fn shown_knobs(&self, at: Time) -> Vec<&'static Knob> {
        let value_of = |knob: &Knob| {
            let value = self.value_at(knob.id(), at);
            value.unwrap_or_else(|| knob.default())
        };
        let knobs = self.kind.knobs();
        let shown = |knob: &&Knob| property::holds(knobs, knob.shown_when(), &value_of);
        knobs.iter().filter(shown).collect()
    }

    /// Анимированные ручки, которые у этого вида есть.
    pub fn animated_knobs(&self) -> impl Iterator<Item = Id> {
        let keys = self.keyframes.iter().map(|(key, _)| key);
        keys.filter(|key| self.knob(*key).is_some())
    }

    /// Ставит постоянное значение ручки. Чужая ручка и негодное значение ничего не меняют.
    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        if let Some(value) = self.knob(key).and_then(|knob| knob.accepted(value)) {
            self.values.insert(key, value);
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(knob, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        self.keyframes.change_knob(key, self.kind.knob(key), edit)
    }

    /// Есть ли у ручки ход между ключами.
    pub fn changes_smoothly(&self, key: Id) -> bool {
        self.knob(key).is_some_and(changes_smoothly)
    }

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        for key in moving {
            if let Some(value) = self.value_at(key, at) {
                self.set_constant(key, &value);
            }
        }
        self.keyframes = KnobKeyframes::default();
    }

    pub(crate) fn edit(&mut self, edit: ShapeEdit) {
        match edit {
            ShapeEdit::Become(kind) => {
                let values = std::mem::take(&mut self.values);
                let keyframes = std::mem::take(&mut self.keyframes);
                *self = Self::restored(kind, values, keyframes);
            }
            ShapeEdit::Values(values) => {
                for (key, value) in &values {
                    self.set_constant(*key, value);
                }
            }
            ShapeEdit::Reset => {
                let size = ShapeKnob::SIZE.map(ShapeKnob::id);
                self.keyframes.retain(|key| size.contains(&key));
                for knob in self.kind.knobs() {
                    if !size.contains(&knob.id()) {
                        self.values.insert(knob.id(), knob.default());
                    }
                }
            }
        }
    }

    /// Постоянный размер: от него считают, куда фигура растёт.
    pub(crate) fn own_size(&self) -> MaskVector {
        let [width, height] = ShapeKnob::SIZE.map(|knob| {
            let value = self.values.get(&knob.id());
            value.and_then(KnobValue::number).unwrap_or_default()
        });
        MaskVector::new(width, height)
    }
}

#[cfg(test)]
mod tests;
