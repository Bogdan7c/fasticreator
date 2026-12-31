//! Счёт, который уступает видеокарту глазам, а плёнки — экспорту и очистке кеша.
use crate::{
    engine::{
        cache_gate::{CacheGates, Writing},
        cache_kind::CacheKind,
    },
    session::works::underway::{Eyes, Underway},
};
use media_engine::error::EngineError;
use std::{cell::Cell, time::Duration};

/// Полка, на которую кладут готовое.
#[derive(Clone)]
pub(super) struct Shelf {
    gates: CacheGates,
    kind: CacheKind,
}

impl Shelf {
    pub fn of(gates: &CacheGates, kind: CacheKind) -> Self {
        Self {
            gates: gates.clone(),
            kind,
        }
    }

    /// Другое число — полку с тех пор очищали.
    pub fn era(&self) -> u64 {
        self.gates.era(self.kind)
    }

    /// Занимает полку, пока жив ответ: её не очистят. Очищают прямо сейчас — ждёт конца. `None` — велели бросить.
    pub fn write(&self, should_stop: &dyn Fn() -> bool) -> Option<Writing> {
        self.gates.write(self.kind, should_stop)
    }
}

/// Что помешало считать дальше.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hindrance {
    /// Плёнки нужны экспорту.
    Exporting,
    /// Полку очистили, и плёнки в руках больше ничьи.
    Cleared,
}

/// Считает `count`, спрашивая перед каждым кадром, нужно ли ещё. Пока человек смотрит показ, вопрос висит, и счёт стоит. Начался экспорт или полку очистили — счёт бросают
/// вместе с открытыми файлами и зовут снова: посчитанное лежит на диске, и продолжают с того же кадра, а после очистки — с первого. [`EngineError::Cancelled`] — велели
/// остановиться.
///
/// В ответе — занятая полка: всё посчитанное лежит на ней, и стереть его, пока о готовом не сказали, нельзя.
///
/// Покоя руки не ждут: маску видно прямо под ней.
pub(super) fn giving_way(
    underway: &Underway<'_>,
    shelf: &Shelf,
    mut count: impl FnMut(&dyn Fn() -> bool) -> Result<(), EngineError>,
) -> Result<Writing, EngineError> {
    let should_stop = || {
        underway.step();
        underway.should_stop()
    };
    // Занимают полку на мгновение. На весь счёт нельзя: он ждёт и показа, и экспорта, а очистка стояла бы вместе с ним.
    let write = || shelf.write(&should_stop).ok_or(EngineError::Cancelled);
    loop {
        if !underway.wait_until_free(Duration::ZERO) {
            return Err(EngineError::Cancelled);
        }
        let era = write()?.era();
        let hindrance = Cell::new(None);
        let is_wanted = || {
            // Ждут и чужую очередь нейросетей, и плёнку: каждый вопрос — признак жизни.
            underway.step();
            if shelf.era() != era {
                hindrance.set(Some(Hindrance::Cleared));
                return false;
            }
            match underway.wait_for_eyes() {
                Eyes::Free => true,
                Eyes::Exporting => {
                    hindrance.set(Some(Hindrance::Exporting));
                    false
                }
                Eyes::Stop => false,
            }
        };
        match count(&is_wanted) {
            Ok(()) => {
                let writing = write()?;
                if writing.era() == era {
                    return Ok(writing);
                }
            }
            Err(EngineError::Cancelled) if hindrance.get().is_some() => {}
            // Плёнка пропала прямо под рукой, и отказ — не её вина.
            Err(_) if !underway.should_stop() && shelf.era() != era => {}
            Err(error) => return Err(error),
        }
    }
}
