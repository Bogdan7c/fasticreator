//! Значения, какими их пишут клиенты, и перевод в типы документа.
//!
//! Документ хранит то, что удобно ему: тики, номера без вида, внутренние указатели. На проводе то же самое удобно
//! человеку и чужой программе. У каждого типа здесь есть пара в документе ([`Wire::Model`]) и перевод в обе стороны.
//! Макрос [`mirror`] перечисляет поля и варианты пары целиком, поэтому забытое новое поле документа не соберётся.
pub mod amounts;
pub mod care;
pub mod charts;
pub mod clips;
pub mod copies;
pub mod effects;
pub mod fragment;
pub mod graphics;
pub mod ids;
pub mod keys;
pub mod knobs;
pub mod leads;
pub mod look;
pub mod masks;
pub mod media;
pub mod motions;
pub mod music;
pub mod pace;
pub mod particles;
pub mod physics;
pub mod project;
pub mod shapes;
pub mod tables;
pub mod text;
pub mod time;
pub mod tracking;
pub mod tracks;

use crate::{fault::Fault, names::Names, reasons};
use document::model::{
    ids::ClipId,
    knowledge::Knowledge,
    project::{Clip, Project},
    time::Time,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Что известно вокруг команды, пока её разбирают.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    /// Документ в месте правки, каким его оставили прежние команды пакета: у него спрашивают копии эффектов, таблицы
    /// цвета и клипы, которые велено скопировать.
    pub project: &'a Project,
    /// Созданное раньше в этом же пакете.
    pub names: &'a Names,
    /// Ответы служб, по которым видно монтаж: с ними меряют клипы.
    pub knowledge: &'a Knowledge,
    /// Документ до предыдущей команды пакета: по нему видно, что она сдвинула.
    pub earlier: &'a Project,
    scope: Scope,
    /// Сколько длится клип, чьи ключи разбирают.
    length: Option<Time>,
    /// Клип, от ударов которого полетят новые частицы.
    struck: Option<ClipId>,
}

/// Где искать названные объекты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// В открытом монтаже: другие монтажи команда не правит.
    OpenMontage,
    /// Во всех монтажах: так называют клип внутри закрытой графики.
    WholeProject,
}

impl<'a> Around<'a> {
    pub const fn new(project: &'a Project, names: &'a Names, knowledge: &'a Knowledge) -> Self {
        Self {
            project,
            names,
            knowledge,
            earlier: project,
            scope: Scope::OpenMontage,
            length: None,
            struck: None,
        }
    }

    pub(crate) const fn after_change_of(self, earlier: &'a Project) -> Self {
        Self { earlier, ..self }
    }

    pub(crate) const fn anywhere(self) -> Self {
        let scope = Scope::WholeProject;
        Self { scope, ..self }
    }

    /// Разбирают ключи клипа такой длины.
    pub(crate) const fn with_keys_within(self, length: Time) -> Self {
        Self {
            length: Some(length),
            ..self
        }
    }

    pub(crate) const fn released_by(self, struck: ClipId) -> Self {
        Self {
            struck: Some(struck),
            ..self
        }
    }

    pub(crate) const fn key_limit(&self) -> Option<Time> {
        self.length
    }

    pub(crate) const fn struck(&self) -> Option<ClipId> {
        self.struck
    }

    /// Клипы, среди которых ищут названное.
    pub(crate) fn clips(&self) -> Box<dyn Iterator<Item = &'a Clip> + 'a> {
        match self.scope {
            Scope::OpenMontage => {
                let tracks = self.project.tracks().iter();
                Box::new(tracks.flat_map(|track| track.clips()))
            }
            Scope::WholeProject => Box::new(self.project.clips_everywhere()),
        }
    }

    pub(crate) fn clip(&self, id: ClipId) -> Option<&'a Clip> {
        match self.scope {
            // Открытый монтаж клип находит сразу, а не перебором.
            Scope::OpenMontage => self.project.clip(id),
            Scope::WholeProject => self.clips().find(|clip| clip.id() == id),
        }
    }
}

