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
pub use look::{EndShifts, LineEnd, ShapeFill, ShapeForm, ShapeKnob, ShapeLineInk, ShapeOutline};
pub use pen::PenPath;

use super::{
    difference::{Compare, Detail, Property, changed_knobs, compares},
    drawing::Origin,
    ids::ClipId,
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit, changes_smoothly},
    mask::MaskVector,
    settings::FrameSize,
    time::Time,
    tracking::Follow,
};
use crate::model::inherit::{Inherit, Way, pick, pick_each};
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::{SharedPart, Weight, weighs};
use effect_catalog::KnobValues;
use figures::Outlines;
use property::{Form, Id, Knob, KnobValue, Passage};
use std::sync::Arc;

/// Высота кадра, под которую подобраны заводские размеры.
const USUAL_FRAME: f32 = 1080.0;

/// Одна фигура со значениями ручек и их ключами.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    kind: ShapeKind,
    /// По значению на каждую ручку вида, и сам вид с точками пути среди них. Значения чужих ручек тоже
    /// хранятся: фигуру могут вернуть к прежнему виду.
    values: KnobValues,
    keyframes: KnobKeyframes,
    /// Контуры из файла. Есть только у рисунка.
    outlines: Option<Outlines>,
    /// Какой деталь пришла из файла.
    origin: Option<Box<Origin>>,
    /// Предметы, за которыми едут концы линии: начало и конец.
    ties: [Option<Follow>; 2],
    /// Титры, которые фигура облегает; разрезанный титр — всеми своими кусками.
    wraps: Vec<Vec<ClipId>>,
}

essence::essence! {
    struct Shape { kind, values, keyframes, outlines, origin, ties, wraps }
}

compares!(Shape { kind, outlines, origin, ties, wraps; values, keyframes });

impl Inherit for Shape {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            kind: pick(&self.kind, &then.kind, &now.kind),
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            outlines: pick(&self.outlines, &then.outlines, &now.outlines),
            origin: pick(&self.origin, &then.origin, &now.origin),
            ties: pick(&self.ties, &then.ties, &now.ties),
            wraps: pick(&self.wraps, &then.wraps, &now.wraps),
        }
    }
}

/// Правка фигуры.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeEdit {
    /// Стать другим видом. Общие ручки остаются как были.
    Become(ShapeKind),
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Вернуть заводской вид вместе с анимацией; размер и место остаются.
    Reset,
}

impl Shape {
    /// Все отличия от `before`, вместе с ручками.
    pub(in crate::model) fn all_changes_since(
        &self,
        before: &Self,
        detail: Detail,
    ) -> Vec<Property> {
        let knobs = changed_knobs(
            [&before.values, &self.values],
            [&before.keyframes, &self.keyframes],
            detail,
        );
        self.changed_since(before)
            .into_iter()
            .chain(knobs)
            .collect()
    }

