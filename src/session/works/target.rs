//! Отсчёт у просьбы: что работа заменит своим и что служба обязана помнить, пока просьбу ещё могут продолжить.
use kernel::{AS_NEW, REPLACED, SPARED};
use std::{
    any::Any,
    hash::{DefaultHasher, Hash, Hasher as _},
    sync::{Arc, Mutex, PoisonError},
};

/// То, что службе держать, пока просьба ещё может продолжиться: её повторят или составят по ней следующую. Сама работа к тому времени кончилась, и поручения её нет. Отпускает это тот, кто
/// просьбу помнит, вместе с нею.
#[derive(Default)]
pub(super) struct Kept(Mutex<Vec<Arc<dyn Any + Send + Sync>>>);

impl Kept {
    pub fn keep(&self, own: Arc<dyn Any + Send + Sync>) {
        // Под замком только список: паника соседа его не портит.
        let kept = self.0.lock();
        kept.unwrap_or_else(PoisonError::into_inner).push(own);
    }
}

/// То, что лежит в документе и что работа заменит своим.
pub struct Replaced {
    name: String,
    print: u64,
    is_spared: bool,
}

impl Replaced {
    /// Под каким именем и с каким отпечатком он лежит среди входов.
    pub(super) fn into_input(self) -> (String, u64) {
        let kind = if self.is_spared { SPARED } else { REPLACED };
        (format!("{kind}{}", self.name), self.print)
    }

    /// `name` увидит заказчик, если это тем временем изменят: «path», «track:4». `now` — всё, что пропадёт, когда ляжет найденное.
    pub fn of(name: impl Into<String>, now: &impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        now.hash(&mut hasher);
        let print = match hasher.finish() {
            AS_NEW => !AS_NEW,
            print => print,
        };
        Self {
            name: name.into(),
            print,
            is_spared: false,
        }
    }

    /// То, чего ещё никто не касался, каким оно и появляется в проекте.
    pub fn as_new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            print: AS_NEW,
            is_spared: false,
        }
    }

    /// Эта работа его оставит, каким оно есть. Но повтор посчитает заново и заменить уже мог бы, поэтому помнят и его. Перемена в нём работе не мешает.
    #[must_use]
    pub fn spared(self) -> Self {
        Self {
            is_spared: true,
            ..self
        }
    }
}
