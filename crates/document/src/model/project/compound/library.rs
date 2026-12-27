//! Составной клип как материал библиотеки: имя, где он используется и как уходит из проекта.

use super::{Compound, Project, SequenceId};
use crate::model::ids::{ClipId, CompoundId};
use crate::model::project::{ClipContent, ClipSpec, EditOutcome, Speed};
use crate::model::time::{Time, TimeRange};

/// Почему действие над составным клипом не выполнено.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundOpError {
    NotFound,
    /// Его показывают клипы монтажа.
    InUse,
    /// Сейчас открыт он сам.
    IsOpen,
    EmptyName,
}

impl ClipSpec {
    /// Составной клип целиком, начиная с `start`. Поток — картинка, а если внутри один звук, то он.
    pub fn compound(compound: &Compound, start: Time) -> Option<Self> {
        let end = start.checked_add(compound.length()).ok()?;
        Some(Self {
            name: compound.name().to_owned(),
            content: ClipContent::Compound(compound.id()),
            text_presentation: None,
            stream: compound.streams().primary(),
            timeline: TimeRange::new(start, end).ok()?,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        })
    }
}

impl Project {
    /// Клипы всех монтажей, которые показывают этот составной клип.
    pub fn clips_using_compound(&self, id: CompoundId) -> Vec<ClipId> {
        self.clips_everywhere()
            .filter(|clip| clip.compound() == Some(id))
            .map(super::Clip::id)
            .collect()
    }

    /// Переименовывает составной клип вместе со всеми его копиями на дорожках.
    pub(crate) fn rename_compound(
        &mut self,
        id: CompoundId,
        name: &str,
    ) -> Result<EditOutcome, CompoundOpError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CompoundOpError::EmptyName);
        }
        let entry = self
            .compounds
            .list
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(CompoundOpError::NotFound)?;
        if entry.name == name {
            return Ok(EditOutcome::Unchanged);
        }
        name.clone_into(&mut entry.name);
        for sequence in self.sequences_showing(id) {
            self.in_sequence(sequence, |project| {
                project
                    .tracks
                    .iter_mut()
                    .flat_map(|track| &mut track.clips)
                    .filter(|clip| clip.compound() == Some(id))
                    .for_each(|clip| name.clone_into(&mut clip.name));
            })?;
        }
        Ok(EditOutcome::Changed)
    }

    /// Убирает из проекта составной клип, который нигде не показан.
    pub(crate) fn remove_compound(&mut self, id: CompoundId) -> Result<(), CompoundOpError> {
        if self.compound(id).is_none() {
            return Err(CompoundOpError::NotFound);
        }
        if self.open_sequence() == SequenceId::Compound(id) {
            return Err(CompoundOpError::IsOpen);
        }
        if !self.clips_using_compound(id).is_empty() {
            return Err(CompoundOpError::InUse);
        }
        self.compounds.list.retain(|entry| entry.id != id);
        self.compounds.shelf.remove(&SequenceId::Compound(id));
        Ok(())
    }

    pub(super) fn sequences_showing(&self, id: CompoundId) -> Vec<SequenceId> {
        self.sequences()
            .filter(|(_, montage)| montage.clips().any(|clip| clip.compound() == Some(id)))
            .map(|(sequence, _)| sequence)
            .collect()
    }

    /// «Compound 1», «Compound 2»…: первое имя, которого ещё нет.
    ///
    /// Собранное из титров и фигур зовётся графикой.
    pub(super) fn next_compound_name(&self, holds_graphic: bool) -> String {
        let kind = if holds_graphic { "Graphic" } else { "Compound" };
        self.free_name(|number| format!("{kind} {number}"))
    }

    pub(super) fn name_for_copy(&self, original: &str) -> String {
        self.free_name(|number| match number {
            1 => format!("{original} copy"),
            _ => format!("{original} copy {number}"),
        })
    }

    /// Имя файла, а если так уже что-то зовут — с номером.
    pub(super) fn free_compound_name(&self, wanted: &str) -> String {
        self.free_name(|number| match number {
            1 => wanted.to_owned(),
            _ => format!("{wanted} {number}"),
        })
    }

    fn free_name(&self, name: impl Fn(usize) -> String) -> String {
        let taken = |name: &String| self.compounds.list.iter().any(|entry| entry.name == *name);
        // Имён на одно больше, чем составных клипов: хотя бы одно свободно.
        let candidates = 1..=self.compounds.list.len() + 1;
        let last = candidates.end().to_owned();
        candidates
            .map(&name)
            .find(|candidate| !taken(candidate))
            .unwrap_or_else(|| name(last))
    }
}
