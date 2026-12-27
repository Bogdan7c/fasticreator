//! Переходы на склейке двух клипов.
//!
//! На склейке не больше одного перехода, и он не длиннее любого из своих клипов. На свободном крае
//! клипа тот же эффект — движение клипа ([`crate::model::motion::MotionKind::Join`]): оно живёт в
//! самом клипе и здесь не хранится.
use super::{Clip, ClipOpError, EditOutcome, LinkPolicy, Project};
use crate::model::{
    creative::{EffectKind, Joint, Transition},
    effects::EffectTarget,
    ids::{ClipId, TransitionId},
    motion::Edge,
    time::Time,
};
use effect_catalog::{Effect, Role};
use std::sync::Arc;

/// Важен ли замок дорожки: проект открывают и с запертыми дорожками.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lock {
    Respected,
    Ignored,
}

impl Project {
    pub(super) fn update_transitions(&mut self, code: &Arc<Effect>) -> bool {
        let tracks = self.tracks().iter().filter(|track| !track.locked);
        let open: Vec<_> = tracks
            .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
            .collect();
        let mut changed = false;
        for transition in self.transitions_mut() {
            let is_it = transition.kind().catalog_id() == Some(code.id());
            if !is_it || !transition.joint().clips().all(|clip| open.contains(&clip)) {
                continue;
            }
            if let Some(updated) = transition.kind().with_code(code)
                && updated != *transition.kind()
            {
                transition.set_kind(updated);
                changed = true;
            }
        }
        changed
    }

    /// Ставит переход. На склейке он занимает и края, которые на ней сошлись.
    pub(crate) fn add_transition(
        &mut self,
        joint: Joint,
        duration: Time,
        kind: EffectKind,
    ) -> Result<TransitionId, ClipOpError> {
        ensure_joins_clips(&kind)?;
        self.validate_transition(joint, duration, Lock::Respected)?;
        if self.is_taken(joint) {
            return Err(ClipOpError::TransitionPlaceTaken);
        }
        let sides = [(joint.outgoing(), Edge::Out), (joint.incoming(), Edge::In)];
        for (clip, edge) in sides {
            if let Some(clip) = clip {
                self.editable_clip_mut(clip)?.motions.remove_join(edge);
            }
        }
        let transition = self.ids.transition();
        self.transitions_mut()
            .push(Transition::new(transition, joint, duration, kind));
        Ok(transition)
    }

    /// Стоит ли уже переход на этом месте.
    fn is_taken(&self, joint: Joint) -> bool {
        self.transitions().iter().any(|transition| {
            let other = transition.joint();
            let shares = |side: fn(Joint) -> Option<ClipId>| {
                side(joint).is_some_and(|clip| side(other) == Some(clip))
            };
            shares(Joint::outgoing) || shares(Joint::incoming)
        })
    }

    /// Возвращает переход из файла: места и длины проверяются, замки — нет.
    pub(super) fn restore_transition(&mut self, transition: Transition) -> Result<(), ClipOpError> {
        let joint = transition.joint();
        self.validate_transition(joint, transition.duration(), Lock::Ignored)?;
        if self.is_taken(joint) {
            return Err(ClipOpError::TransitionPlaceTaken);
        }
        self.transitions_mut().push(transition);
        Ok(())
    }

    /// Меняем длительность перехода после той же проверки доступного материала, что и при add.
    pub(crate) fn set_transition_duration(
        &mut self,
        transition: TransitionId,
        duration: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        let index = self.transition_index(transition)?;
        let joint = self.transitions()[index].joint();
        self.validate_transition(joint, duration, Lock::Respected)?;
        if self.transitions()[index].duration() == duration {
            return Ok(EditOutcome::Unchanged);
        }
        self.transitions_mut()[index].set_duration(duration);
        Ok(EditOutcome::Changed)
    }

