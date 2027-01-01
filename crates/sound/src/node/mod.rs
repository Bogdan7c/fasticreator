//! Описание узла: что он принимает, что помнит, на сколько опаздывает и чем считается.
//!
//! Узел — папка с `node.toml` и шейдером. Встроенные узлы лежат в таких же папках: ядро не знает ни одного
//! из них в лицо, кроме процессорного эталона, который есть только у встроенных.
//!
//! Точности и доступности офлайн в описании нет, потому что выбора у узла здесь нет. Отсчёты — всегда числа одинарной
//! точности (`f32`): других шейдер на всех картах не считает. Офлайн считается любой узел — тем же графом, что и на слух:
//! входа с живого устройства у узла не бывает, а заглядывание вперёд (`lookahead`) граф выравнивает сам. Появится узел,
//! которому это не подходит, — тогда же появятся и поля; до тех пор описание с ними отвергается, а не понимается молча.
mod description;
mod error;
mod events;
mod extent;
mod fields;
mod folder;
mod ports;
#[cfg(test)]
mod tests;

pub use description::FORMAT_VERSION;
pub use error::{NodeError, Place, Problem};
pub use extent::{Extent, Lasting, Length, Peaks};
pub use folder::{FolderError, NodeFiles};
pub(crate) use ports::{Carried, SLIDE};
pub use ports::{HitPort, InputPort, NotePort, ReachFrom};

use crate::reference::KernelKind;
use property::{Id, Knob, KnobKind, KnobValue, Precision, Unit};
use std::{ops::RangeInclusive, sync::Arc};

/// Откуда в узле звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// Создаёт звук сам.
    Generator,
    /// Меняет звук, который к нему пришёл.
    Effect,
    /// Складывает несколько звуков в один.
    Mixer,
}

/// На что делится работа узла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Каждый отсчёт считается отдельно: функция `sound(frame, channel)`.
    Frames,
    /// Один канал идёт по порядку от начала блока до конца: функция `run(channel)`. Только так узел помнит
    /// прошлое.
    Channels,
}

/// Нужно ли считать узел, пока на входе тишина, а хвост уже отзвучал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnSilence {
    /// Звучит и сам по себе.
    Runs,
    /// На тишину отвечает тишиной.
    Sleeps,
}

/// Что узел помнит между блоками. В начале звучания память пуста.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub id: Id,
    pub shape: MemoryShape,
    /// Сколько независимых линий лежит рядом, у каждой своё прошлое. Нужны тем, кто пишет сразу несколько задержек
    /// одной длины. У ячеек линия одна.
    pub lanes: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MemoryShape {
    /// Прошлый звук по кругу. Место в нём — номер отсчёта.
    Ring(RingLength),
    /// Столько чисел на канал.
    Cells(u32),
}

/// Сколько прошлого держит кольцо. Память занимается один раз, до звучания.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RingLength {
    Fixed(Length),
    /// Наибольшее значение этой ручки, в секундах.
    Knob(Id),
}

/// Проверенный узел. Копия дешёвая.
#[derive(Clone, Debug)]
pub struct Node(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    id: Id,
    version: u32,
    name: String,
    about: String,
    author: Option<String>,
    license: Option<String>,
    kind: NodeKind,
    over: Over,
    inputs: Vec<InputPort>,
    hits: Option<HitPort>,
    notes: Option<NotePort>,
    knobs: Vec<Knob>,
    /// Ручки, у которых шейдер спрашивает ещё и накопленную фазу.
    accumulated: Vec<Id>,
    memories: Vec<Memory>,
    latency: Extent,
    lookahead: Extent,
    warm_up: Extent,
    tail: Extent,
    on_silence: OnSilence,
    channels: RangeInclusive<u16>,
    rates: RangeInclusive<u32>,
    longest_block: u32,
    files: NodeFiles,
    kernel: Option<KernelKind>,
}

/// Из чего складываются слова шейдера.
pub(crate) struct Vocabulary<'a> {
    pub(crate) inputs: &'a [InputPort],
    pub(crate) knobs: &'a [Knob],
    pub(crate) accumulated: &'a [Id],
    pub(crate) memories: &'a [Memory],
    /// Числа, которые несут удары, и числа, которые несут ноты.
    pub(crate) hits: &'a [Carried],
    pub(crate) notes: &'a [Carried],
}

impl Inner {
    fn vocabulary(&self) -> Vocabulary<'_> {
        let hits = self.hits.as_ref().map(|port| &port.carried[..]);
        let notes = self.notes.as_ref().map(|port| &port.carried[..]);
        Vocabulary {
            inputs: &self.inputs,
            knobs: &self.knobs,
            accumulated: &self.accumulated,
            memories: &self.memories,
            hits: hits.unwrap_or_default(),
            notes: notes.unwrap_or_default(),
        }
    }
}

/// Равны узлы с одинаковым содержимым, чем бы они ни были прочитаны.
impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.0.files == other.0.files && self.0.kernel == other.0.kernel)
    }
}

impl Eq for Node {}

impl Node {
    /// Читает и проверяет узел. Сам шейдер проверяет тот, кто его собирает.
    pub fn from_files(files: NodeFiles) -> Result<Self, NodeError> {
        description::read(files, None).map(|inner| Self(Arc::new(inner)))
    }

