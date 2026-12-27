//! Маски клипа и его эффектов: правка документа и поиск маски по номеру.
use super::{Clip, ClipContent, ClipOpError, ClipSights, EditOutcome, Project};
use crate::model::{
    clip_style::ClipStyle,
    effects::EffectTarget,
    ids::{ClipId, MaskId},
    keyframe::KeyframeError,
    mask::{
        Contour, ContourEdit, Mask, MaskObject, MaskOwner, MaskParameter, MaskSettings, MaskShape,
        MaskStack, MaskTemplate,
    },
    time::Time,
    tracking::Follow,
};

/// Одна правка масок клипа.
#[derive(Debug, Clone, PartialEq)]
pub enum MaskEdit {
    Add {
        owner: MaskOwner,
        template: MaskTemplate,
    },
    Remove {
        mask: MaskId,
    },
    Settings {
        mask: MaskId,
        settings: MaskSettings,
        /// Момент проекта на экране: при смене привязки маска остаётся там, где её видят.
        seen_at: Time,
    },
    /// Постоянные значения ручек.
    Values {
        mask: MaskId,
        values: Vec<(MaskParameter, f32)>,
    },
    /// Форма контура с тем же числом точек.
    Shape {
        mask: MaskId,
        /// Время ключа от начала клипа. `None` — форма не анимирована и меняется целиком.
        key: Option<Time>,
        contour: Contour,
    },
    /// Маска едет за предметом или, без привязки, стоит сама.
    Follow {
        mask: MaskId,
        follow: Option<Follow>,
        /// Момент проекта на экране: отпущенная маска остаётся там, где её видят.
        seen_at: Time,
    },
    /// Предмет показали иначе или попросили другой край.
    Object {
        mask: MaskId,
        object: MaskObject,
    },
    /// Точка контура добавлена или убрана.
    Points {
        mask: MaskId,
        edit: ContourEdit,
    },
}

impl Clip {
    pub const fn masks(&self) -> &MaskStack {
        &self.masks
    }

    /// Форма клипа для других: чего частицы касаются и за что уходят. Пусто — это вся его картинка.
    pub const fn silhouette(&self) -> &MaskStack {
        &self.silhouette
    }

    /// Маски, которые задают форму клипа для частиц: своя для них или те, которыми он вырезан.
    pub fn form_masks(&self) -> &MaskStack {
        let mut own = self.silhouette.masks().iter();
        if own.any(|mask| mask.settings().enabled) {
            &self.silhouette
        } else {
            &self.masks
        }
    }

    /// Маски, которые задают форму тела. Бьётся то, что видно: невидимый силуэт отрезал бы осколкам край, а картинка осталась
    /// бы целой.
    pub fn body_masks(&self) -> &MaskStack {
        if self.is_brittle() {
            &self.masks
        } else {
            self.form_masks()
        }
    }

    /// Можно ли ограничить клип маской: у звука видимой части нет.
    pub fn accepts_masks(&self) -> bool {
        self.accepts_effects_on(EffectTarget::Picture)
    }

    /// Маски клипа и всех его эффектов в порядке показа.
    pub fn all_masks(&self) -> impl Iterator<Item = (MaskOwner, &Mask)> {
        let own = self.masks.masks().iter();
        let effects = self.effects.instances().iter().flat_map(|effect| {
            let owner = MaskOwner::Effect(effect.id());
            effect.masks().masks().iter().map(move |mask| (owner, mask))
        });
        let silhouette = self.silhouette.masks().iter();
        own.map(|mask| (MaskOwner::Clip, mask))
            .chain(silhouette.map(|mask| (MaskOwner::Silhouette, mask)))
            .chain(effects)
    }

    pub fn mask(&self, id: MaskId) -> Option<&Mask> {
        self.all_masks()
            .find_map(|(_, mask)| (mask.id() == id).then_some(mask))
    }