    fn transition_index(&self, transition: TransitionId) -> Result<usize, ClipOpError> {
        let mut transitions = self.transitions().iter();
        transitions
            .position(|item| item.id() == transition)
            .ok_or(ClipOpError::TransitionNotFound { transition })
    }

    /// Удаляем transition по устойчивому ID.
    pub(crate) fn remove_transition(
        &mut self,
        transition: TransitionId,
    ) -> Result<EditOutcome, ClipOpError> {
        let index = self.transition_index(transition)?;
        self.transitions_mut().remove(index);
        Ok(EditOutcome::Changed)
    }

    /// Убираем transitions, у которых вместе с удалённым клипом исчезла одна сторона границы.
    pub(super) fn remove_transitions_for_clip(&mut self, clip: ClipId) {
        self.transitions_mut()
            .retain(|transition| transition.joint().clips().all(|side| side != clip));
    }

    /// Конец клипа `from` теперь принадлежит `to`: клип разрезали или срастили. Переход, который
    /// стоял в конце `to`, остался внутри и пропадает.
    pub(super) fn hand_over_end(&mut self, from: ClipId, to: ClipId) {
        self.transitions_mut()
            .retain(|transition| transition.joint().outgoing() != Some(to));
        for transition in self.transitions_mut() {
            let joint = match transition.joint() {
                Joint::Cut { outgoing, incoming } if outgoing == from => Joint::Cut {
                    outgoing: to,
                    incoming,
                },
                other => other,
            };
            transition.set_joint(joint);
        }
    }

    /// Удаляем связи, которые перестали быть настоящими границами после монтажа.
    ///
    /// Move, trim, split и смена скорости меняют геометрию клипа вне transition API. Их
    /// владелец вызывает этот метод уже после успешной правки: сохранять устаревшую связь,
    /// ожидая следующего открытия файла, означало бы временно сломать документный инвариант.
    pub(super) fn remove_invalid_transitions(&mut self) {
        let stands =
            |transition: &Transition| self.has_room_for(transition.joint(), transition.duration());
        // Чаще всего все связи целы, и общий со снимками список остаётся нетронутым.
        if self.transitions().iter().all(stands) {
            return;
        }
        let kept = self.transitions().iter().filter(|known| stands(known));
        *self.transitions_mut() = kept.cloned().collect();
    }

    /// Переходы открытого монтажа, которые из файла не вернулись бы: не на склейке, длиннее клипов или вдвоём на одном
    /// краю.
    pub(super) fn misplaced_transitions(&self) -> Vec<TransitionId> {
        let transitions = self.transitions();
        let shares_a_side = |own: &Transition, at: usize| {
            let own = own.joint();
            transitions[..at]
                .iter()
                .map(Transition::joint)
                .any(|other| {
                    let is_same = |side: fn(Joint) -> Option<ClipId>| {
                        side(own).is_some() && side(own) == side(other)
                    };
                    is_same(Joint::outgoing) || is_same(Joint::incoming)
                })
        };
        let known = transitions.iter().enumerate();
        let misplaced = known.filter(|(at, own)| {
            !self.has_room_for(own.joint(), own.duration()) || shares_a_side(own, *at)
        });
        misplaced.map(|(_, own)| own.id()).collect()
    }

    /// Поместится ли здесь переход такой длины. Замки не важны: это о геометрии.
    pub(super) fn has_room_for(&self, joint: Joint, duration: Time) -> bool {
        let valid = self.validate_transition(joint, duration, Lock::Ignored);
        valid.is_ok()
    }

    /// Самый длинный переход, который здесь поместится. `None` — это не склейка.
    pub fn longest_transition(&self, joint: Joint) -> Option<Time> {
        let length = |clip| Some(self.clip(clip)?.duration());
        match joint {
            Joint::Cut { outgoing, incoming } => Some(length(outgoing)?.min(length(incoming)?)),
            Joint::Entrance(_) | Joint::Exit(_) => None,
        }
    }

