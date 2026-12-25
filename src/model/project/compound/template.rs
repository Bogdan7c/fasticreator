//! Графика, пришедшая из шаблона: откуда она и как её содержимое кладут в проект.
use super::{Compound, Project, SequenceId};
use crate::model::{ids::CompoundId, project::ClipOpError};
use std::sync::Arc;

/// Из какого шаблона пришла графика.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TemplateMark {
    /// Номер шаблона: он один у всех его изданий, как бы ни звали файл.
    pub key: u64,
    /// Издание: другое содержимое — другое число.
    pub edition: u64,
}

impl Compound {
    pub(in crate::model::project) const fn with_template(
        mut self,
        mark: Option<TemplateMark>,
    ) -> Self {
        self.template = mark;
        self
    }

    pub const fn template(&self) -> Option<TemplateMark> {
        self.template
    }
}

impl Project {
    /// Графика проекта, пришедшая из шаблона `key`.
    pub fn compound_of_template(&self, key: u64) -> Option<&Compound> {
        let mut compounds = self.compounds().iter();
        compounds.find(|entry| entry.template.is_some_and(|mark| mark.key == key))
    }

    /// `true` — отметка стала другой.
    pub fn mark_template(&mut self, compound: CompoundId, mark: Option<TemplateMark>) -> bool {
        let Some(entry) = self.compounds.find_mut(compound) else {
            return false;
        };
        std::mem::replace(&mut entry.template, mark) != mark
    }

    /// Кладёт в проект графику `id` из посылки. Та, что уже есть, меняет только содержимое: имя, номер и
    /// клипы с их значениями остаются.
    pub(in crate::model::project) fn take_compound(
        &mut self,
        parcel: &Self,
        id: CompoundId,
    ) -> Result<(), ClipOpError> {
        let sequence = SequenceId::Compound(id);
        let missing = ClipOpError::CompoundNotFound;
        let entry = parcel.compound(id).ok_or(missing)?;
        let montage = parcel.montage(sequence).ok_or(missing)?.to_montage();
        let mut entry = entry.clone().with_frame(Some(parcel.frame_inside(id)));
        let shown = self.compounds.open;
        if shown == sequence {
            self.enter_sequence(SequenceId::Root).map_err(|_| missing)?;
        }
        match self.compounds.find_mut(id) {
            Some(known) => {
                entry.name.clone_from(&known.name);
                *known = entry;
            }
            None => {
                entry.name = self.free_compound_name(&entry.name);
                self.compounds.list.push(entry);
            }
        }
        self.compounds.shelf.insert(sequence, Arc::new(montage));
        self.compounds.faces.clear();
        self.enter_sequence(shown).map_err(|_| missing)
    }

    /// Открытый монтаж становится главным, а прежний главный уходит.
    pub(in crate::model::project) fn become_root(&mut self) {
        let compounds = &mut self.compounds;
        if compounds.open != SequenceId::Root {
            // Составной клип, который был открыт, теперь сам и есть главный монтаж.
            if let SequenceId::Compound(open) = compounds.open {
                compounds.list.retain(|entry| entry.id != open);
            }
            compounds.shelf.remove(&SequenceId::Root);
            compounds.open = SequenceId::Root;
        }
        compounds.worn = None;
        compounds.is_one_look = false;
        compounds.beneath = None;
    }

    /// Графика больше не помнит файл, из которого пришла.
    pub(in crate::model::project) fn forget_drawing_files(&mut self) {
        self.compounds
            .list
            .iter_mut()
            .for_each(|entry| entry.file = None);
    }
}
