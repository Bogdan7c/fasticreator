//! Вода, песок и снег: какое это вещество и чью форму оно берёт.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    physics::{Grip, MatterKind},
    shape::EndShifts,
    simulation::frame_ratio,
    time::Time,
};

impl Project {
    /// Меняет вещество. Имя, которое клип получил от прежнего, меняется тоже.
    pub fn set_matter_kind(
        &mut self,
        clip: ClipId,
        kind: MatterKind,
    ) -> Result<EditOutcome, ClipOpError> {
        let ratio = frame_ratio(self.settings().frame_size());
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        let before = physics.matter().ok_or(ClipOpError::PhysicsRejected)?;
        if before == kind {
            return Ok(EditOutcome::Unchanged);
        }
        physics.become_matter(kind, ratio);
        if own.name == before.label() {
            kind.label().clone_into(&mut own.name);
        }
        Ok(EditOutcome::Changed)
    }

    /// Чью форму вещество берёт или кого наполняет. `None` — ничью.
    pub fn set_matter_object(
        &mut self,
        clip: ClipId,
        object: Option<ClipId>,
    ) -> Result<EditOutcome, ClipOpError> {
        if let Some(object) = object {
            let own = self.clip(object).ok_or(ClipOpError::ClipNotFound)?;
            if !own.has_form() {
                return Err(ClipOpError::PhysicsRejected);
            }
        }
        let own = self.editable_clip_mut(clip)?;
        let physics = own.physics_mut().ok_or(ClipOpError::PhysicsRejected)?;
        if physics.matter().is_none() {
            return Err(ClipOpError::PhysicsRejected);
        }
        let grip = object.map(|object| Grip {
            pieces: vec![object],
            // Предмет нужен весь: точка на нём ничего не значит.
            spot: MaskVector::ZERO,
        });
        let is_new = physics.grips()[0] != grip;
        physics.set_grip(0, grip);
        Ok(EditOutcome::of(is_new))
    }

    /// Чью форму это вещество может взять: ближние по дорожкам — первыми. Выключенный клип тоже годится: предмет, который
    /// рассыпался, самому показываться незачем. По той же причине годится и тот, который кончился ровно там, где вещество
    /// началось.
    pub fn forms_beside(&self, clip: ClipId) -> Vec<&Clip> {
        self.nearest_to(clip, |own, other| {
            other.has_form() && other.start() < own.end() && own.start() <= other.end()
        })
    }
}

impl Clip {
    /// Есть ли у картинки клипа своя форма: у частиц и у самого вещества её нет.
    pub(crate) fn has_form(&self) -> bool {
        self.has_picture() && self.simulation().is_none() && !self.is_matter()
    }

    /// Вещество стоит там, где чужой предмет: своё место ему ни к чему.
    pub fn takes_form(&self) -> bool {
        let physics = self.physics().filter(|_| self.is_matter());
        physics.is_some_and(|own| own.comes_from().needs_object())
    }

    /// Нарисована ли фигура одной обводкой: внутри у неё пусто.
    pub(crate) fn is_hollow(&self) -> bool {
        self.shape().is_some_and(|shape| {
            let form = shape.form_at(Time::ZERO, self.style().pivot, &EndShifts::default());
            form.fill.is_none()
        })
    }
}