    /// Самый короткий клип, в котором поместятся все его переходы.
    pub(super) fn length_for_transitions(&self, clip: ClipId) -> Option<Time> {
        let transitions = self.transitions().iter();
        transitions
            .filter(|transition| transition.joint().clips().any(|side| side == clip))
            .map(Transition::duration)
            .max()
    }

    /// Та же склейка у связанных клипов: у видео это склейка его звука.
    pub fn linked_joint(&self, joint: Joint) -> Option<Joint> {
        let Joint::Cut { outgoing, incoming } = joint else {
            return None;
        };
        let partners = self.linked_partners(incoming);
        self.linked_partners(outgoing).into_iter().find_map(|left| {
            partners.iter().find_map(|right| {
                let joint = self.cut_between(left, *right)?;
                // Склейка без зазора: иначе сводить нечего.
                let ends = [joint.outgoing()?, joint.incoming()?].map(|id| self.clip(id));
                let [Some(before), Some(after)] = ends else {
                    return None;
                };
                (before.end() == after.start()).then_some(joint)
            })
        })
    }

    /// Переход и, если связь действует, переход на той же склейке связанного звука.
    pub fn transition_with_partner(
        &self,
        transition: TransitionId,
        links: LinkPolicy,
    ) -> Vec<&Transition> {
        let find = |wanted: &dyn Fn(&Transition) -> bool| {
            let mut transitions = self.transitions().iter();
            transitions.find(|item| wanted(item))
        };
        let own = find(&|item| item.id() == transition);
        let partner = own
            .filter(|_| links.keeps_partners())
            .and_then(|own| self.linked_joint(own.joint()))
            .and_then(|joint| find(&|item| item.joint() == joint));
        own.into_iter().chain(partner).collect()
    }

    /// Соседние клипы дорожки в порядке времени, если это они.
    fn cut_between(&self, first: ClipId, second: ClipId) -> Option<Joint> {
        let mut neighbours = self
            .tracks()
            .iter()
            .flat_map(|track| track.clips.windows(2));
        neighbours.find_map(|pair| {
            let (outgoing, incoming) = (pair[0].id(), pair[1].id());
            let is_it = [(first, second), (second, first)].contains(&(outgoing, incoming));
            is_it.then_some(Joint::Cut { outgoing, incoming })
        })
    }

    /// Место, к которому относится переход при таком выделении. Два соседних клипа называют
    /// склейку сами. Иначе берётся склейка выделенных клипов, ближайшая к моменту `near`, а если
    /// они ни с кем не соприкасаются — ближайший свободный край.
    pub fn joint_for_selection(
        &self,
        selected: &[ClipId],
        near: Time,
    ) -> Result<Joint, ClipOpError> {
        if let [first, second] = selected
            && let Some(cut) = self.cut_between(*first, *second)
        {
            return Ok(cut);
        }
        let joints = selected.iter().flat_map(|clip| self.joints_of(*clip));
        joints
            // `false` раньше `true`: любая склейка важнее свободного края.
            .min_by_key(|(joint, at)| {
                let is_edge = !matches!(joint, Joint::Cut { .. });
                (is_edge, at.ticks().abs_diff(near.ticks()))
            })
            .map(|(joint, _)| joint)
            .ok_or(ClipOpError::TransitionBoundaryInvalid)
    }

    /// Место на клипе, ближайшее к моменту `at`: край, на который показали.
    pub fn joint_at(&self, clip: ClipId, at: Time) -> Result<Joint, ClipOpError> {
        let joints = self.joints_of(clip).into_iter();
        joints
            .min_by_key(|(_, place)| place.ticks().abs_diff(at.ticks()))
            .map(|(joint, _)| joint)
            .ok_or(ClipOpError::TransitionBoundaryInvalid)
    }

