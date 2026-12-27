//! Как типы журнала выглядят в настройках, описи и ответах: уровни и виды — именами, номера — текстом
//! `frame:5`, длительности — целыми миллисекундами.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::{fmt::Display, str::FromStr};
use trace::{Level, Phase, Subsystem, Unit};

/// Перечисление с постоянными именами вариантов.
pub(crate) trait Named: Copy + 'static {
    fn name(self) -> &'static str;
    fn named(name: &str) -> Option<Self>;
}

macro_rules! named_in_trace {
    ($($Kind:ident),+) => {$(
        impl Named for $Kind {
            fn name(self) -> &'static str {
                $Kind::name(self)
            }

            fn named(name: &str) -> Option<Self> {
                $Kind::named(name)
            }
        }
    )+};
}

named_in_trace!(Level, Subsystem, Phase, Unit);

/// Перечисление крейта: одно имя на настройки, опись и журнал на диске.
macro_rules! named_kinds {
    (
        $(#[$about:meta])*
        pub enum $Kind:ident { $($(#[$note:meta])* $Variant:ident = $name:literal,)+ }
    ) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $Kind { $($(#[$note])* $Variant,)+ }

        impl $Kind {
            pub const ALL: &'static [Self] = &[$(Self::$Variant,)+];

            /// Постоянное имя для настроек, описи и ответов. Подпись для человека придумывает окно.
            pub const fn name(self) -> &'static str {
                match self { $(Self::$Variant => $name,)+ }
            }

            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|variant| variant.name() == name)
            }
        }

        impl $crate::forms::Named for $Kind {
            fn name(self) -> &'static str {
                $Kind::name(self)
            }

            fn named(name: &str) -> Option<Self> {
                $Kind::named(name)
            }
        }

        impl serde::Serialize for $Kind {
            fn serialize<To: serde::Serializer>(&self, to: To) -> Result<To::Ok, To::Error> {
                $crate::forms::by_name::serialize(self, to)
            }
        }

        impl<'de> serde::Deserialize<'de> for $Kind {
            fn deserialize<From: serde::Deserializer<'de>>(from: From) -> Result<Self, From::Error> {
                $crate::forms::by_name::deserialize(from)
            }
        }
    };
}
pub(crate) use named_kinds;

pub(crate) fn unknown_name<Kind>(name: &str) -> String {
    let kind = std::any::type_name::<Kind>();
    let kind = kind.rsplit("::").next().unwrap_or(kind);
    format!("незнакомое имя «{name}» для {kind}")
}

pub(crate) mod by_name {
    use super::*;

    pub fn serialize<Kind: Named, To: Serializer>(
        kind: &Kind,
        to: To,
    ) -> Result<To::Ok, To::Error> {
        to.serialize_str(kind.name())
    }

    pub fn deserialize<'de, Kind: Named, From: Deserializer<'de>>(
        from: From,
    ) -> Result<Kind, From::Error> {
        let name = String::deserialize(from)?;
        Kind::named(&name).ok_or_else(|| From::Error::custom(unknown_name::<Kind>(&name)))
    }
}

/// Всё, что пишется и читается текстом.
pub(crate) mod as_text {
    use super::*;

    pub fn serialize<Shown: Display, To: Serializer>(
        shown: &Shown,
        to: To,
    ) -> Result<To::Ok, To::Error> {
        to.collect_str(shown)
    }

    pub fn deserialize<'de, Shown, From>(from: From) -> Result<Shown, From::Error>
    where
        Shown: FromStr<Err: Display>,
        From: Deserializer<'de>,
    {
        String::deserialize(from)?
            .parse()
            .map_err(From::Error::custom)
    }
}

/// Момент — наносекундами от запуска журнала.
pub(crate) mod moment {
    use super::*;
    use trace::Moment;

    pub fn serialize<To: Serializer>(moment: &Moment, to: To) -> Result<To::Ok, To::Error> {
        moment.nanoseconds().serialize(to)
    }

    pub fn deserialize<'de, From: Deserializer<'de>>(from: From) -> Result<Moment, From::Error> {
        i64::deserialize(from).map(Moment::from_nanoseconds)
    }
}

/// Длительность — целыми миллисекундами: в файле настроек её правят руками.
pub(crate) mod milliseconds {
    use super::*;
    use std::time::Duration;

    pub fn serialize<To: Serializer>(length: &Duration, to: To) -> Result<To::Ok, To::Error> {
        crate::settings::milliseconds_of(*length).serialize(to)
    }

    pub fn deserialize<'de, From: Deserializer<'de>>(from: From) -> Result<Duration, From::Error> {
        u64::deserialize(from).map(Duration::from_millis)
    }
}

/// То же, но «никогда» пишется словом. Пропущенное поле значит «как по умолчанию», поэтому отсутствие
/// предела обязано быть написано.
pub(crate) mod milliseconds_or_never {
    use super::*;
    use std::time::Duration;

    const NEVER: &str = "never";

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Written {
        Milliseconds(u64),
        Word(String),
    }

    pub fn serialize<To: Serializer>(
        length: &Option<Duration>,
        to: To,
    ) -> Result<To::Ok, To::Error> {
        match length {
            Some(length) => milliseconds::serialize(length, to),
            None => to.serialize_str(NEVER),
        }
    }

    pub fn deserialize<'de, From: Deserializer<'de>>(
        from: From,
    ) -> Result<Option<Duration>, From::Error> {
        match Written::deserialize(from)? {
            Written::Milliseconds(length) => Ok(Some(Duration::from_millis(length))),
            Written::Word(word) if word == NEVER => Ok(None),
            Written::Word(word) => Err(From::Error::custom(format!(
                "ждали миллисекунды или \"{NEVER}\", а стоит «{word}»"
            ))),
        }
    }
}
