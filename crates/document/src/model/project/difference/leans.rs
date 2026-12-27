//! На что правка опирается, хотя сама этого не меняет: в списке перемен такого не видно.
use super::{Place, Project, SequenceId};
use crate::model::{
    difference::{DocumentObject, ObjectChange, Property},
    dispute::{CLIP_PLACE, COPIES, LENGTH, LINK, LOOKS, Part, TEXT_LETTERS, Unit, Written},
    ids::ClipId,
    project::Clip,
    text::{PARTS, WORDS},
};

/// Поля, перемена которых сдвигает клип на таймлайне.
const MOVES: [&str; 6] = [
    "track",
    "timeline",
    "source_start",
    "speed",
    "motion",
    "content_length",
];

impl Written {
    fn has(&self, wanted: impl Fn(&Property) -> bool) -> bool {
        matches!(&self.change, ObjectChange::Changed(changed) if changed.iter().any(wanted))
    }

    fn has_field(&self, fields: &[&str]) -> bool {
        self.has(|one| matches!(one, Property::Field(field) if fields.contains(field)))
    }

    fn lean(&mut self, object: DocumentObject, part: &'static str) {
        self.leans.push(Unit {
            object,
            place: Place::of(self.place.sequence),
            part: Part::Named(part),
        });
    }
}

impl Project {
    /// Дописывает к переменам, на что они опираются.
    pub(super) fn note_leans(&self, before: &Self, written: &mut [Written]) {
        for one in written {
            match one.object {
                DocumentObject::Transition(_) => self.lean_on_joint(before, one),
                DocumentObject::Clip(clip) => self.lean_of_clip(before, clip, one),
                DocumentObject::Look { compound, .. } => one.leans.push(Unit {
                    object: DocumentObject::Compound(compound),
                    place: Place::MAIN,
                    part: Part::Named(LOOKS),
                }),
                // Копии вид заводит и убирает сам, поэтому зона держится за них в своём же месте.
                DocumentObject::Zone { clip, .. } => one.leans.push(Unit {
                    object: DocumentObject::Clip(clip),
                    place: one.place,
                    part: Part::Named(COPIES),
                }),
                _ => {}
            }
        }
    }

    /// Переход стоит на краях двух клипов: сдвинуть их под ним — значит спорить о нём.
    fn lean_on_joint(&self, before: &Self, one: &mut Written) {
        for document in [self, before] {
            let montage = document.montage(one.place.sequence).into_iter();
            let transitions = montage.flat_map(|montage| montage.transitions());
            let mut transitions =
                transitions.filter(|known| DocumentObject::Transition(known.id()) == one.object);
            let clips = transitions.next().into_iter();
            for clip in clips.flat_map(|transition| transition.joint().clips()) {
                one.lean(DocumentObject::Clip(clip), CLIP_PLACE);
            }
        }
    }

    fn lean_of_clip(&self, before: &Self, clip: ClipId, one: &mut Written) {
        let sequence = one.place.sequence;
        // Своё у вида лежит поверх букв основы: диапазон отсчитан по ним.
        if one.place.look.is_some() && one.has_field(&[PARTS, WORDS]) {
            one.lean(one.object, TEXT_LETTERS);
        }
        let is_new = one.change == ObjectChange::Created;
        if is_new || one.has_field(&MOVES) {
            let compound = self.clip_in(sequence, clip).and_then(Clip::compound);
            if let Some(compound) = compound {
                one.leans.push(Unit {
                    object: DocumentObject::Compound(compound),
                    place: Place::MAIN,
                    part: Part::Named(LENGTH),
                });
            }
        }
        if is_new && let Some(whole) = self.cut_from(before, (sequence, clip)) {
            one.leans.push(Unit {
                object: DocumentObject::Clip(whole),
                place: Place::of(sequence),
                part: Part::Whole,
            });
        }
        if one.has_field(&[LINK]) || is_new {
            self.lean_on_link(before, (sequence, clip), one);
        }
    }

    /// Клип, от которого отрезали новый клип `piece`: кусок взял с него всё, каким оно было тогда, и о том, что поменяли
    /// тем временем на целом, не знает.
    fn cut_from(&self, before: &Self, (sequence, piece): (SequenceId, ClipId)) -> Option<ClipId> {
        let piece = self.clip_in(sequence, piece)?;
        let montage = before.montage(sequence)?;
        let mut covered = montage.clips().filter(|whole| {
            let (was, now) = (whole.timeline(), piece.timeline());
            whole.has_same_material(piece) && was.start() <= now.start() && now.end() <= was.end()
        });
        covered
            .find(|whole| {
                let left = self.clip_in(sequence, whole.id());
                // Целый клип остался как был: новый лёг рядом с ним, а не вырезан из него.
                left.is_none_or(|left| left.timeline() != whole.timeline())
            })
            .map(Clip::id)
    }

    /// Связь — это весь её состав: добавить в неё одного, пока другой из неё выходит, порознь нельзя. А новая связь стоит ещё
    /// и на том, что её клипы лежат на разных дорожках.
    fn lean_on_link(
        &self,
        before: &Self,
        (sequence, clip): (SequenceId, ClipId),
        one: &mut Written,
    ) {
        for (document, is_result) in [(self, true), (before, false)] {
            let link = document.clip_in(sequence, clip).and_then(Clip::link);
            let montage = document.montage(sequence).filter(|_| link.is_some());
            let members = montage.into_iter().flat_map(|montage| montage.clips());
            for member in members.filter(|member| member.link() == link) {
                let member = DocumentObject::Clip(member.id());
                one.lean(member, LINK);
                if is_result {
                    one.lean(member, CLIP_PLACE);
                }
            }
        }
    }
}
