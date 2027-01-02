//! Правки движений клипа: появления, ухода и того, что идёт всё время.
use super::{Clip, ClipContent, ClipOpError, ClipSpec, EditOutcome, IdAllocator, Project};
use crate::model::{
    creative::{EffectKind, Joint},
    effects::EffectTarget,
    ids::{ClipId, MotionId},
    keyframe::StyleParameter,
    knowledge::Knowledge,
    motion::{
        Actor, ClipMotions, Crowd, Edge, Motion, MotionKind, MotionPlace, MovePreset, Subject,
    },
    settings::FrameSize,
    time::Time,
};
use effect_catalog::Role;

/// Одна правка движений клипа.
#[derive(Debug, Clone, PartialEq)]
pub enum MotionEdit {
    Add(MotionKind),
    /// Другие ручки или другой вид на том же месте списка.
    Change {
        motion: MotionId,
        kind: MotionKind,
    },
    Switch {
        motion: MotionId,
        is_on: bool,
    },
    Remove(MotionId),
    /// Самое долгое движение у края занимает столько времени. Пустой край получает Fade, а Fade
    /// нулевой длины исчезает.
    Stretch {
        edge: Edge,
        length: Time,
    },
    /// Новый список вместо прежнего.
    Replace(Vec<MotionKind>),
}

impl Clip {
    pub fn motions(&self) -> &ClipMotions {
        &self.motions
    }

    /// Что у клипа движется. `None` — у звука картинки нет.
    pub fn motion_subject(&self) -> Option<Subject> {
        if !self.is_group() && !self.accepts_effects_on(EffectTarget::Picture) {
            return None;
        }
        Some(match self.content {
            ClipContent::Text { .. } => Subject::Letters,
            ClipContent::Media(_) => Subject::Picture,
            ClipContent::Compound(_) => Subject::Graphic,
            // Силу, как и группу, движение только возит.
            ClipContent::Group { .. } | ClipContent::Force => Subject::Group,
            ClipContent::Shape(_) => Subject::Drawing,
            ClipContent::Simulation(_) | ClipContent::Matter => Subject::Cloud,
            ClipContent::Adjustment => Subject::Layer,
            // Сюда он не доходит: картинки у него нет.
            ClipContent::Instrument(_) => return None,
        })
    }

    /// Повторён ли клип: движения «по копиям» тогда ведут каждую из них.
    pub fn crowd(&self) -> Crowd {
        if self.copies().is_some() {
            Crowd::Copied
        } else {
            Crowd::Alone
        }
    }

    /// Значение ручки вида вместе с движениями клипа. `own` — то, что задали ключи в момент `local`.
    /// `None` — движения эту ручку не трогают.
    pub fn moved_value(
        &self,
        parameter: StyleParameter,
        local: Time,
        own: f32,
        frame: FrameSize,
    ) -> Option<f32> {
        // Титр движется по буквам: одного числа у него нет.
        let subject = self.motion_subject()?;
        if subject == Subject::Letters || !self.motions.poses_something(self.crowd()) {
            return None;
        }
        let actor = Actor::new(subject, frame).among(self.crowd());
        let pose = self.motions.pose_at(local, self.duration(), actor);
        Some(match parameter {
            StyleParameter::PositionX => own + pose.x / 100.0 * frame.width() as f32,
            StyleParameter::PositionY => own + pose.y / 100.0 * frame.height() as f32,
            StyleParameter::Scale | StyleParameter::ScaleY => own * pose.scale / 100.0,
            StyleParameter::Rotation => own + pose.rotation,
            StyleParameter::Opacity => own * pose.opacity / 100.0,
            _ => return None,
        })
    }

    /// Берёт движения из файла. Неподходящие остаются за бортом.
    pub(super) fn accept_motions(&mut self, motions: ClipMotions) {
        let Some(subject) = self.motion_subject() else {
            return;
        };
        let known = motions.as_slice().iter().cloned();
        let suited = known.filter(|motion| ensure_suits(motion.kind(), subject).is_ok());
        self.motions = ClipMotions::new(suited.collect());
    }