/// Значение на проводе и его пара в документе.
pub trait Wire: Sized {
    type Model;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault>;

    fn write(model: &Self::Model) -> Self;
}

macro_rules! as_is {
    ($($type:ty)+) => {$(
        impl Wire for $type {
            type Model = Self;

            fn read(self, _: &Around<'_>) -> Result<Self, Fault> {
                Ok(self)
            }

            fn write(model: &Self) -> Self {
                model.clone()
            }
        }
    )+};
}

as_is!(bool u8 u16 u32 u64 usize String);

impl<T: Wire> Wire for Option<T> {
    type Model = Option<T::Model>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        self.map(|value| value.read(around)).transpose()
    }

    fn write(model: &Self::Model) -> Self {
        model.as_ref().map(T::write)
    }
}

impl<T: Wire> Wire for Box<T> {
    type Model = Box<T::Model>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        (*self).read(around).map(Box::new)
    }

    fn write(model: &Self::Model) -> Self {
        Self::new(T::write(model))
    }
}

impl<T: Wire> Wire for Vec<T> {
    type Model = Vec<T::Model>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let items = self.into_iter().enumerate();
        items
            .map(|(index, item)| item.read(around).map_err(|fault| fault.at_item(index)))
            .collect()
    }

    fn write(model: &Self::Model) -> Self {
        model.iter().map(T::write).collect()
    }
}

impl<T: Wire, const N: usize> Wire for [T; N]
where
    T::Model: Sized,
{
    type Model = [T::Model; N];

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let list = Vec::from(self).read(around)?;
        // Длина у списка та же, что была у массива.
        list.try_into().map_err(|_| Fault::unreadable("array"))
    }

    fn write(model: &Self::Model) -> Self {
        model.each_ref().map(|item| T::write(item))
    }
}

/// Названное внутри: клип и его части ищут во всех монтажах проекта, а не только в открытом.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(inline)]
pub struct Inner<T>(pub T);

impl<T: Wire> Wire for Inner<T> {
    type Model = T::Model;

    fn read(self, around: &Around<'_>) -> Result<T::Model, Fault> {
        self.0.read(&around.anywhere())
    }

    fn write(model: &T::Model) -> Self {
        Self(T::write(model))
    }
}

/// То, чего можно не называть: программа снимет меру или подберёт вид сама по монтажу, каким его застанет команда.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(inline, extend("x-suggested" = true))]
pub struct Suggested<T>(pub Option<T>);

impl<T> Default for Suggested<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Wire> Suggested<T> {
    pub(crate) const fn is_unnamed(&self) -> bool {
        self.0.is_none()
    }

    /// Дописывает подобранное, если клиент своего не назвал.
    pub(crate) fn or_suggest(&mut self, suggestion: impl FnOnce() -> Option<T::Model>) {
        if self.is_unnamed() {
            self.0 = suggestion().as_ref().map(T::write);
        }
    }
}

impl<T: Wire> Wire for Suggested<T> {
    type Model = T::Model;

    /// Снять меру не вышло, и клиент её не назвал.
    fn read(self, around: &Around<'_>) -> Result<T::Model, Fault> {
        let known = self.0.ok_or(Fault::new(reasons::MEASURE_UNKNOWN))?;
        known.read(around)
    }

    fn write(model: &T::Model) -> Self {
        Self(Some(T::write(model)))
    }
}

/// Имя варианта на проводе: так же его называет serde.
pub(crate) fn snake(variant: &str) -> String {
    let mut name = String::with_capacity(variant.len() + 4);
    for (index, letter) in variant.char_indices() {
        if letter.is_uppercase() && index > 0 {
            name.push('_');
        }
        name.extend(letter.to_lowercase());
    }
    name
}

