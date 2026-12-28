//! Независимая копия: составной клип перестаёт делить содержимое с остальными.

use super::renumber::CopiedLinks;
use super::{Look, Project, SequenceId};
use crate::model::band::CopiedMusic;
use crate::model::ids::{ClipId, CompoundId};
use crate::model::project::{ClipContent, ClipOpError, EditOutcome};

impl Project {
    /// Клип и его пара, которые показывают один составной клип: картинка и её звук.
    pub(in crate::model::project) fn compound_halves(
        &self,
        clip: ClipId,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let compound = self.compound_of(clip)?;
        let partners = self.linked_partners(clip).into_iter();
        let same = partners.filter(|other| self.compound_of(*other) == Ok(compound));
        Ok(std::iter::once(clip).chain(same).collect())
    }

    pub(in crate::model::project) fn compound_of(
        &self,
        clip: ClipId,
    ) -> Result<CompoundId, ClipOpError> {
        self.clip(clip)
            .ok_or(ClipOpError::ClipNotFound)?
            .compound()
            .ok_or(ClipOpError::CompoundExpected)
    }

    /// Есть ли у составного клипа другие копии, кроме этого клипа и его пары.
    pub fn shares_compound(&self, clip: ClipId) -> bool {
        let Ok(halves) = self.compound_halves(clip) else {
            return false;
        };
        let compound = self.compound_of(clip).ok();
        self.clips_everywhere()
            .any(|other| other.compound() == compound && !halves.contains(&other.id()))
    }

    /// Отделяет клип: его содержимое копируется, и правки внутри больше не видны в других
    /// копиях. Составные клипы внутри него остаются общими.
    pub(crate) fn make_compound_independent(
        &mut self,
        clip: ClipId,
    ) -> Result<EditOutcome, ClipOpError> {
        let original = self.compound_of(clip)?;
        let halves = self.compound_halves(clip)?;
        for half in &halves {
            self.editable_track_of(*half)?;
        }
        if !self.shares_compound(clip) {
            return Ok(EditOutcome::Unchanged);
        }
        let mut montage = self
            .montage(SequenceId::Compound(original))
            .ok_or(ClipOpError::CompoundNotFound)?
            .to_shared()
            .into_own();
        let copies = montage.renumber(&mut self.ids, &mut CopiedLinks::default());
        let (band, mut music) = (self.band.clone(), CopiedMusic::default());
        let clips = montage.tracks.iter_mut().flat_map(|track| &mut track.clips);
        self.give_own_music(clips, &band, &mut music);
        let source = self
            .compound(original)
            .ok_or(ClipOpError::CompoundNotFound)?;
        let (length, streams, file) = (source.length, source.streams, source.file.clone());
        let ends = source.ends;
        let mut chart = source.chart.clone();
        let (looks, mut outside) = (source.looks.clone(), source.outside.clone());
        let source_name = source.name.clone();
        let mut looks: Vec<Look> = looks
            .into_iter()
            .map(|look| look.for_copy(&copies, &mut self.ids))
            .collect();
        for look in &mut looks {
            self.give_own_music(look.clips_mut(), &band, &mut music);
        }
        // Имена ручек прежние: значения, которые выбрал клип, остаются при нём.
        outside.retain_mut(|knob| {
            knob.move_to_copy(&|socket| {
                let mut copies = copies.iter();
                copies.find_map(|(own, copy)| own.same_place_in(copy, socket))
            })
        });
        if let Some(chart) = &mut chart {
            // Детали диаграммы переезжают в копию вместе с самими клипами.
            chart.clips = std::mem::take(&mut chart.clips)
                .into_iter()
                .filter_map(|(slot, clip)| {
                    let mut pairs = copies.iter();
                    pairs.find_map(|(own, copy)| (own.id() == clip).then(|| (slot, copy.id())))
                })
                .collect();
        }
        let name = self.name_for_copy(&source_name);
        let copy = self.add_compound(name.clone(), montage);
        // Опустевший составной клип помнит прежнюю длину, и копия обязана помнить её же.
        if let Some(copy) = self
            .compounds
            .list
            .iter_mut()
            .find(|entry| entry.id == copy)
        {
            copy.length = length;
            copy.streams = streams;
            copy.file = file;
            copy.ends = ends;
            copy.outside = outside;
            copy.looks = looks;
            copy.chart = chart;
        }
        for half in halves {
            let clip = self.editable_clip_mut(half)?;
            clip.content = ClipContent::Compound(copy);
            clip.name.clone_from(&name);
        }
        Ok(EditOutcome::Changed)
    }
}