    /// Встроенный узел: рядом с шейдером у него есть процессорный эталон.
    pub(crate) fn built_in(files: NodeFiles, kernel: KernelKind) -> Result<Self, NodeError> {
        description::read(files, Some(kernel)).map(|inner| Self(Arc::new(inner)))
    }

    /// Постоянное имя: на него ссылается проект.
    pub fn id(&self) -> Id {
        self.0.id
    }

    /// Растёт, когда автор меняет звук или ручки узла.
    pub fn version(&self) -> u32 {
        self.0.version
    }

    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn about(&self) -> &str {
        &self.0.about
    }

    pub fn author(&self) -> Option<&str> {
        self.0.author.as_deref()
    }

    pub fn license(&self) -> Option<&str> {
        self.0.license.as_deref()
    }

    pub fn kind(&self) -> NodeKind {
        self.0.kind
    }

    pub fn over(&self) -> Over {
        self.0.over
    }

    pub fn inputs(&self) -> &[InputPort] {
        &self.0.inputs
    }

    pub fn hits(&self) -> Option<&HitPort> {
        self.0.hits.as_ref()
    }

    /// Какие ноты узел играет. `None` — никаких.
    pub fn notes(&self) -> Option<&NotePort> {
        self.0.notes.as_ref()
    }

    pub fn knobs(&self) -> &[Knob] {
        &self.0.knobs
    }

    pub fn knob(&self, id: Id) -> Option<&Knob> {
        self.0.knobs.iter().find(|knob| knob.id() == id)
    }

    pub fn accumulates(&self, knob: Id) -> bool {
        self.0.accumulated.contains(&knob)
    }

    pub fn memories(&self) -> &[Memory] {
        &self.0.memories
    }

    /// На сколько узел сам опаздывает со звуком.
    pub fn latency(&self) -> &Extent {
        &self.0.latency
    }

    /// На сколько узел заглядывает вперёд.
    pub fn lookahead(&self) -> &Extent {
        &self.0.lookahead
    }

    /// Сколько звука до нужного места узел должен услышать, чтобы звучать как после сплошного чтения.
    pub fn warm_up(&self) -> &Extent {
        &self.0.warm_up
    }

    /// Сколько узел ещё звучит после конца входа.
    pub fn tail(&self) -> &Extent {
        &self.0.tail
    }

    pub fn on_silence(&self) -> OnSilence {
        self.0.on_silence
    }

    pub fn channels(&self) -> &RangeInclusive<u16> {
        &self.0.channels
    }

    /// Допустимые частоты в герцах.
    pub fn rates(&self) -> &RangeInclusive<u32> {
        &self.0.rates
    }

    /// Самый длинный блок, который узел считает за раз, в отсчётах.
    pub fn longest_block(&self) -> u32 {
        self.0.longest_block
    }

    pub fn shader(&self) -> &str {
        &self.0.files.shader
    }

    pub fn files(&self) -> &NodeFiles {
        &self.0.files
    }

    /// Есть ли у узла процессорный эталон.
    pub fn has_reference(&self) -> bool {
        self.0.kernel.is_some()
    }

    /// Всё, что автор шейдера увидит под своими именами.
    pub(crate) fn vocabulary(&self) -> Vocabulary<'_> {
        self.0.vocabulary()
    }

    pub(crate) fn kernel(&self) -> Option<KernelKind> {
        self.0.kernel
    }

    /// Чужой код: в отличие от встроенного, его никто не проверял.
    pub fn is_foreign(&self) -> bool {
        self.0.kernel.is_none()
    }
}

/// Число ручки в том виде, в каком его ждут шейдер и эталон: проценты — доля, выключатель — ноль или один,
/// вариант списка — его номер. `None` — ручка такого значения не принимает.
pub fn signal(knob: &Knob, value: &KnobValue) -> Option<f32> {
    match (knob.kind(), knob.accepted(value)?) {
        (KnobKind::Number(number), KnobValue::Number(value)) => Some(match number.unit() {
            Unit::Percent => value / 100.0,
            _ => value,
        }),
        (KnobKind::Flag { .. }, KnobValue::Flag(is_on)) => Some(f32::from(u8::from(is_on))),
        (KnobKind::Choice(choice), KnobValue::Choice(id)) => {
            let mut options = choice.options().iter();
            options
                .position(|option| option.id == id)
                .map(|at| at as f32)
        }
        _ => None,
    }
}

/// Бывает ли у ручки ход между двумя значениями. Целое число и список меняются только скачком.
pub(crate) fn may_glide(knob: &Knob) -> bool {
    matches!(knob.kind(), KnobKind::Number(number) if number.precision() == Precision::Fractional)
        && knob.interpolation() == property::Interpolation::Smooth
}

/// Заводское число ручки. Другого вида, кроме числа, выключателя и списка, описание не пропускает.
pub(crate) fn factory_signal(knob: &Knob) -> f32 {
    signal(knob, &knob.default()).unwrap_or(0.0)
}

/// Наибольшее число, которое ручка вообще принимает, в виде для шейдера.
pub(crate) fn greatest_signal(knob: &Knob) -> f32 {
    match knob.kind() {
        KnobKind::Number(number) => {
            let most = KnobValue::Number(number.limits().most);
            signal(knob, &most).unwrap_or(0.0)
        }
        _ => 0.0,
    }
}
