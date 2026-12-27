//! На что правка опирается, хотя сама этого не меняет: в списке перемен такого не видно.
use super::{Place, Project, SequenceId};
use crate::model::{
    difference::{DocumentObject, ObjectChange, Property},
    dispute::{CLIP_PLACE, CLOCK, COPIES, LENGTH, LINK, LOOKS, Part, TEXT_LETTERS, Unit, Written},
    ids::ClipId,
    keyframe::KnobKeyframes,
    outside::OutsideChoices,
    physics::Physics,
    project::Clip,
    repaint::Repaint,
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

/// Части клипа, у которых ключи лежат внутри: в списке перемен названы только сами части.
const KEYED_INSIDE: [&str; 3] = ["physics", "outside", "repaint"];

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

/// Время, отсчитанное от левого края клипа.
fn is_timed(property: Property) -> bool {
    match property {
        Property::Keys(_) | Property::PartKeys(..) | Property::Key(..) => true,
        Property::Field(field) => field == "path" || field == WORDS,
        Property::Knob(_) | Property::PartKnob(..) => false,
    }
}

impl Project {
    /// Дописывает к переменам, на что они опираются.
    pub(super) fn note_leans(&self, before: &Self, written: &mut [Written]) {
        for one in written {
            self.lean_on_clock(one);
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

    /// Ключ стоит на своём кадре, пока клип отсчитан по-прежнему.
    fn lean_on_clock(&self, one: &mut Written) {
        let owners = std::iter::once(&one.object).chain(&one.holders);
        let mut clips = owners.filter_map(|object| match object {
            DocumentObject::Clip(clip) => Some(*clip),
            _ => None,
        });
        // Ключи дорожек и файлов отсчитаны не от клипа.
        let Some(id) = clips.next() else {
            return;
        };
        let clip = self.clip_in(one.place.sequence, id);
        let has_keys = |part: &str| {
            let keys = clip.and_then(|clip| match part {
                "physics" => clip.physics().map(Physics::keyframes),
                "outside" => clip.outside().map(OutsideChoices::keyframes),
                _ => clip.repaint().map(Repaint::keyframes),
            });
            // Своё у вида графики лежит не в самом клипе, и спросить там нечего.
            one.place.look.is_some() || keys.is_some_and(KnobKeyframes::changes_over_time)
        };
        let is_timed = match &one.change {
            ObjectChange::Changed(changed) => changed.iter().any(|property| match property {
                Property::Field(field) if KEYED_INSIDE.contains(field) => has_keys(field),
                property => is_timed(*property),
            }),
            ObjectChange::Created => match one.object {
                DocumentObject::Effect(effect) => {
                    let effect = clip.and_then(|clip| clip.effects().instance(effect));
                    effect.is_none_or(|effect| effect.keyframes().changes_over_time())
                }
                DocumentObject::Mask(mask) => {
                    let mask = clip.and_then(|clip| clip.mask(mask));
                    mask.is_none_or(|mask| mask.keyframes().changes_over_time())
                }
                _ => false,
            },
            ObjectChange::Removed => false,
        };
        if is_timed {
            one.lean(DocumentObject::Clip(id), CLOCK);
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

    /// Связь — это весь её состав: добавить в неё одного, пока другой из неё выходит, порознь нельзя. Что двое из неё не
    /// лежат на одной дорожке, сверяет правило документа.
    fn lean_on_link(
        &self,
        before: &Self,
        (sequence, clip): (SequenceId, ClipId),
        one: &mut Written,
    ) {
        for document in [self, before] {
            let link = document.clip_in(sequence, clip).and_then(Clip::link);
            let montage = document.montage(sequence).filter(|_| link.is_some());
            let members = montage.into_iter().flat_map(|montage| montage.clips());
            for member in members.filter(|member| member.link() == link) {
                one.lean(DocumentObject::Clip(member.id()), LINK);
            }
        }
    }
}
