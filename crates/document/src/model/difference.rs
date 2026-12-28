//! Чем один снимок документа отличается от другого: словами для ответа на правку.
//!
//! Список считают по самим снимкам, поэтому в него попадает и то, о чём правка не говорила: ушедшая пустая дорожка,
//! сдвинутая середина графики. Обход документа — в `project::difference`, а поля сравнивает хозяин каждой структуры.
//!
//! По этому списку решают, задели ли две правки одно и то же, поэтому строка называет и место: один и тот же клип в двух
//! видах графики и в двух форматах кадра — это разные настройки.
use crate::model::{
    copies::ZoneNumber,
    ids::{
        ClipId, CompoundId, EffectId, InstrumentId, MarkerId, MaskId, MediaId, NoteId, ObjectId,
        PatternId, TableId, TrackId, TransitionId,
    },
    keyframe::KnobKeyframes,
    pins::PinNumber,
    project::Place,
    simulation::ForceNumber,
    time::Time,
    wanted::Wanted,
};
use effect_catalog::KnobValues;
use property::Id;

/// Объект документа под своим постоянным номером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocumentObject {
    /// Сам проект: его настройки и то, что ни одному объекту не принадлежит.
    Project,
    Media(MediaId),
    /// Предмет, отслеженный в файле.
    Tracked(ObjectId),
    Table(TableId),
    Instrument(InstrumentId),
    Pattern(PatternId),
    /// Нота паттерна.
    Note(NoteId),
    Compound(CompoundId),
    /// Вид графики.
    Look {
        compound: CompoundId,
        look: Id,
    },
    /// Формат кадра.
    Format(Id),
    Track(TrackId),
    Clip(ClipId),
    Effect(EffectId),
    Mask(MaskId),
    // У половин разрезанного клипа номера булавок, зон и сил одни и те же, поэтому клип — часть имени.
    Pin {
        clip: ClipId,
        pin: PinNumber,
    },
    /// Зона копий.
    Zone {
        clip: ClipId,
        zone: ZoneNumber,
    },
    /// Сила, которая действует на частицы.
    Force {
        clip: ClipId,
        force: ForceNumber,
    },
    Transition(TransitionId),
    Marker(MarkerId),
}

/// Свойство объекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Property {
    /// То, у чего нет ползунка, под именем поля в модели.
    Field(&'static str),
    /// Постоянное значение ручки.
    Knob(Id),
    /// Ключи ручки или то, кто её ведёт.
    Keys(Id),
    /// То же у части клипа, названной первой: имена ручек у частиц, копий, фигуры и вида клипа повторяются.
    PartKnob(&'static str, Id),
    PartKeys(&'static str, Id),
    /// Один ключ ручки, когда строение кривой прежнее. Часть клипа названа первой; у своих ручек она пустая. Так подробно
    /// названы только записи: в отчёте о правке кривая — одно свойство.
    Key(&'static str, Id, Time),
}

/// Насколько подробно называют перемены.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detail {
    /// Для отчёта о правке: вместе с последствиями, а кривая и титр — по одному свойству.
    Report,
    /// Для записей и споров: каждый ключ и каждая часть титра отдельно, а выведенного из остального здесь нет.
    Writes,
}

impl Property {
    /// Ручка, о которой речь. `None` — это поле.
    pub(crate) const fn knob(self) -> Option<Id> {
        match self {
            Self::Field(_) => None,
            Self::Knob(id)
            | Self::Keys(id)
            | Self::PartKnob(_, id)
            | Self::PartKeys(_, id)
            | Self::Key(_, id, _) => Some(id),
        }
    }

    /// Та же ручка под именем части клипа.
    pub(crate) const fn of_part(self, part: &'static str) -> Self {
        match self {
            Self::Knob(id) => Self::PartKnob(part, id),
            Self::Keys(id) => Self::PartKeys(part, id),
            Self::Key(own, id, at) if own.is_empty() => Self::Key(part, id, at),
            Self::Field(_) | Self::PartKnob(..) | Self::PartKeys(..) | Self::Key(..) => self,
        }
    }
}

/// Что случилось с объектом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectChange {
    Created,
    /// Поменялись эти свойства, и ничего больше. Пустым список не бывает.
    Changed(Vec<Property>),
    Removed,
}

/// Объект, который стал другим.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub object: DocumentObject,
    /// Монтаж, вид и формат, к которым относится перемена. У того, что ни в одном монтаже не стоит, — [`Place::MAIN`].
    pub place: Place,
    pub change: ObjectChange,
}

/// Структура, которая знает, какие её свойства отличаются.
pub(crate) trait Compare {
    /// Имена полей, которые [`Property::Field`] может назвать.
    const FIELDS: &'static [&'static str];

    fn changed_since(&self, before: &Self) -> Vec<Property>;

    /// Берёт у `now` выбранные из этих свойств. Взяли все отличия — отличий не осталось.
    fn take(&mut self, now: &Self, wanted: Wanted<'_>);
}

/// Ручки, у которых стало другим постоянное значение или ключи. Сначала то, что было, потом то, что стало.
pub(crate) fn changed_knobs(
    [was, now]: [&KnobValues; 2],
    [was_keys, now_keys]: [&KnobKeyframes; 2],
    detail: Detail,
) -> Vec<Property> {
    let known = was.keys().filter(|knob| !now.contains_key(knob));
    let turned = now.keys().chain(known);
    let turned = turned.filter(|knob| was.get(knob) != now.get(knob));
    let keys = now_keys.curves_since(was_keys, detail, |knob| knob);
    let turned = turned.map(|knob| Property::Knob(*knob));
    turned.chain(keys).collect()
}

/// Перечисляет все поля структуры: забытое новое поле не соберётся. После точки с запятой — поля, о которых
/// спрашивают отдельно.
macro_rules! compares {
    ($type:ty { $($field:ident),* $(,)? ; $($elsewhere:ident),* $(,)? }) => {
        impl $crate::model::difference::Compare for $type {
            const FIELDS: &'static [&'static str] = &[$(stringify!($field)),*];

            fn changed_since(&self, before: &Self) -> Vec<$crate::model::difference::Property> {
                let Self { $($field: _,)* $($elsewhere: _,)* } = self;
                let fields = [$(
                    (self.$field != before.$field)
                        .then_some($crate::model::difference::Property::Field(stringify!($field))),
                )*];
                fields.into_iter().flatten().collect()
            }

            fn take(&mut self, now: &Self, wanted: $crate::model::wanted::Wanted<'_>) {
                $(wanted.put(stringify!($field), &mut self.$field, &now.$field);)*
            }
        }
    };
}
pub(crate) use compares;
