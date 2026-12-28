//! Слияние одного вида графики, который правили двое.
use super::{Clip, Look, SequenceId};
use crate::model::{
    difference::{Compare, DocumentObject},
    ids::ClipId,
    inherit::{Way, pick},
    project::Place,
    wanted::{Basket, Wanted},
};
use std::collections::{BTreeSet, HashMap};

/// Клипы основы, на которой стоит вид.
pub(in crate::model::project::compound) type BaseClips<'a> = HashMap<ClipId, &'a Clip>;

impl Look {
    /// Сводит вид, каким он стал у каждой из сторон: `[наш, прежний, их]`. `bases` — основа у каждой, `merged` — общая новая.
    ///
    /// Сводятся сохранённые отличия, а не то, что в виде видно: чего вид не менял, то и дальше идёт к нему от основы.
    /// Поэтому каждую сторону сперва ставят на новую основу и только потом сравнивают.
    pub(in crate::model::project::compound) fn merged(
        looks: [&Self; 3],
        bases: &[BaseClips<'_>; 3],
        merged: &BaseClips<'_>,
    ) -> Self {
        let [own, was, now] = looks;
        let ids = looks.iter().flat_map(|look| look.clips.keys());
        let ids: BTreeSet<ClipId> = ids.copied().collect();
        let clips = ids.into_iter().filter_map(|id| {
            let base = *merged.get(&id)?;
            let side = |at: usize| {
                let then = bases[at].get(&id)?;
                let own = looks[at].clips.get(&id);
                Some(own.map_or_else(|| base.clone(), |own| own.inherited(then, base, Way::Look)))
            };
            let clip = match [side(0), side(1), side(2)] {
                [Some(own), Some(was), Some(now)] => own
                    .inherited(&was, &now, Way::Edits)
                    .with_own_labels(Some(base)),
                // Клип появился у одной из сторон, и другая о нём не знает.
                [Some(own), None, _] => own,
                [None, _, Some(now)] => now,
                _ => return None,
            };
            (clip != *base).then_some((id, clip))
        });
        Self {
            id: now.id,
            name: pick(&own.name, &was.name, &now.name),
            clips: clips.collect(),
        }
    }

    /// Ставит вид на другую основу: `[прежняя, новая]`.
    pub(in crate::model::project::compound) fn rebase(
        &mut self,
        [then, base]: [&BaseClips<'_>; 2],
    ) {
        self.clips.retain(|id, own| {
            let (Some(then), Some(base)) = (then.get(id), base.get(id)) else {
                return false;
            };
            *own = own.inherited(then, base, Way::Look);
            *own != **base
        });
    }

    /// Этот вид с выбранным у `now`. Клип вида берут целиком: он помнит отличия от основы, а она у сторон разная.
    pub(in crate::model::project::compound) fn with_taken(
        &self,
        now: &Self,
        [was, theirs, base]: [&BaseClips<'_>; 3],
        (place, basket): (Place, &Basket),
    ) -> Self {
        let picked = basket.at(place);
        let object = DocumentObject::Look {
            compound: match place.sequence {
                SequenceId::Compound(compound) => compound,
                SequenceId::Root => return self.clone(),
            },
            look: self.id,
        };
        let has = |property| picked.takes(object, property);
        let mut taken = self.clone();
        taken.take(now, Wanted::of(&has));
        let ids: BTreeSet<ClipId> = self.clips.keys().chain(now.clips.keys()).copied().collect();
        let clips = ids.into_iter().filter_map(|id| {
            let base = *base.get(&id)?;
            let (from, below) = if basket.takes_look_clip(id, place) {
                (&now.clips, theirs)
            } else {
                (&self.clips, was)
            };
            let own = from.get(&id)?;
            let clip = own
                .inherited(below.get(&id)?, base, Way::Look)
                .with_own_labels(Some(base));
            (clip != *base).then_some((id, clip))
        });
        taken.clips = clips.collect();
        taken
    }
}
