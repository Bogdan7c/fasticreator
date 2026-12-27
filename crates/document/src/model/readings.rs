//! Чтения: документ, каким он выглядит из места, где его смотрят.
//!
//! Чтение вида графики или формата кадра раскладывает монтаж заново, а спрашивают его десятки раз за кадр. Поэтому
//! последние чтения держат готовыми. Чтение помнит, из какого снимка, места и услышанного сделано: снимки делят
//! неизменённое, и ответ «это то же самое» стоит сравнения указателей.
use super::{
    ear::HeardSounds,
    knowledge::Knowledge,
    project::{Place, PlaceGone, Project},
};
use std::{collections::VecDeque, sync::Arc};

/// Сколько чтений держат готовыми: показанное и основа жеста. На ответы предел не влияет, забытое прочтут заново, а каждое
/// лишнее — это целая раскладка большого монтажа в памяти.
const KEPT: usize = 2;

/// Последние чтения одного клиента, свежие впереди.
#[derive(Debug, Default)]
pub struct Readings {
    recent: VecDeque<Reading>,
}

#[derive(Debug)]
struct Reading {
    document: Project,
    place: Place,
    /// Под этот звук движутся клипы. Остальное посчитанное раскладку не меняет: его читают вместе с документом.
    heard: HeardSounds,
    seen: Arc<Project>,
}

impl Readings {
    /// Документ, каким он виден из места `place`.
    pub fn read(
        &mut self,
        document: &Project,
        place: Place,
        knowledge: &Knowledge,
    ) -> Result<Arc<Project>, PlaceGone> {
        let known = self.recent.iter().position(|reading| {
            reading.place == place
                && reading.document.is_same(document)
                && reading.heard == *knowledge.heard()
        });
        let reading = match known.and_then(|known| self.recent.remove(known)) {
            Some(reading) => reading,
            None => {
                // Старое уходит до раскладки нового: большой монтаж не лежит в памяти лишний раз.
                self.recent.truncate(KEPT - 1);
                Reading {
                    document: document.clone(),
                    place,
                    heard: knowledge.heard().clone(),
                    seen: Arc::new(document.seen_from(place, knowledge)?),
                }
            }
        };
        let seen = Arc::clone(&reading.seen);
        self.recent.push_front(reading);
        Ok(seen)
    }
}

#[cfg(test)]
#[path = "readings_tests.rs"]
mod tests;
