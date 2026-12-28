//! Кто за кого держится: родители, соседи, маски и предметы, за которыми следят.
use super::{
    Breaches, Rule,
    changes::{Changes, ClipApart},
};
use crate::model::{
    difference::DocumentObject,
    ids::ClipId,
    project::{Project, SequenceId, place::Place},
};
use std::collections::HashSet;

impl Project {
    /// Чего открытие файла не досчиталось бы: связей с пропавшими клипами и предметами и связей по кругу.
    pub(super) fn check_ties(&self, changes: &Changes<'_>, found: &mut Breaches) {
        if let Some(circle) = self.sound_circle() {
            let clips = circle.into_iter().map(DocumentObject::Clip);
            found.note(Rule::TieCircle, Place::MAIN, clips);
        }
        for apart in &changes.montages {
            self.check_leads(apart.sequence, found);
        }
        if !could_untie(changes) {
            return;
        }
        let mut repaired = self.clone();
        repaired.drop_lost_parents_everywhere();
        repaired.drop_lost_follows();
        // Чинить нечего почти всегда, и тогда документ остался той же памятью.
        if repaired.is_same(self) {
            return;
        }
        for (sequence, montage) in self.sequences() {
            let place = Place::of(sequence);
            for clip in montage.clips() {
                let Some(kept) = repaired.clip_in(sequence, clip.id()) else {
                    continue;
                };
                if kept == clip {
                    continue;
                }
                let held = clip.holds_on_to();
                let is_untied = kept.leans_on_others() != clip.leans_on_others()
                    || kept.belonging != clip.belonging
                    || kept.beside != clip.beside
                    || kept.matte != clip.matte;
                let rule = match is_untied {
                    // Все на месте, а связь всё равно пришлось бы снять: она идёт по кругу.
                    true if held.iter().all(|clip| self.has_clip_in(sequence, *clip)) => {
                        Rule::TieCircle
                    }
                    true => Rule::TieLost,
                    false => Rule::ObjectLost,
                };
                let clips = std::iter::once(clip.id()).chain(held);
                found.note(rule, place, clips.map(DocumentObject::Clip));
            }
        }
    }

    fn has_clip_in(&self, sequence: SequenceId, clip: ClipId) -> bool {
        self.clip_in(sequence, clip).is_some()
    }
}

/// Могла ли правка что-нибудь отвязать: перевязала сам клип, убрала того, за кого держатся, или предмет, за которым следят.
fn could_untie(changes: &Changes<'_>) -> bool {
    let is_tied_anew = |one: &ClipApart<'_>| {
        let ties = one.clip.leans_on_others() || one.clip.watches_objects();
        ties && one.was.is_none_or(|was| !one.clip.is_tied_like(was))
    };
    let has_lost_clip = changes.montages.iter().any(|apart| {
        let kept: HashSet<ClipId> = apart.clips().map(|one| one.clip.id()).collect();
        let mut earlier = apart.earlier_clips.iter();
        earlier.any(|clip| !kept.contains(&clip.id()))
    });
    has_lost_clip
        || !changes.now.objects.is_same(&changes.before.objects)
        || changes
            .montages
            .iter()
            .any(|apart| apart.clips().any(is_tied_anew))
}