    pub fn masks_of(&self, owner: MaskOwner) -> Option<&MaskStack> {
        match owner {
            MaskOwner::Clip => Some(&self.masks),
            MaskOwner::Silhouette => Some(&self.silhouette),
            MaskOwner::Effect(effect) => Some(self.effects.instance(effect)?.masks()),
        }
    }

    pub(super) fn mask_stacks_mut(&mut self) -> impl Iterator<Item = &mut MaskStack> {
        [&mut self.masks, &mut self.silhouette]
            .into_iter()
            .chain(self.effects.mask_stacks_mut())
    }

    pub(super) fn mask_mut(&mut self, id: MaskId) -> Option<&mut Mask> {
        self.mask_stacks_mut().find_map(|stack| stack.mask_mut(id))
    }

    /// Правит анимацию всех масок: клип изменил свой отрезок или длину.
    pub(super) fn change_mask_animation(&mut self, mut change: impl FnMut(&mut Mask)) {
        for stack in self.mask_stacks_mut() {
            stack.change_animation(&mut change);
        }
    }

    /// `sights` — где сейчас предметы, за которыми едут клип и его маски.
    fn edit_mask(
        &mut self,
        edit: MaskEdit,
        new_id: MaskId,
        sights: &ClipSights,
    ) -> Result<(), ClipOpError> {
        let has_file = matches!(self.content, ClipContent::Media(_));
        match edit {
            MaskEdit::Add { owner, template } => {
                let stack = match owner {
                    MaskOwner::Clip => &mut self.masks,
                    MaskOwner::Silhouette => &mut self.silhouette,
                    MaskOwner::Effect(effect) => self
                        .effects
                        .instance_mut(effect)
                        .ok_or(ClipOpError::EffectNotFound { effect })?
                        .masks_mut(),
                };
                // Вырезать можно только из файла.
                let has_source = template.shape != MaskShape::Object || has_file;
                if !template.is_complete() || !template.shape.fits(owner) || !has_source {
                    return Err(ClipOpError::MaskShapeRejected);
                }
                stack.add(new_id, template);
            }
            MaskEdit::Remove { mask } => {
                let mut stacks = self.mask_stacks_mut();
                if !stacks.any(|stack| stack.remove(mask)) {
                    return Err(ClipOpError::MaskNotFound);
                }
            }
            MaskEdit::Settings {
                mask,
                settings,
                seen_at,
            } => {
                let look: ClipStyle = self.shown_style_at(seen_at, sights);
                self.known_mask(mask)?.set_settings(settings, &look);
            }
            MaskEdit::Values { mask, values } => {
                let mask = self.known_mask(mask)?;
                for (parameter, value) in values {
                    mask.set_constant(parameter, value);
                }
            }
            MaskEdit::Shape { mask, key, contour } => {
                if key.is_some_and(|key| key > self.duration()) {
                    return Err(ClipOpError::Keyframe(KeyframeError::OutsideClip));
                }
                self.known_mask(mask)?
                    .set_contour(key, contour)
                    .map_err(ClipOpError::Keyframe)?;
            }
            MaskEdit::Follow {
                mask,
                follow,
                seen_at,
            } => {
                let own = self.mask(mask).ok_or(ClipOpError::MaskNotFound)?;
                let shown = self.shown_mask_at(own, seen_at, sights).values;
                let mask = self.known_mask(mask)?;
                if follow.is_some() && !mask.shape().has_place() {
                    return Err(ClipOpError::MaskShapeRejected);
                }
                // У другого предмета свой отсчёт: ручки сначала встают туда, где маску видят.
                let object = |follow: Option<&Follow>| follow.map(|follow| follow.object);
                if mask.follow().is_some() && object(mask.follow()) != object(follow.as_ref()) {
                    mask.settle(&shown);
                }
                mask.set_follow(follow);
            }
            MaskEdit::Object { mask, object } => {
                if !self.known_mask(mask)?.set_object(object) {
                    return Err(ClipOpError::MaskShapeRejected);
                }
            }
            MaskEdit::Points { mask, edit } => {
                if !self.known_mask(mask)?.edit_contour(edit) {
                    return Err(ClipOpError::MaskShapeRejected);
                }
            }
        }
        Ok(())
    }

