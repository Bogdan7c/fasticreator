//! Трёхстороннее слияние: два документа, выросшие из одного, становятся одним.
//!
//! Один путь у отмены чужими глазами, у правки от прежней версии и у веток. Сначала сверяют, что каждый занял
//! ([`crate::model::dispute`]): одно и то же — спор, и сливать нечего. Затем сходятся сами значения, по номерам объектов и
//! относительно соседей. Наконец пересчитывают показанное и сверяют итог с правилами документа: порознь правки верны, а
//! вместе могут его сломать, и это тоже спор.
//!
//! Чью правку назвали первой, для итога не важно.
mod montage;
mod registers;

use super::{Place, Project, Rule, SequenceId, Track, TrackKind};
use crate::model::{
    difference::DocumentObject,
    dispute::{Claim, Claims, Part, Unit},
    knowledge::Knowledge,
    labour,
};
pub(super) use montage::merge_montage;
use std::collections::BTreeSet;

/// Документ, от которого двое пошли в разные стороны, и куда они пришли. Приходят и остаются в начале.
#[derive(Debug, Clone, Copy)]
pub struct Sides<'a> {
    pub base: &'a Project,
    pub ours: &'a Project,
    pub theirs: &'a Project,
}

/// Почему две правки не сошлись.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    /// Обе заняли одно и то же.
    SamePart,
    /// Обе поставили своё на одно свободное место.
    SameSpot,
    /// Порознь правки верны, а вместе нарушают правило.
    Broken(Rule),
}

/// Спор о части документа. Какой она была и какой её хочет каждый, читают в трёх снимках по её имени.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dispute {
    pub reason: Reason,
    /// Что заняла наша правка.
    pub ours: Unit,
    /// Что заняла чужая.
    pub theirs: Unit,
}

impl Sides<'_> {
    /// Те же стороны, названные наоборот.
    #[must_use]
    pub const fn swapped(self) -> Self {
        Self {
            base: self.base,
            ours: self.theirs,
            theirs: self.ours,
        }
    }

    /// Сводит обе правки в один документ. Споры — перечнем, и документа тогда нет.
    pub fn merge(self, knowledge: &Knowledge) -> Result<Project, Vec<Dispute>> {
        labour::note();
        // Сходиться нечему: один из двоих не менял ничего.
        if self.theirs.is_same(self.base) {
            return Ok(self.ours.clone());
        }
        if self.ours.is_same(self.base) {
            return Ok(self.theirs.clone());
        }
        let ours = self.ours.claims_since(self.base);
        let theirs = self.theirs.claims_since(self.base);
        self.merge_claimed([&ours, &theirs], knowledge)
    }

    /// То же, когда занятое обеими правками уже известно.
    pub(crate) fn merge_claimed(
        self,
        claims: [&Claims; 2],
        knowledge: &Knowledge,
    ) -> Result<Project, Vec<Dispute>> {
        let disputes = same_parts(claims);
        if !disputes.is_empty() {
            return Err(disputes);
        }
        let mut merged = self.joined();
        self.ensure_sound(&merged, claims)?;
        let before = merged.clone();
        merged.settle(self, knowledge);
        if merged.is_same(&before) {
            return Ok(merged);
        }
        // Пересчитанное тоже обязано быть верным. Сегодня пересчёт правил не нарушает: новую длину графики и её копий занимает
        // тот, кто её сменил. Сверка стоит гроши и ловит правило, которое забудут занять.
        self.ensure_sound(&merged, claims)?;
        Ok(merged)
    }

    /// Всё, что занесли обе правки, без пересчёта показанного.
    fn joined(self) -> Project {
        let mut merged = self.merged_registers();
        let montage = |project: &Project| project.montage.clone();
        merged.montage =
            merge_montage([montage(self.ours), montage(self.base), montage(self.theirs)]);
        for one in [self.ours, self.theirs] {
            merged.rejoin(one);
        }
        merged
    }

    /// Обе правки верны, а итог — нет: значит, они задели друг друга так, как по одним частям не видно.
    fn ensure_sound(self, merged: &Project, claims: [&Claims; 2]) -> Result<(), Vec<Dispute>> {
        let breaches = merged.breaches_since(self.ours).into_iter();
        let known: Vec<_> = self.theirs.breaches_since(self.base);
        let breaches = breaches.filter(|breach| !known.contains(breach));
        let broken = breaches.map(|one| (Reason::Broken(one.rule), one.place, one.objects));
        // Спор — только если место было свободно у обоих: сложенное одним остаётся сложенным, чью правку ни назови первой.
        let clips = merged.crowded_since(self.ours).into_iter();
        let beside = merged.crowded_since(self.theirs);
        let clips = clips.filter(|pair| beside.contains(pair)).map(|pair| {
            let clips = pair.clips.map(DocumentObject::Clip);
            (Reason::SameSpot, Place::of(pair.sequence), clips.to_vec())
        });
        let markers = self.crowded_markers(merged).into_iter();
        let mut disputes: Vec<Dispute> = broken
            .chain(clips)
            .chain(markers)
            .map(|(reason, place, objects)| told(reason, place, &objects, claims))
            .collect();
        disputes.sort_unstable();
        disputes.dedup();
        if disputes.is_empty() {
            Ok(())
        } else {
            Err(disputes)
        }
    }

    /// Маркеры, которые двое поставили в один кадр: рукой второго туда не поставить.
    fn crowded_markers(self, merged: &Project) -> Vec<(Reason, Place, Vec<DocumentObject>)> {
        let frame = merged.settings.frame_rate().frame_duration();
        let mut crowded = Vec::new();
        for (sequence, montage) in merged.sequences() {
            let is_known = |pair: [_; 2]| {
                [self.ours, self.theirs].iter().any(|side| {
                    let markers = side.montage(sequence).map(|montage| montage.markers());
                    let mut near = markers.unwrap_or_default().windows(2);
                    near.any(|near| [near[0].id(), near[1].id()] == pair)
                })
            };
            for pair in montage.markers().windows(2) {
                let pair = [&pair[0], &pair[1]];
                let gap = pair[1].at().ticks() - pair[0].at().ticks();
                let ids = pair.map(|marker| marker.id());
                if gap < frame.ticks() && !is_known(ids) {
                    let markers = ids.map(DocumentObject::Marker).to_vec();
                    crowded.push((Reason::SameSpot, Place::of(sequence), markers));
                }
            }
        }
        crowded
    }
}

