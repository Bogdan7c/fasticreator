//! Пробный прогон: каким документ стал бы после команд.
use super::{Basis, CommandError, EditorCommand, apply_to};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};

/// Итог прогона. Документ, который пробовали, остаётся прежним: ни версии, ни записи истории у пробы нет.
///
/// Команды идут тем же путём, что и настоящие, поэтому показанное до щелчка — это и есть то, что получится после него.
#[derive(Debug, Clone)]
pub struct Rehearsal {
    document: Project,
    place: Place,
    refused: Vec<CommandError>,
}

impl Rehearsal {
    /// Выполняет команды по порядку над копией документа. Каждая сама по себе: отказ одной остальным не мешает.
    pub fn of(
        document: &Project,
        place: Place,
        commands: impl IntoIterator<Item = EditorCommand>,
        knowledge: &Knowledge,
    ) -> Self {
        let mut document = document.clone();
        let mut refused = Vec::new();
        for command in commands {
            let done = apply_to(&mut document, place, command, Basis::AsShown(knowledge));
            refused.extend(done.err());
        }
        // Команда могла убрать и само место, например вид, на который смотрят.
        let place = document.nearest_place(place);
        Self {
            document,
            place,
            refused,
        }
    }

    pub const fn document(&self) -> &Project {
        &self.document
    }

    pub fn into_document(self) -> Project {
        self.document
    }

    pub const fn place(&self) -> Place {
        self.place
    }

    /// Каким его видно из места, где пробовали.
    pub fn seen(&self, knowledge: &Knowledge) -> Project {
        let seen = self.document.seen_from(self.place, knowledge);
        // Место проверено при прогоне, поэтому запасной путь не понадобится.
        seen.unwrap_or_else(|_| self.document.clone())
    }

    /// Отказы по порядку команд.
    pub fn refused(&self) -> &[CommandError] {
        &self.refused
    }
}

#[cfg(test)]
#[path = "tests/rehearsal.rs"]
mod tests;