    fn known_mask(&mut self, mask: MaskId) -> Result<&mut Mask, ClipOpError> {
        self.mask_mut(mask).ok_or(ClipOpError::MaskNotFound)
    }
}

impl Clip {
    /// Чьи маски меняет `edit`: эффекта или самого клипа.
    fn mask_owner(&self, edit: &MaskEdit) -> Option<MaskOwner> {
        let changed = match edit {
            MaskEdit::Add { owner, .. } => return Some(*owner),
            MaskEdit::Remove { mask }
            | MaskEdit::Settings { mask, .. }
            | MaskEdit::Values { mask, .. }
            | MaskEdit::Shape { mask, .. }
            | MaskEdit::Follow { mask, .. }
            | MaskEdit::Object { mask, .. }
            | MaskEdit::Points { mask, .. } => *mask,
        };
        let mut masks = self.all_masks();
        masks.find_map(|(owner, mask)| (mask.id() == changed).then_some(owner))
    }
}

impl Project {
    /// Убирает маски самого клипа из копии документа, которую только показывают. Замок дорожки
    /// тут не помеха: это не правка.
    pub fn unmask_for_preview(&mut self, clip: ClipId) {
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        if let Some(clip) = clips.find(|known| known.id == clip) {
            clip.masks = MaskStack::default();
        }
    }

    /// Даёт спрятанному масками клипа проступить в копии документа, которую только показывают. `share` — насколько
    /// его видно, от нуля до единицы.
    pub fn reveal_for_preview(&mut self, clip: ClipId, share: f32) {
        // Документ этого номера не увидит, но спутать новую маску с соседней нельзя и в показе.
        let id = self.ids.mask();
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        if let Some(clip) = clips.find(|known| known.id == clip) {
            clip.masks.add(id, MaskTemplate::whole_picture(share));
        }
    }

    /// Прячет клип в копии документа, которую только показывают. Замок и связь с другими клипами
    /// тут не помеха: это не правка.
    pub fn hide_for_preview(&mut self, clip: ClipId) {
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        if let Some(clip) = clips.find(|known| known.id == clip) {
            clip.enabled = false;
        }
    }

    /// Правит маски клипа или его эффекта. Правка удаётся целиком или ничего не меняет.
    pub(crate) fn edit_clip_mask(
        &mut self,
        clip: ClipId,
        edit: MaskEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let owner = self.clip(clip).and_then(|clip| clip.mask_owner(&edit));
        match owner {
            Some(MaskOwner::Effect(effect)) => {
                self.edit_shared(clip, effect, |project| project.edit_own_mask(clip, edit))
            }
            Some(MaskOwner::Clip | MaskOwner::Silhouette) | None => self.edit_own_mask(clip, edit),
        }
    }

    fn edit_own_mask(&mut self, clip: ClipId, edit: MaskEdit) -> Result<EditOutcome, ClipOpError> {
        // Счётчик номеров — часть документа: правка без новой маски не должна его сдвигать.
        let mut ids = self.ids.clone();
        let adds = matches!(edit, MaskEdit::Add { .. });
        let new_id = ids.mask();
        if let MaskEdit::Follow {
            follow: Some(follow),
            ..
        } = &edit
        {
            self.ensure_object(follow.object)?;
        }
        let sights = self.sights_of(clip);
        let clip = self.editable_clip_mut(clip)?;
        if !clip.accepts_masks() {
            return Err(ClipOpError::MaskTargetMismatch);
        }
        let mut changed = clip.clone();
        changed.edit_mask(edit, new_id, &sights)?;
        if changed == *clip {
            return Ok(EditOutcome::Unchanged);
        }
        *clip = changed;
        if adds {
            self.ids = ids;
        }
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
#[path = "masks_tests.rs"]
mod tests;
