//! Новые номера для копии монтажа: в документе ни один номер не встречается дважды.

use super::{Clip, Montage};
use crate::model::creative::Transition;
use crate::model::ids::{ClipId, IdAllocator, LinkGroupId};
use crate::model::marker::Marker;
use std::collections::HashMap;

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
                let copy = ids.clip();
                clips.insert(clip.id, copy);
                clip.id = copy;
                clip.effects = clip.effects.with_fresh_ids(ids);
                clip.masks = clip.masks.with_fresh_ids(ids);
                clip.silhouette = clip.silhouette.with_fresh_ids(ids);
                clip.motions = clip.motions.with_fresh_ids(ids);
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
