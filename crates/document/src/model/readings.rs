//! Чтения: документ, каким он выглядит из места, где его смотрят.
//!
//! Чтение вида графики или формата кадра раскладывает монтаж заново, а спрашивают его десятки раз за кадр. Поэтому
//! последние чтения держат готовыми. Чтение помнит, из какого снимка, места и каких ответов служб сделано: снимки делят
//! неизменённое, и ответ «это то же самое» стоит сравнения указателей.
use super::{
    ear::HeardSounds,
    knowledge::Knowledge,
    project::{Place, PlaceGone, Project},
    steadiness::SteadyPictures,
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
    made_with: Answers,
    seen: Arc<Project>,
}

/// Ответы служб, от которых чтение зависит. Тел среди них нет: их считают уже по готовому чтению.
#[derive(Debug, Clone, PartialEq)]
struct Answers {
    /// Под этот звук движутся клипы.
    heard: HeardSounds,
    /// По выправленному кадру вещи, привязанные к предметам, встают в другой формат.
    steady: SteadyPictures,
}

impl Answers {
    fn of(knowledge: &Knowledge) -> Self {
        Self {
            heard: knowledge.heard().clone(),
            steady: knowledge.steady_pictures().clone(),
        }
    }
}

impl Readings {
    /// Документ, каким он виден из места `place`.
    pub fn read(
        &mut self,
        document: &Project,
        place: Place,
        knowledge: &Knowledge,
    ) -> Result<Arc<Project>, PlaceGone> {
        let answers = Answers::of(knowledge);
        let known = self.recent.iter().position(|reading| {
            reading.place == place
                && reading.document.is_same(document)
                && reading.made_with == answers
        });
        let reading = match known.and_then(|known| self.recent.remove(known)) {
            Some(reading) => reading,
            None => {
                // Старое уходит до раскладки нового: большой монтаж не лежит в памяти лишний раз.
                self.recent.truncate(KEPT - 1);
                Reading {
                    document: document.clone(),
                    place,
                    made_with: answers,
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
