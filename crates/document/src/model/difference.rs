//! Чем один снимок документа отличается от другого: словами для ответа на правку.
//!
//! Список считают по самим снимкам, поэтому в него попадает и то, о чём правка не говорила: ушедшая пустая дорожка,
//! сдвинутая середина графики. Обход документа — в `project::difference`, а поля сравнивает хозяин каждой структуры.
use crate::model::ids::{
    ClipId, CompoundId, EffectId, MarkerId, MaskId, MediaId, ObjectId, TableId, TrackId,
    TransitionId,
};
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
    Compound(CompoundId),
    Track(TrackId),
    Clip(ClipId),
    Effect(EffectId),
    Mask(MaskId),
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
    pub change: ObjectChange,
}

/// Структура, которая знает, какие её свойства отличаются.
pub(crate) trait Compare {
    fn changed_since(&self, before: &Self) -> Vec<Property>;
}

/// Перечисляет все поля структуры: забытое новое поле не соберётся. После точки с запятой — поля, о которых
/// спрашивают отдельно.
macro_rules! compares {
    ($type:ty { $($field:ident),* $(,)? ; $($elsewhere:ident),* $(,)? }) => {
        impl $crate::model::difference::Compare for $type {
            fn changed_since(&self, before: &Self) -> Vec<$crate::model::difference::Property> {
                let Self { $($field: _,)* $($elsewhere: _,)* } = self;
                let fields = [$(
                    (self.$field != before.$field)
                        .then_some($crate::model::difference::Property::Field(stringify!($field))),
                )*];
                fields.into_iter().flatten().collect()
            }
        }
    };
}
pub(crate) use compares;
