//! Фигура: прямоугольник, круг, звезда, линия, стрелка и путь пера, нарисованные самим редактором.
//!
//! Ручки фигуры описаны тем же текстом, что и ручки эффектов, поэтому цвет, градиент, ключи, связи и
//! запись рукой достаются ей готовыми.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `kind` | Виды фигур и описания ручек |
//! | `pen` | Точки пути, поставленные рукой |
//! | `look` | Фигура в один момент: контур, цвета, обводка, место |
mod kind;
mod look;
mod pen;

pub use kind::{ShapeBuild, ShapeKind};
pub use look::{EndShifts, LineEnd, ShapeFill, ShapeForm, ShapeKnob, ShapeLineInk};
pub use pen::PenPath;

use super::{
    ids::ClipId,
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit, changes_smoothly},
    mask::MaskVector,
    settings::FrameSize,
    time::Time,
    tracking::Follow,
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
    /// Точки пути. Есть только у пути пера.
    path: Option<PenPath>,
    /// Предметы, за которыми едут концы линии: начало и конец.
    ties: [Option<Follow>; 2],
    /// Титры, которые фигура облегает; разрезанный титр — всеми своими кусками.
    wraps: Vec<Vec<ClipId>>,
}

/// Правка фигуры.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeEdit {
    /// Стать другим видом. Общие ручки остаются как были.
    Become(ShapeKind),
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Новые точки пути.
    Path(PenPath),
    /// Вернуть заводской вид вместе с анимацией; размер и место остаются.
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
        if let Some(path) = &shape.path {
            let grown = MaskVector::new(ratio, ratio);
            shape.path = Some(path.placed(|place| place.times(ratio), grown));
        }
        shape
    }

    /// Фигура, которую обвели мышью: её рамка — `size`, а хвост выноски растёт вместе с рамкой.
    pub fn drawn(kind: ShapeKind, frame: FrameSize, size: MaskVector) -> Self {
        let mut shape = Self::fitting(kind, frame);
        let usual = shape.own_area().size;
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

    /// Линия, которую провели мышью: места — от середины клипа.
    pub fn between(kind: ShapeKind, frame: FrameSize, from: MaskVector, to: MaskVector) -> Self {
        let mut shape = Self::fitting(kind, frame);
        for (end, place) in LineEnd::BOTH.into_iter().zip([from, to]) {
            shape.set_constant(end.knob().id(), &place.into());
        }
        shape
    }

    /// Путь, который поставили пером.
    pub fn penned(path: PenPath, is_closed: bool, frame: FrameSize) -> Self {
        let mut shape = Self::fitting(ShapeKind::Path, frame).with_path(path);
        shape.set_constant(ShapeKnob::Closed.id(), &KnobValue::Flag(is_closed));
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
            path: (kind.build() == ShapeBuild::Path).then(PenPath::usual),
            ties: [None; 2],
            wraps: Vec::new(),
        }
    }

    /// Та же фигура с точками пути. Остальным видам они ни к чему.
    #[must_use]
    pub fn with_path(mut self, path: PenPath) -> Self {
        self.path = (self.kind.build() == ShapeBuild::Path).then_some(path);
        self
    }

    /// Сдвигает линию или путь внутри клипа. У фигуры с шириной и высотой двигать нечего.
    pub(crate) fn shift(&mut self, by: MaskVector) {
        if self.kind.build() == ShapeBuild::Line {
            for end in LineEnd::BOTH {
                let knob = end.knob().id();
                if let Some(&[x, y]) = self.constant(knob).and_then(KnobValue::vector) {
                    self.set_constant(knob, &MaskVector::new(x, y).plus(by).into());
                }
            }
        }
        if let Some(path) = &self.path {
            let still = MaskVector::new(1.0, 1.0);
            self.path = Some(path.placed(|place| place.plus(by), still));
        }
    }

    /// Ставит середину линии в ноль. Отдаёт, где она была.
    pub fn centered(mut self) -> (Self, MaskVector) {
        let middle = self.own_area().center;
        self.shift(middle.times(-1.0));
        (self, middle)
    }

    #[must_use]
    pub const fn with_ties(mut self, ties: [Option<Follow>; 2]) -> Self {
        self.ties = ties;
        self
    }

    #[must_use]
    pub fn with_wraps(mut self, wraps: Vec<Vec<ClipId>>) -> Self {
        self.wraps = wraps;
        self
    }

    /// Титры, которые фигура облегает. Пусто — размер у неё свой. Звезде и многоугольнику текст не
    /// облечь: они держат прежний список на случай, если фигуру вернут.
    pub fn wraps(&self) -> &[Vec<ClipId>] {
        if self.kind.holds_text() {
            &self.wraps
        } else {
            &[]
        }
    }

    pub(crate) fn set_wraps(&mut self, wraps: Vec<Vec<ClipId>>) {
        self.wraps = wraps;
    }

    /// Правит куски каждого титра. Титр, от которого ничего не осталось, фигура забывает.
    pub(crate) fn change_wraps(&mut self, change: impl FnMut(&mut Vec<ClipId>)) {
        self.wraps.iter_mut().for_each(change);
        self.wraps.retain(|pieces| !pieces.is_empty());
    }

    pub const fn path(&self) -> Option<&PenPath> {
        self.path.as_ref()
    }

    /// За каким предметом едет конец линии. `None` — ни за каким или концов у фигуры нет.
    pub fn tie(&self, end: LineEnd) -> Option<&Follow> {
        let has_ends = self.kind.build() == ShapeBuild::Line;
        self.ties[end as usize].as_ref().filter(|_| has_ends)
    }

    pub const fn ties(&self) -> &[Option<Follow>; 2] {
        &self.ties
    }

    pub(crate) const fn tie_mut(&mut self, end: LineEnd) -> &mut Option<Follow> {
        &mut self.ties[end as usize]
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
        // Плашке по тексту размер задают отступы, а остальным отступы ни к чему.
        let unused: &[ShapeKnob] = match self.wraps().is_empty() {
            true => &[ShapeKnob::Padding],
            false => &ShapeKnob::SIZE,
        };
        let shown = |knob: &&Knob| {
            unused.iter().all(|unused| unused.id() != knob.id())
                && property::holds(knobs, knob.shown_when(), &value_of)
        };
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
                let mut values = std::mem::take(&mut self.values);
                let keyframes = std::mem::take(&mut self.keyframes);
                // Нетронутая ручка берёт заводское значение нового вида: у стрелки остриё есть сразу.
                for knob in self.kind.knobs() {
                    let is_size = ShapeKnob::SIZE.iter().any(|size| size.id() == knob.id());
                    if !is_size && values.get(&knob.id()) == Some(&knob.default()) {
                        values.remove(&knob.id());
                    }
                }
                let (path, ties) = (self.path.take(), self.ties);
                let wraps = std::mem::take(&mut self.wraps);
                *self = Self::restored(kind, values, keyframes)
                    .with_ties(ties)
                    .with_wraps(wraps);
                if path.is_some() {
                    self.path = path;
                }
            }
            ShapeEdit::Values(values) => {
                for (key, value) in &values {
                    self.set_constant(*key, value);
                }
            }
            ShapeEdit::Path(path) => {
                if self.kind.build() == ShapeBuild::Path {
                    self.path = Some(path);
                }
            }
            ShapeEdit::Reset => {
                // Место фигуры — работа руки, и сброс вида её не трогает.
                let place = ShapeKnob::SIZE.iter().chain(&ShapeKnob::ENDS);
                let place = place.chain([&ShapeKnob::Closed]);
                let place: Vec<Id> = place.map(|knob| knob.id()).collect();
                self.keyframes.retain(|key| place.contains(&key));
                for knob in self.kind.knobs() {
                    if !place.contains(&knob.id()) {
                        self.values.insert(knob.id(), knob.default());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
