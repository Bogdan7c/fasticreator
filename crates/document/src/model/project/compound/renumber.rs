//! Новые номера для копии монтажа: в документе ни один номер не встречается дважды.

use super::{Clip, Compound, Montage, Project, SequenceId};
use crate::model::creative::Transition;
use crate::model::ids::{ClipId, IdAllocator, LinkGroupId};
use crate::model::marker::Marker;
use std::collections::{HashMap, HashSet};

/// Какие связи клипов во что превратились. Картинку и звук одного составного клипа копируют
/// по отдельности, а связь между ними должна остаться общей.
#[derive(Debug, Default)]
pub(super) struct CopiedLinks(HashMap<LinkGroupId, LinkGroupId>);

impl CopiedLinks {
    fn copy_of(&mut self, link: LinkGroupId, ids: &mut IdAllocator) -> LinkGroupId {
        *self.0.entry(link).or_insert_with(|| ids.group())
    }
}

impl Clip {
    /// Копия становится отдельным клипом: свой номер получают и она, и всё, что на ней лежит. Общий номер у двух клипов
    /// испортил бы файл проекта.
    pub(in crate::model::project) fn become_another(&mut self, ids: &mut IdAllocator) {
        self.id = ids.clip();
        self.effects = self.effects.with_fresh_ids(ids);
        self.masks = self.masks.with_fresh_ids(ids);
        self.silhouette = self.silhouette.with_fresh_ids(ids);
        self.motions = self.motions.with_fresh_ids(ids);
    }

    /// Номера всего, что лежит на клипе: эффектов, их папок, масок и движений.
    fn numbers_inside(&self) -> HashSet<u64> {
        let effects = self.effects.instances().iter();
        let folders = self.effects.folders().iter();
        let masks = self.all_masks();
        let motions = self.motions.as_slice().iter();
        let of_effects = effects.map(|one| one.id().value());
        let of_effects = of_effects.chain(folders.map(|one| one.id.value()));
        let rest = masks.map(|(_, mask)| mask.id().value());
        let rest = rest.chain(motions.map(|one| one.id().value()));
        of_effects.chain(rest).collect()
    }

    /// Этот клип вида под номерами копии. `copies` — все клипы содержимого: какими были и какими стали.
    pub(super) fn numbered_as(
        &self,
        copies: &[(Self, Self)],
        ids: &mut IdAllocator,
    ) -> Option<Self> {
        let (own, copy) = copies.iter().find(|(own, _)| own.id == self.id)?;
        let mut numbered = self.clone();
        numbered.effects = self.effects.numbered_as(&own.effects, &copy.effects, ids);
        numbered.masks = self.masks.numbered_as(&own.masks, &copy.masks, ids);
        numbered.silhouette = self
            .silhouette
            .numbered_as(&own.silhouette, &copy.silhouette, ids);
        numbered.motions = self.motions.numbered_as(&own.motions, &copy.motions, ids);
        numbered.stand_like(copy);
        let copy_of = |id: ClipId| {
            let mut copies = copies.iter();
            copies.find_map(|(own, copy)| (own.id == id).then_some(copy.id))
        };
        numbered.move_leads(copies);
        numbered.move_parents(copy_of);
        numbered.move_matte(copy_of);
        numbered.move_beside(copy_of);
        Some(numbered)
    }
}

impl Project {
    /// Исправляет виды из прежних файлов. Номера новому раздавали в каждом виде отдельно, и эффект вида мог получить номер,
    /// который в основе носит другая вещь. Пока вид лежит рядом, этого не видно, а стань он содержимым — проект больше не
    /// открылся бы. `taken` — все номера, занятые вне видов.
    pub(in crate::model::project) fn renumber_clashing_looks(&mut self, taken: &HashSet<u64>) {
        let dressed = self.compounds().iter().filter(|one| one.looks().len() > 1);
        let dressed: Vec<_> = dressed.map(Compound::id).collect();
        for compound in dressed {
            let sequence = SequenceId::Compound(compound);
            let montage = self.montage(sequence).into_iter();
            let base: Vec<Clip> = montage.flat_map(|one| one.clips()).cloned().collect();
            let has_clash = |own: &Clip| {
                let shared = base.iter().find(|clip| clip.id == own.id);
                let shared = shared.map(Clip::numbers_inside).unwrap_or_default();
                let inside = own.numbers_inside();
                let own = inside.difference(&shared);
                own.into_iter().any(|number| taken.contains(number))
            };
            let looks = self.looks_of(sequence).iter();
            let clashing: Vec<_> = looks
                .flat_map(|look| look.clips().map(|own| (look.id(), own.clone())))
                .filter(|(_, own)| has_clash(own))
                .collect();
            if clashing.is_empty() {
                continue;
            }
            // Основа своих номеров не меняет, поэтому общее с ней остаётся общим, а своё вида получает новые.
            let same: Vec<_> = base
                .iter()
                .map(|clip| (clip.clone(), clip.clone()))
                .collect();
            for (look, own) in clashing {
                let renamed = own.numbered_as(&same, &mut self.ids);
                let place = self.look_clip_mut(sequence, look, own.id);
                if let (Some(place), Some(renamed)) = (place, renamed) {
                    *place = renamed;
                }
            }
        }
    }
}

impl Montage {
    /// Выдаёт новые номера всему содержимому. Возвращает пары «клип, каким он был, и он же под новым
    /// номером».
    pub(super) fn renumber(
        &mut self,
        ids: &mut IdAllocator,
        links: &mut CopiedLinks,
    ) -> Vec<(Clip, Clip)> {
        let mut clips: HashMap<ClipId, ClipId> = HashMap::new();
        let mut copies = Vec::new();
        for track in &mut self.tracks {
            track.id = ids.track();
            track.effects = track.effects.with_fresh_ids(ids);
            for clip in &mut track.clips {
                let own = clip.clone();
                clip.become_another(ids);
                clips.insert(own.id, clip.id);
                clip.link = clip.link.map(|link| links.copy_of(link, ids));
                copies.push((own, clip.clone()));
            }
            track.invalidate_clip_intervals();
        }
        for clip in self.tracks.iter_mut().flat_map(|track| &mut track.clips) {
            clip.move_leads(&copies);
            clip.move_parents(|parent| clips.get(&parent).copied());
            clip.move_matte(|source| clips.get(&source).copied());
            clip.move_beside(|neighbour| clips.get(&neighbour).copied());
        }
        self.transitions = self
            .transitions
            .iter()
            .filter_map(|transition| {
                Some(Transition::new(
                    ids.transition(),
                    transition.joint().moved(|clip| clips.get(&clip).copied())?,
                    transition.duration(),
                    transition.kind().clone(),
                ))
            })
            .collect::<Vec<_>>()
            .into();
        self.markers = self
            .markers
            .iter()
            .map(|marker| {
                let mut copy = Marker::new(ids.marker(), marker.at());
                copy.set_name(marker.name().map(str::to_owned));
                copy
            })
            .collect::<Vec<_>>()
            .into();
        copies
    }
}