    /// Начало и конец клипа: каждый — склейка с соседом или свободный край.
    fn joints_of(&self, id: ClipId) -> Vec<(Joint, Time)> {
        let Some(track) = self.track_of_clip(id) else {
            return Vec::new();
        };
        let Some(index) = track.clips.iter().position(|clip| clip.id() == id) else {
            return Vec::new();
        };
        let clip = &track.clips[index];
        let before = index
            .checked_sub(1)
            .and_then(|index| track.clips.get(index));
        let before = before.filter(|other| other.end() == clip.start());
        let after = track.clips.get(index + 1);
        let after = after.filter(|other| other.start() == clip.end());
        let cut = |outgoing: &Clip, incoming: &Clip| Joint::Cut {
            outgoing: outgoing.id(),
            incoming: incoming.id(),
        };
        let start = before.map_or(Joint::Entrance(id), |before| cut(before, clip));
        let end = after.map_or(Joint::Exit(id), |after| cut(clip, after));
        [(start, clip.start()), (end, clip.end())]
            .into_iter()
            .filter(|(joint, _)| matches!(joint, Joint::Cut { .. }) || can_appear(clip))
            .collect()
    }

    /// Меняет вид перехода или его ручки, сохраняя место и длительность.
    pub(crate) fn set_transition_kind(
        &mut self,
        transition_id: TransitionId,
        kind: EffectKind,
    ) -> Result<EditOutcome, ClipOpError> {
        ensure_joins_clips(&kind)?;
        let index = self.transition_index(transition_id)?;
        let mut clips = self.transitions()[index].joint().clips();
        if clips.any(|clip| self.track_of_clip(clip).is_some_and(|track| track.locked)) {
            return Err(ClipOpError::TrackLocked);
        }
        if *self.transitions()[index].kind() == kind {
            return Ok(EditOutcome::Unchanged);
        }
        self.transitions_mut()[index].set_kind(kind);
        Ok(EditOutcome::Changed)
    }

    /// Проверяет место, замок дорожки и длину.
    fn validate_transition(
        &self,
        joint: Joint,
        duration: Time,
        lock: Lock,
    ) -> Result<(), ClipOpError> {
        if duration <= Time::ZERO {
            return Err(ClipOpError::TransitionDurationUnavailable);
        }
        let mut tracks = self.tracks().iter();
        let track = tracks
            .find(|track| joint.clips().all(|clip| track.clip(clip).is_some()))
            .ok_or(ClipOpError::TransitionBoundaryInvalid)?;
        if lock == Lock::Respected && track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        match joint {
            Joint::Cut { outgoing, incoming } => {
                let mut neighbours = track.clips.windows(2);
                let pair = neighbours
                    .find(|pair| (pair[0].id(), pair[1].id()) == (outgoing, incoming))
                    .ok_or(ClipOpError::TransitionBoundaryInvalid)?;
                // У слоя нет картинки, которую можно было бы сменить другой.
                if pair.iter().any(Clip::is_adjustment) {
                    return Err(ClipOpError::EffectUnsupportedForClip);
                }
                if pair[0].end() != pair[1].start() {
                    return Err(ClipOpError::TransitionBoundaryInvalid);
                }
            }
            Joint::Entrance(_) | Joint::Exit(_) => {
                return Err(ClipOpError::TransitionBoundaryInvalid);
            }
        }
        if self
            .longest_transition(joint)
            .is_none_or(|longest| duration > longest)
        {
            return Err(ClipOpError::TransitionDurationUnavailable);
        }
        Ok(())
    }
}

/// Есть ли у клипа своя картинка, которая может появиться и уйти.
fn can_appear(clip: &Clip) -> bool {
    clip.accepts_effects_on(EffectTarget::Picture) && !clip.is_adjustment()
}

/// Соединить клипы умеет только эффект, который для этого сделан. Отсутствующий эффект хранится,
/// каким бы он ни был.
fn ensure_joins_clips(kind: &EffectKind) -> Result<(), ClipOpError> {
    match kind.role() {
        Some(Role::Cut) | None => Ok(()),
        Some(Role::Clip) => Err(ClipOpError::TransitionKindInvalid),
    }
}

#[cfg(test)]
#[path = "transitions_tests.rs"]
mod tests;