    /// Все ли движения клипу подходят: неподходящее из файла не вернулось бы.
    pub(super) fn has_suitable_motions(&self) -> bool {
        let mut motions = self.motions.as_slice().iter();
        let subject = self.motion_subject();
        motions.all(|motion| {
            subject.is_some_and(|subject| ensure_suits(motion.kind(), subject).is_ok())
        })
    }

    /// Сколько у края клипа занимает появление или уход.
    pub fn edge_motion(&self, edge: Edge) -> Time {
        self.motions.edge_length(edge, self.duration())
    }
}

impl MotionKind {
    /// Годится ли движение клипу: и тому, что движется, и самому себе.
    pub fn is_fit_for(&self, subject: Subject) -> bool {
        let joins = |effect: &EffectKind| !matches!(effect.role(), Some(Role::Clip));
        let is_known = match self {
            Self::Join { effect, .. } => joins(effect),
            _ => true,
        };
        self.suits(subject) && self.is_sound() && is_known
    }
}

fn ensure_suits(kind: &MotionKind, subject: Subject) -> Result<(), ClipOpError> {
    let is_fit = kind.is_fit_for(subject);
    is_fit.then_some(()).ok_or(ClipOpError::MotionRejected)
}

impl ClipSpec {
    /// Что из описания новому клипу не подходит: роль в физике или движение. Клипу, который уже стоит, то же самое
    /// ответили бы его команды. `None` — подходит всё.
    pub fn unfit(&self) -> Option<ClipOpError> {
        let clip = Clip::from_spec(&mut IdAllocator::default(), self.clone());
        let is_taking_part = match clip.physics() {
            // Сила и вещество без физики — пустой клип.
            None => !clip.is_force() && !clip.is_matter(),
            Some(physics) => clip.suits(physics.role()),
        };
        if !is_taking_part {
            return Some(ClipOpError::PhysicsRejected);
        }
        let subject = clip.motion_subject();
        let mut motions = clip.motions().as_slice().iter();
        let is_moving = motions
            .all(|motion| subject.is_some_and(|own| ensure_suits(motion.kind(), own).is_ok()));
        (!is_moving).then_some(ClipOpError::MotionRejected)
    }
}

impl Project {
    pub(crate) fn edit_clip_motion(
        &mut self,
        id: ClipId,
        edit: MotionEdit,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let new_id = self.ids.motion();
        let taken = self.taken_edges(id);
        let mut fresh = Vec::new();
        if let MotionEdit::Replace(kinds) = &edit {
            fresh.extend(kinds.iter().map(|_| self.ids.motion()));
        }
        let edit = match edit {
            MotionEdit::Add(kind) => MotionEdit::Add(self.suited_to_frame(id, kind, knowledge)),
            other => other,
        };
        let clip = self.editable_clip_mut(id)?;
        let subject = clip.motion_subject().ok_or(ClipOpError::MotionRejected)?;
        let ensure_fits = |kind: &MotionKind| ensure_fits(kind, subject, taken);
        let length = clip.duration();
        let mut motions = clip.motions.clone();
        match edit {
            MotionEdit::Add(kind) => {
                ensure_fits(&kind)?;
                motions.push(Motion::new(new_id, kind));
            }
            MotionEdit::Change { motion, kind } => {
                ensure_fits(&kind)?;
                let known = motions.get_mut(motion).ok_or(ClipOpError::MotionNotFound)?;
                known.set_kind(kind);
            }
            MotionEdit::Switch { motion, is_on } => {
                let known = motions.get_mut(motion).ok_or(ClipOpError::MotionNotFound)?;
                *known = known.clone().switched(is_on);
            }
            MotionEdit::Remove(motion) => {
                if !motions.remove(motion) {
                    return Err(ClipOpError::MotionNotFound);
                }
            }
            MotionEdit::Stretch {
                edge,
                length: wanted,
            } => {
                stretch(&mut motions, (edge, wanted.min(length)), subject, new_id);
            }
            MotionEdit::Replace(kinds) => {
                for kind in &kinds {
                    ensure_fits(kind)?;
                }
                let list = fresh.into_iter().zip(kinds);
                motions = ClipMotions::new(list.map(|(id, kind)| Motion::new(id, kind)).collect());
            }
        }
        if motions == clip.motions {
            return Ok(EditOutcome::Unchanged);
        }
        clip.motions = motions;
        Ok(EditOutcome::Changed)
    }