    /// Берёт у `now` выбранное у фигуры клипа `clip`.
    pub(in crate::model) fn take_all(&mut self, now: &Self, clip: ClipId, picked: Picked<'_>) {
        let has = |property| picked.takes_in_part(clip, "shape", property, |_| None);
        let wanted = Wanted::of(&has);
        self.take(now, wanted);
        wanted.put_values(&mut self.values, &now.values);
        self.keyframes.take(&now.keyframes, |knob| knob, wanted);
    }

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
        let grown = MaskVector::new(ratio, ratio);
        shape.change_paths(|path| path.placed(|place| place.times(ratio), grown));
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
        let mut shape = Self::fitting(ShapeKind::Path, frame).with_path(&path);
        shape.set_constant(ShapeKnob::Closed.id(), &KnobValue::Flag(is_closed));
        shape
    }

    /// Значения из файла. Ручка без значения или со значением не своего вида получает заводское.
    pub fn restored(kind: ShapeKind, saved: KnobValues, keyframes: KnobKeyframes) -> Self {
        let mut shape = Self {
            kind,
            values: saved,
            keyframes,
            outlines: None,
            origin: None,
            ties: [None; 2],
            wraps: Vec::new(),
        };
        let form = ShapeKnob::Form.id();
        // Остановленная на полпути фигура хранит оба вида, остальным хватает имени.
        let is_between = matches!(
            shape.values.get(&form),
            Some(KnobValue::Form(Form::Between(_)))
        );
        if let Some(name) = Id::new(kind.key())
            && kind.build() == ShapeBuild::Box
            && !is_between
        {
            let named = KnobValue::Form(Form::Named(name));
            shape.values.insert(form, named);
        }
        shape.settle_values();
        shape
    }

    /// Даёт заводское значение каждой ручке, у которой нет своего: и нынешнему виду, и тем, которыми
    /// фигура станет по ключам.
    fn settle_values(&mut self) {
        for knob in self.kinds().into_iter().flat_map(ShapeKind::knobs) {
            let known = self.values.get(&knob.id());
            let known = known.and_then(|value| knob.accepted(value));
            let value = known.unwrap_or_else(|| knob.default());
            self.values.insert(knob.id(), value);
        }
    }

    /// Та же фигура с точками пути. Остальным видам они ни к чему.
    #[must_use]
    pub fn with_path(mut self, path: &PenPath) -> Self {
        self.set_constant(ShapeKnob::Form.id(), &KnobValue::Form(path.form()));
        self
    }

    /// Переставляет точки пути: и постоянные, и в каждом ключе.
    pub(crate) fn change_paths(&mut self, change: impl Fn(&PenPath) -> PenPath) {
        let key = ShapeKnob::Form.id();
        let changed = |value: &KnobValue| match value {
            KnobValue::Form(form) => KnobValue::Form(changed_paths(form, &change)),
            _ => value.clone(),
        };
        if let Some(own) = self.values.get_mut(&key) {
            *own = changed(own);
        }
        if let Some(track) = self.keyframes.track(key) {
            let track = track.with_values(|key| changed(&key.value));
            self.keyframes.replace(key, track);
        }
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
        let still = MaskVector::new(1.0, 1.0);
        self.change_paths(|path| path.placed(|place| place.plus(by), still));
    }

    /// Замкнут ли путь пера.
    pub fn is_closed_path(&self) -> bool {
        self.constant(ShapeKnob::Closed.id()) == Some(&KnobValue::Flag(true))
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

    /// Рисунок из готовых контуров, пока без красок. Размер у него свой, из файла.
    pub fn traced(outlines: Outlines) -> Self {
        let mut shape = Self::new(ShapeKind::Drawing);
        for (knob, side) in ShapeKnob::SIZE.into_iter().zip(outlines.size()) {
            shape.set_constant(knob.id(), &(side as f32).into());
        }
        shape.with_outlines(outlines)
    }

    #[must_use]
    pub fn with_outlines(mut self, outlines: Outlines) -> Self {
        self.outlines = (self.kind == ShapeKind::Drawing).then_some(outlines);
        self
    }

    /// Контуры рисунка. `None` — фигура другая.
    pub const fn outlines(&self) -> Option<&Outlines> {
        self.outlines.as_ref()
    }

    /// Какой деталь пришла из файла. `None` — фигуру нарисовали в редакторе.
    pub fn origin(&self) -> Option<&Origin> {
        self.origin.as_deref()
    }

    #[must_use]
    pub fn with_origin(mut self, origin: Option<Origin>) -> Self {
        self.origin = origin.map(Box::new);
        self
    }

    /// Запоминает нынешний вид как тот, что дал файл.
    #[must_use]
    pub fn came_from(self, name: String, place: MaskVector) -> Self {
        let values = self.values.clone();
        self.with_origin(Some(Origin {
            name,
            values,
            place,
        }))
    }

    /// Все ли ручки стоят так, как их поставил файл.
    pub(crate) fn is_as_read(&self) -> bool {
        let is_same = |origin: &Origin| origin.values == self.values;
        !self.keyframes.is_animated() && self.origin().is_some_and(is_same)
    }

    /// Берёт из новой версии детали всё, чего не касалась рука.
    pub(crate) fn reread(&mut self, fresh: Self, name: String, place: MaskVector) {
        let Some(origin) = self.origin.take() else {
            return;
        };
        for (key, value) in &fresh.values {
            let is_untouched = self.values.get(key) == origin.values.get(key);
            // У ручки с ключами постоянное значение не видно, но и оно не должно отстать.
            if is_untouched {
                self.set_constant(*key, value);
            }
        }
        let fresh = fresh.came_from(name, place);
        self.outlines = fresh.outlines;
        self.origin = fresh.origin;
    }

    #[must_use]
    pub fn with_wraps(mut self, wraps: Vec<Vec<ClipId>>) -> Self {
        self.wraps = wraps;
        self
    }

    /// Титры, которые фигура облегает. Пусто — размер у неё свой. Звезде и многоугольнику текст не
    /// облечь: они держат прежний список на случай, если фигуру вернут.
    pub fn wraps(&self) -> &[Vec<ClipId>] {
        if self.kinds().into_iter().all(ShapeKind::holds_text) {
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

    /// Точки пути без ключей. `None` — это не путь пера.
    #[cfg(any(test, feature = "test-support"))]
    pub fn path(&self) -> Option<PenPath> {
        path_in(self.constant(ShapeKnob::Form.id())?)
    }

    /// Точки пути в момент `at` от начала клипа. `None` — это не путь пера или он на полпути между двумя
    /// путями с разным числом точек: браться там не за что.
    pub fn path_at(&self, at: Time) -> Option<PenPath> {
        path_in(&self.value_at(ShapeKnob::Form.id(), at)?)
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

    /// Вид без ключей: по нему фигуру зовут и рисуют на дорожке.
    pub const fn kind(&self) -> ShapeKind {
        self.kind
    }

    /// Вид, который фигура напоминает в момент `at` больше всего.
    pub fn kind_at(&self, at: Time) -> ShapeKind {
        let form = self.value_at(ShapeKnob::Form.id(), at);
        let named = form.as_ref().and_then(|form| match form {
            KnobValue::Form(form) => form.nearest().names().first().copied(),
            _ => None,
        });
        let kind = named.and_then(|name| ShapeKind::from_key(name.as_str()));
        kind.unwrap_or(self.kind)
    }

    /// Все виды, которыми фигура бывает: нынешний и те, что стоят в ключах.
    pub fn kinds(&self) -> Vec<ShapeKind> {
        let mut kinds = vec![self.kind];
        let form = ShapeKnob::Form.id();
        let keys = self.keyframes.track(form).into_iter();
        let keys = keys.flat_map(|track| track.keys()).map(|key| &key.value);
        for value in keys.chain(self.values.get(&form)) {
            let KnobValue::Form(form) = value else {
                continue;
            };
            for name in form.names() {
                let kind = ShapeKind::from_key(name.as_str());
                kinds.extend(kind.filter(|kind| !kinds.contains(kind)));
            }
        }
        kinds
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

    /// Описание ручки любого из видов, которыми фигура бывает.
    pub fn knob(&self, key: Id) -> Option<&'static Knob> {
        let other = || self.kinds().into_iter().find_map(|kind| kind.knob(key));
        self.kind.knob(key).or_else(other)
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
        let knobs = self.kind_at(at).knobs();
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
    pub fn set_constant(&mut self, key: Id, value: &KnobValue) {
        let Some(value) = self.knob(key).and_then(|knob| knob.accepted(value)) else {
            return;
        };
        if let KnobValue::Form(form) = &value
            && let Form::Named(name) = form.nearest()
            && let Some(kind) = ShapeKind::from_key(name.as_str())
        {
            self.become_kind(kind);
        }
        self.values.insert(key, value);
    }

    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(knob, at, value)?;
        if key == ShapeKnob::Form.id() {
            // У нового вида свои ручки, и у каждой должно быть значение.
            self.settle_values();
        }
        Ok(())
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        self.keyframes.change_knob(key, self.knob(key), edit)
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

    fn become_kind(&mut self, kind: ShapeKind) {
        self.values.remove(&ShapeKnob::Form.id());
        // Нетронутая ручка берёт заводское значение нового вида: у стрелки остриё есть сразу.
        for knob in self.kind.knobs() {
            let is_size = ShapeKnob::SIZE.iter().any(|size| size.id() == knob.id());
            if !is_size && self.values.get(&knob.id()) == Some(&knob.default()) {
                self.values.remove(&knob.id());
            }
        }
        let mut changed = Self::restored(
            kind,
            std::mem::take(&mut self.values),
            std::mem::take(&mut self.keyframes),
        );
        changed.ties = self.ties;
        changed.wraps = std::mem::take(&mut self.wraps);
        changed.outlines = self.outlines.take();
        changed.origin = self.origin.take();
        *self = changed;
    }

    pub fn edit(&mut self, edit: ShapeEdit) {
        match edit {
            ShapeEdit::Become(kind) => self.become_kind(kind),
            ShapeEdit::Values(values) => {
                for (key, value) in &values {
                    self.set_constant(*key, value);
                }
            }
            ShapeEdit::Reset => {
                // Место фигуры — работа руки, и сброс вида её не трогает.
                let place = ShapeKnob::SIZE.iter().chain(&ShapeKnob::ENDS);
                let place = place.chain([&ShapeKnob::Closed, &ShapeKnob::Form]);
                let place: Vec<Id> = place.map(|knob| knob.id()).collect();
                self.keyframes.retain(|key| place.contains(&key));
                for knob in self.kind.knobs() {
                    if !place.contains(&knob.id()) {
                        // Деталь из файла возвращается к тому, что в файле.
                        let origin = self.origin.as_ref();
                        let home = origin.and_then(|origin| origin.values.get(&knob.id()));
                        let home = home.cloned().unwrap_or_else(|| knob.default());
                        self.values.insert(knob.id(), home);
                    }
                }
            }
        }
    }
}

/// Есть ли среди значений из файла годный путь пера. Подменить его заводским значило бы молча потерять
/// чужую работу.
pub(crate) fn holds_path(values: &KnobValues) -> bool {
    match values.get(&ShapeKnob::Form.id()) {
        Some(KnobValue::Form(Form::Between(_))) => true,
        Some(form) => path_in(form).is_some(),
        None => false,
    }
}

fn path_in(value: &KnobValue) -> Option<PenPath> {
    match value {
        KnobValue::Form(form) => PenPath::of(form),
        _ => None,
    }
}

fn changed_paths(form: &Form, change: &impl Fn(&PenPath) -> PenPath) -> Form {
    match form {
        Form::Named(_) => form.clone(),
        Form::Drawn(_) => {
            PenPath::of(form).map_or_else(|| form.clone(), |path| change(&path).form())
        }
        Form::Between(passage) => Form::Between(Arc::new(Passage {
            from: changed_paths(&passage.from, change),
            to: changed_paths(&passage.to, change),
            share: passage.share,
        })),
    }
}

weighs!(Shape {
    heap: [values, keyframes, origin, wraps, outlines],
    lists: [],
    plain: [kind, ties],
    shared: [],
});

impl Weight for Outlines {
    fn heap(&self) -> usize {
        0
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        let tracks = self.pieces().iter().flat_map(|piece| &piece.tracks);
        let tracks = tracks.map(|track| size_of_val(track) + size_of_val(&*track.knots));
        let bytes = size_of_val(self.pieces()) + tracks.sum::<usize>();
        found.push(SharedPart::new(self.pieces(), bytes));
    }
}

#[cfg(test)]
mod tests;