/// Пара типа документа: тот же состав, но значения такие, какими их пишут на проводе.
///
/// У варианта с одним значением оно названо в скобках: `Add(kind: MotionKind)`.
macro_rules! mirror {
    (
        $(#[$note:meta])*
        enum $name:ident = $model:path {
            $(
                $(#[$variant_note:meta])*
                $variant:ident
                $( ( $value:ident : $value_type:ty ) )?
                $( { $( $(#[$field_note:meta])* $field:ident : $field_type:ty ),+ $(,)? } )?
            ),+ $(,)?
        }
    ) => {
        $(#[$note])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        pub enum $name {
            $(
                $(#[$variant_note])*
                $variant
                $( ( $value_type ) )?
                $( { $( $(#[$field_note])* $field : $field_type ),+ } )?
            ),+
        }

        impl $crate::wire::Wire for $name {
            type Model = $model;

            #[allow(unused_variables, reason = "у вариантов без полей спрашивать не о чем")]
            fn read(
                self,
                around: &$crate::wire::Around<'_>,
            ) -> Result<$model, $crate::fault::Fault> {
                type Pair = $model;
                Ok(match self {
                    $(
                        Self::$variant $( ( $value ) )? $( { $( $field ),+ } )? => {
                            #[allow(unused_variables)]
                            let here = |fault: $crate::fault::Fault| {
                                fault.inside(&$crate::wire::snake(stringify!($variant)))
                            };
                            Pair::$variant
                            $( ( $crate::wire::Wire::read($value, around).map_err(here)? ) )?
                            $( { $(
                                $field: $crate::wire::Wire::read($field, around)
                                    .map_err(|fault| here(fault.inside(stringify!($field))))?
                            ),+ } )?
                        }
                    ),+
                })
            }

            fn write(model: &$model) -> Self {
                type Pair = $model;
                match model {
                    $(
                        Pair::$variant $( ( $value ) )? $( { $( $field ),+ } )? => Self::$variant
                            $( ( <$value_type as $crate::wire::Wire>::write($value) ) )?
                            $( { $( $field: $crate::wire::Wire::write($field) ),+ } )?
                    ),+
                }
            }
        }
    };
    (
        $(#[$note:meta])*
        struct $name:ident = $model:path {
            $( $(#[$field_note:meta])* $field:ident : $field_type:ty ),+ $(,)?
        }
    ) => {
        $(#[$note])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $( $(#[$field_note])* pub $field : $field_type ),+
        }

        impl $crate::wire::Wire for $name {
            type Model = $model;

            fn read(
                self,
                around: &$crate::wire::Around<'_>,
            ) -> Result<$model, $crate::fault::Fault> {
                type Pair = $model;
                let Self { $( $field ),+ } = self;
                Ok(Pair {
                    $(
                        $field: $crate::wire::Wire::read($field, around)
                            .map_err(|fault| fault.inside(stringify!($field)))?
                    ),+
                })
            }

            fn write(model: &$model) -> Self {
                type Pair = $model;
                let Pair { $( $field ),+ } = model;
                Self { $( $field: $crate::wire::Wire::write($field) ),+ }
            }
        }
    };
}
pub(crate) use mirror;

/// Стоит ли писать поле: обычное значение опускают.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Для схемы: умолчание при записи опускают, но назвать его клиенту всё равно надо.
pub(crate) const fn always_named<T>(_: &T) -> bool {
    false
}

/// Читает поле и подписывает отказ его именем.
macro_rules! field {
    ($around:expr, $value:expr, $name:literal) => {
        $crate::wire::Wire::read($value, $around).map_err(|fault| fault.inside($name))?
    };
}
pub(crate) use field;

#[cfg(test)]
mod tests {
    use super::snake;

    #[test]
    fn a_variant_is_called_as_serde_calls_it() {
        assert_eq!(snake("CloseOnMainTrack"), "close_on_main_track");
        assert_eq!(snake("In"), "in");
    }
}
