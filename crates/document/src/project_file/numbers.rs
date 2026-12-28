//! Номер объекта в файле: клипа, дорожки, файла, таблицы.
//!
//! У номеров свой тип, потому что при вставке шаблона чужой монтаж читают с другими номерами: так они не
//! совпадут с номерами открытого проекта. Число, которое номером не является, под замену не попадёт, а
//! забытую ссылку найдёт обычная проверка прочитанного документа.
use crate::model::ids::{
    ClipId, CompoundId, EffectId, FolderId, InstrumentId, LinkGroupId, MarkerId, MaskId, MediaId,
    MotionId, NoteId, ObjectId, PatternId, ShareId, TableId, TrackId, TransitionId,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{cell::RefCell, collections::HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Number(u64);

/// Какими номерами читать файл.
#[derive(Debug, Clone, Default)]
pub struct Renumbering {
    /// На сколько сдвинуть все номера.
    pub shift: u64,
    /// Объекты, которые в проекте уже есть: номер в файле — номер в проекте.
    pub known: HashMap<u64, u64>,
}

thread_local! {
    /// Действует, пока файл разбирают: serde читает поля по одному и передать им настройку иначе нельзя.
    static RENUMBERING: RefCell<Option<Renumbering>> = const { RefCell::new(None) };
}

/// Счётчик номеров: при чтении с другими номерами он сдвигается вместе с объектами.
impl From<u64> for Number {
    fn from(number: u64) -> Self {
        Self(number)
    }
}

impl Number {
    /// Само число: для сообщений об ошибках.
    pub(super) const fn get(self) -> u64 {
        self.0
    }
}

impl Renumbering {
    fn apply(&self, number: u64) -> Option<u64> {
        // Ноль — не номер: его отвергнет проверка документа, а сдвиг бы её обманул.
        if number == 0 {
            return Some(0);
        }
        let known = self.known.get(&number).copied();
        known.or_else(|| number.checked_add(self.shift))
    }

    /// Выполняет `read` так, что все номера в файле заменены.
    pub(super) fn during<T>(self, read: impl FnOnce() -> T) -> T {
        /// Возвращает прежнее правило, даже если чтение прервалось.
        struct Restore(Option<Renumbering>);
        impl Drop for Restore {
            fn drop(&mut self) {
                RENUMBERING.set(self.0.take());
            }
        }
        let _restore = Restore(RENUMBERING.replace(Some(self)));
        read()
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = u64::deserialize(deserializer)?;
        let read = RENUMBERING.with_borrow(|rule| match rule {
            Some(rule) => rule.apply(number),
            None => Some(number),
        });
        let read = read.ok_or_else(|| serde::de::Error::custom("the number is too large"))?;
        Ok(Self(read))
    }
}

macro_rules! numbered {
    ($($id:ident),+ $(,)?) => {$(
        impl From<$id> for Number {
            fn from(id: $id) -> Self {
                Self(id.value())
            }
        }

        impl From<&$id> for Number {
            fn from(id: &$id) -> Self {
                Self::from(*id)
            }
        }

        impl From<Number> for $id {
            fn from(number: Number) -> Self {
                Self::from_value(number.0)
            }
        }
    )+};
}

numbered!(
    ClipId,
    CompoundId,
    EffectId,
    FolderId,
    InstrumentId,
    LinkGroupId,
    MarkerId,
    MaskId,
    MediaId,
    MotionId,
    NoteId,
    ObjectId,
    PatternId,
    ShareId,
    TableId,
    TrackId,
    TransitionId,
);
