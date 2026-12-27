//! За что держатся концы верёвки или пружины и что скрепляет шарнир.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    physics::{Grip, JointKind, PhysicsKnob, PhysicsRole},
    shape::LineEnd,
    time::Time,
};

impl Clip {
    /// Есть ли у клипа то, чем держаться: два конца линии или шарнир.
    pub fn has_grips(&self) -> bool {
        self.tether().is_some() || self.joint().is_some()
    }
}

impl Project {
    /// Цепляет конец `end` за клип `held` там, где его точку видно в `place`, или отпускает: тогда конец остаётся,
    /// где был.
    pub(crate) fn set_grip(
        &mut self,
        clip: ClipId,
        end: LineEnd,
        held: Option<(ClipId, MaskVector)>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        // Держаться за самого себя нельзя.
        if held.is_some_and(|(held, _)| held == clip) {
            return Err(ClipOpError::PhysicsRejected);
        }
        let grip = held.map(|(held, place)| self.grip_at(held, place, seen_at, knowledge));
        let grip = grip.transpose()?;
        let sights = self.sights_of(clip, knowledge);
        let own = self.editable_clip_mut(clip)?;
        if !own.has_grips() {
            return Err(ClipOpError::PhysicsRejected);
        }
        let before = own
            .physics()
            .and_then(|own| own.grips()[end as usize].clone());
        if before == grip {
            return Ok(EditOutcome::Unchanged);
        }
        let knob = end.knob().id();
        let is_led = own.shape().is_some_and(|shape| shape.tie(end).is_some());
        // Отпущенный конец не прыгает. Ключи одним кадром не пересчитать: анимированный остаётся при них.
        if (before.is_some() || is_led) && !own.moves(KeyframeParameter::Shape(knob)) {
            let shift = own.held_ends_at(seen_at, &sights).shifts.ends[end as usize];
            let local = own.local_time(seen_at);
            own.change_shape(|shape| {
                let place = shape.end_at(end, local).plus(shift);
                shape.set_constant(knob, &place.into());
            });
        }
        // За предмет на съёмке и за клип сразу не держатся.
        own.change_shape(|shape| *shape.tie_mut(end) = None);
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        physics.set_grip(end as usize, grip);
        Ok(EditOutcome::Changed)
    }

    /// За что рядом с клипом можно держаться: верхние — первыми. Верёвка за верёвку не цепляется.
    pub fn holders_beside(&self, clip: ClipId) -> Vec<&Clip> {
        let mut holders = self.neighbours_of(clip, |other| {
            other.enabled() && other.has_place() && !other.is_group() && other.tether().is_none()
        });
        let tracks = self.tracks();
        let height = |clip: &Clip| {
            tracks
                .iter()
                .position(|track| track.clip(clip.id()).is_some())
        };
        // Дорожки идут сверху вниз.
        holders.sort_by_key(|holder| height(holder));
        holders
    }

    /// Скрепляет шарниром эти клипы в той точке, где он сейчас стоит. Без второго — с самой картинкой, а без обоих
    /// он держит то, что под ним.
    pub(crate) fn fasten_joint(
        &mut self,
        joint: ClipId,
        held: [Option<ClipId>; 2],
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let own = self.clip(joint).ok_or(ClipOpError::ClipNotFound)?;
        if own.joint().is_none() {
            return Err(ClipOpError::PhysicsRejected);
        }
        let place = own
            .posed_look_at(seen_at, &self.sights_of(joint, knowledge))
            .middle;
        let grip = |held: ClipId| self.grip_at(held, place, seen_at, knowledge);
        let [one, other] = held;
        let grips = [one.map(grip).transpose()?, other.map(grip).transpose()?];
        let own = self.editable_clip_mut(joint)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        if *physics.grips() == grips {
            return Ok(EditOutcome::Unchanged);
        }
        for (end, grip) in grips.into_iter().enumerate() {
            physics.set_grip(end, grip);
        }
        Ok(EditOutcome::Changed)
    }

    /// Меняет вид связи. Имя, которое клип получил от прежнего вида, меняется тоже.
    pub(crate) fn set_joint_kind(
        &mut self,
        joint: ClipId,
        kind: JointKind,
    ) -> Result<EditOutcome, ClipOpError> {
        let own = self.editable_clip_mut(joint)?;
        let before = own.joint().ok_or(ClipOpError::PhysicsRejected)?;
        if before == kind {
            return Ok(EditOutcome::Unchanged);
        }
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let role = PhysicsRole::Joint(kind).value();
        physics.set_constant(PhysicsKnob::Acts.id(), &role);
        if own.name == before.label() {
            kind.label().clone_into(&mut own.name);
        }
        Ok(EditOutcome::Changed)
    }

    /// Точка клипа `held`, которую сейчас видно в `place`.
    pub fn grip_at(
        &self,
        held: ClipId,
        place: MaskVector,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<Grip, ClipOpError> {
        let clip = self.clip(held);
        let clip = clip.ok_or(ClipOpError::ClipNotFound)?;
        let look = clip.posed_look_at(seen_at, &self.sights_of(held, knowledge));
        Ok(Grip {
            pieces: vec![held],
            // Клип, сжатый в точку, держат за середину.
            spot: look.untouched(place).unwrap_or(MaskVector::ZERO),
        })
    }
}

#[cfg(test)]
#[path = "grips_tests.rs"]
mod tests;