/// Одно и то же, занятое обеими правками.
fn same_parts([ours, theirs]: [&Claims; 2]) -> Vec<Dispute> {
    let disputed = ours.disputed_by(theirs).into_iter();
    let mut disputes: Vec<Dispute> = disputed
        .map(|(own, other)| Dispute {
            reason: Reason::SamePart,
            ours: own.unit,
            theirs: other.unit,
        })
        .collect();
    disputes.sort_unstable();
    disputes
}

/// Спор о нарушении: у каждого назван тот из виновных, кого он менял.
fn told(reason: Reason, place: Place, objects: &[DocumentObject], claims: [&Claims; 2]) -> Dispute {
    let whole = |object| Unit {
        object,
        place,
        part: Part::Whole,
    };
    // Первый раз ищут среди названных, а у правила с одним виновным второго назвать нечем: спорят о нём же.
    let of = |claims: &Claims| {
        let is_named = |claim: &&Claim| objects.contains(&claim.unit.object);
        claims.iter().find(is_named).map(|claim| claim.unit)
    };
    let [ours, theirs] = claims.map(of);
    let any = whole(objects.first().copied().unwrap_or(DocumentObject::Project));
    Dispute {
        reason,
        ours: ours.unwrap_or(any),
        theirs: theirs.unwrap_or(any),
    }
}

impl Project {
    /// Пересчитывает всё, что следует из записанного: длину графики, показанное снаружи, имена дорожек.
    pub(super) fn settle(&mut self, sides: Sides<'_>, knowledge: &Knowledge) {
        let stored = self.clone();
        let heard = knowledge.hear(self);
        let mut settled = heard.clone();
        settled.follow_compounds();
        settled.tie_together(knowledge);
        for side in [sides.ours, sides.theirs] {
            settled.keep_merged_centers(&knowledge.hear(side), sides.base, knowledge);
        }
        settled.drop_emptied_tracks(sides);
        settled.renumber_tracks(sides);
        settled.drop_unplayed();
        *self = knowledge.store(settled, (&stored, &heard));
    }

    /// Дорожки, с которых один унёс одни клипы, а другой — остальные: рукой одного они ушли бы вместе с последним.
    ///
    /// Дорожка, которую кто-то опустошил один и оставил, остаётся. Остаётся и та, на которой тем временем что-то настроили:
    /// иначе чужой эффект или громкость пропали бы молча.
    fn drop_emptied_tracks(&mut self, sides: Sides<'_>) {
        let held = |project: &Project| -> BTreeSet<_> {
            let montages = project.sequences();
            let tracks = montages.flat_map(|(_, montage)| montage.tracks());
            let held = tracks.filter(|track| !track.clips().is_empty());
            held.map(|track| track.id()).collect()
        };
        let empty = self.sequences().any(|(_, montage)| {
            let mut tracks = montage.tracks().iter();
            tracks.any(|track| track.clips().is_empty())
        });
        if !empty {
            return;
        }
        let held = [sides.ours, sides.theirs].map(held);
        let is_held = |track| held.iter().all(|held| held.contains(&track));
        let montages = sides.base.sequences();
        let tracks = montages.flat_map(|(_, montage)| montage.tracks().to_vec());
        let known: Vec<Track> = tracks.filter(|track| is_held(track.id())).collect();
        let is_spent = |track: &Track| known.iter().any(|was| track.is_untouched_since(was));
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let swept = self.in_sequence(sequence, |project| project.remove_tracks(is_spent));
            debug_assert!(swept.is_ok(), "монтаж только что перечислен");
        }
    }

    /// Имена, которые программа дала дорожкам: двое, добавив по дорожке, назвали обе «V2». Монтаж, где дорожки менял один,
    /// остаётся с его именами.
    fn renumber_tracks(&mut self, sides: Sides<'_>) {
        let list = |project: &Project, sequence| -> Vec<_> {
            let montage = project.montage(sequence);
            let tracks = montage.map(|montage| montage.tracks()).unwrap_or_default();
            tracks
                .iter()
                .map(|track| (track.id(), track.kind()))
                .collect()
        };
        let sequences: Vec<SequenceId> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let [ours, was, theirs] =
                [sides.ours, sides.base, sides.theirs].map(|project| list(project, sequence));
            if ours == was || theirs == was {
                continue;
            }
            let renamed = self.in_sequence(sequence, |project| {
                for kind in [TrackKind::Video, TrackKind::Text, TrackKind::Audio] {
                    project.close_number_gaps(kind);
                }
            });
            debug_assert!(renamed.is_ok(), "монтаж только что перечислен");
        }
    }
}