    /// Примет ли клип движение `kind`. Замок дорожки здесь не спрашивают: о нём знает тот, кто перебирает клипы.
    pub(super) fn ensure_takes_motion(
        &self,
        clip: &Clip,
        kind: &MotionKind,
    ) -> Result<(), ClipOpError> {
        let subject = clip.motion_subject().ok_or(ClipOpError::MotionRejected)?;
        ensure_fits(kind, subject, self.taken_edges(clip.id()))
    }

    /// Заняты ли начало и конец клипа переходом на стыке.
    fn taken_edges(&self, clip: ClipId) -> [bool; 2] {
        Edge::BOTH.map(|edge| self.has_cut_at(clip, edge))
    }

    /// Новое движение прячет край кадра, только если картинка его закрывала: маленькую оно раздуло
    /// бы без всякой пользы. Дальше переключатель в руках человека.
    pub(super) fn suited_to_frame(
        &self,
        clip: ClipId,
        kind: MotionKind,
        knowledge: &Knowledge,
    ) -> MotionKind {
        match self.clip(clip) {
            Some(clip) if !self.fills_frame(clip, knowledge) => kind.with_bare_edges(),
            _ => kind,
        }
    }

    /// Стоит ли у этого края переход на склейке с соседом.
    fn has_cut_at(&self, clip: ClipId, edge: Edge) -> bool {
        self.transitions().iter().any(|transition| {
            let joint = transition.joint();
            match (edge, joint) {
                (Edge::In, Joint::Cut { incoming, .. }) => incoming == clip,
                (Edge::Out, Joint::Cut { outgoing, .. }) => outgoing == clip,
                _ => false,
            }
        })
    }

    /// Новая версия перехода из каталога доходит и до краёв клипов.
    pub(super) fn update_motion_effects(
        &mut self,
        code: &std::sync::Arc<effect_catalog::Effect>,
    ) -> bool {
        let mut changed = false;
        let open = self.tracks_mut().iter_mut().filter(|track| !track.locked);
        for effect in open
            .flat_map(|track| track.clips.iter_mut())
            .flat_map(|clip| clip.motions.effects_mut())
        {
            let is_it = effect.catalog_id() == Some(code.id());
            if let Some(updated) = effect.with_code(code).filter(|new| is_it && new != effect) {
                *effect = updated;
                changed = true;
            }
        }
        changed
    }
}

/// Подходит ли движение клипу и свободен ли край. На склейке с переходом край уже занят: два перехода разом не нарисовать.
fn ensure_fits(kind: &MotionKind, subject: Subject, taken: [bool; 2]) -> Result<(), ClipOpError> {
    ensure_suits(kind, subject)?;
    match kind {
        MotionKind::Join { edge, .. } if taken[usize::from(*edge == Edge::Out)] => {
            Err(ClipOpError::TransitionPlaceTaken)
        }
        _ => Ok(()),
    }
}

fn stretch(
    motions: &mut ClipMotions,
    (edge, length): (Edge, Time),
    subject: Subject,
    new_id: MotionId,
) {
    let length = length.max(Time::ZERO);
    let fade = MovePreset::Fade.movement(subject);
    let Some(longest) = motions.longest_at(edge).cloned() else {
        if length > Time::ZERO {
            let kind = MotionKind::Move {
                edge,
                movement: fade,
            };
            motions.push(Motion::new(new_id, kind.with_length(length)));
        }
        return;
    };
    let is_fade = matches!(
        longest.kind(),
        MotionKind::Move { movement, .. } if movement.only_fades()
    );
    if length == Time::ZERO {
        // Настроенное движение ручкой не стереть: оно лишь становится совсем коротким.
        if is_fade {
            motions.remove(longest.id());
        }
        return;
    }
    for id in motions.ids_at(MotionPlace::from(edge)) {
        let Some(motion) = motions.get_mut(id) else {
            continue;
        };
        // Остальные движения края не длиннее того, до которого дотянули.
        let is_too_long = motion.kind().length() > Some(length);
        if id == longest.id() || is_too_long {
            let kind = motion.kind().clone().with_length(length);
            motion.set_kind(kind);
        }
    }
}

#[cfg(test)]
#[path = "animate_tests.rs"]
mod tests;
