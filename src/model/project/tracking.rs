//! Правка отслеженных предметов и привязок к ним.
use super::{Clip, ClipOpError, ClipSights, EditOutcome, MaskEdit, Project};
use crate::model::{
    effects::EffectTarget,
    ids::{ClipId, MaskId, MediaId, ObjectId},
    keyframe::StyleParameter,
    mask::{MaskAnchor, MaskPlane, MaskVector},
    time::Time,
    tracking::{Follow, MotionPath, ObjectSpec, Outline, Pose, TrackedObjects, WhenHidden},
};

/// Что привязывают к предмету.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Follower {
    Clip(ClipId),
    Mask { clip: ClipId, mask: MaskId },
}

impl Follower {
    pub const fn clip(self) -> ClipId {
        match self {
            Self::Clip(clip) | Self::Mask { clip, .. } => clip,
        }
    }
}

/// Одна правка предметов или привязки клипа. Маску привязывает [`super::MaskEdit::Follow`].
#[derive(Debug, Clone, PartialEq)]
pub enum TrackingEdit {
    /// Новый предмет. Вместе с ним может появиться и то, ради чего его отслеживали.
    Add {
        object: Box<ObjectSpec>,
        attach: Option<Follower>,
        /// Момент монтажа, в который привязанное не должно сдвинуться.
        at: Time,
    },
    /// Предмет отслежен заново.
    Retrack {
        object: ObjectId,
        drawn_at: Time,
        outline: Outline,
        path: MotionPath,
    },
    Rename {
        object: ObjectId,
        name: String,
    },
    Remove {
        object: ObjectId,
    },
    /// Клип едет за предметом или, без привязки, стоит сам.
    Follow {
        clip: ClipId,
        follow: Option<Follow>,
        /// Момент монтажа на экране: отпущенный клип остаётся там, где его видят.
        seen_at: Time,
    },
}

/// Чем кончилась правка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackingOutcome {
    Added(ObjectId),
    Edited(EditOutcome),
}

impl Project {
    /// Правка может отказать на полпути: вызывающий выполняет её над копией документа.
    pub fn edit_tracking(&mut self, edit: TrackingEdit) -> Result<TrackingOutcome, ClipOpError> {
        let outcome = match edit {
            TrackingEdit::Add { object, attach, at } => {
                let object = self.add_tracked_object(*object)?;
                if let Some(follower) = attach {
                    self.attach(follower, object, at)?;
                }
                return Ok(TrackingOutcome::Added(object));
            }
            TrackingEdit::Retrack {
                object,
                drawn_at,
                outline,
                path,
            } => self.retrack_object(object, drawn_at, outline, path),
            TrackingEdit::Rename { object, name } => self.rename_object(object, &name),
            TrackingEdit::Remove { object } => self.remove_tracked_object(object),
            TrackingEdit::Follow {
                clip,
                follow,
                seen_at,
            } => self.set_clip_follow(clip, follow, seen_at),
        };
        outcome.map(TrackingOutcome::Edited)
    }

    fn attach(
        &mut self,
        follower: Follower,
        object: ObjectId,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        let follow = self
            .follow_from_here(follower, object, at)
            .ok_or(ClipOpError::FollowRejected)?;
        match follower {
            Follower::Clip(clip) => self.set_clip_follow(clip, Some(follow), at),
            Follower::Mask { clip, mask } => {
                let follow = Some(follow);
                let seen_at = at;
                let edit = MaskEdit::Follow {
                    mask,
                    follow,
                    seen_at,
                };
                self.edit_clip_mask(clip, edit)
            }
        }
    }

    pub const fn tracked_objects(&self) -> &TrackedObjects {
        &self.objects
    }

    fn add_tracked_object(&mut self, spec: ObjectSpec) -> Result<ObjectId, ClipOpError> {
        let source = self
            .media_source(spec.source)
            .ok_or(ClipOpError::MediaSourceNotFound)?;
        if source.frame_size().is_none() || !spec.outline.is_sound() {
            return Err(ClipOpError::FollowRejected);
        }
        let id = self.ids.object();
        self.objects.put(id, spec);
        Ok(id)
    }

    /// Возвращает предмет из файла проекта с его прежним номером.
    pub(super) fn restore_tracked_object(
        &mut self,
        id: ObjectId,
        spec: ObjectSpec,
    ) -> Result<(), ClipOpError> {
        if self.media_source(spec.source).is_none() {
            return Err(ClipOpError::MediaSourceNotFound);
        }
        self.objects.put(id, spec);
        Ok(())
    }

    /// Предмет отслежен заново. Привязки к нему остаются на своих местах.
    fn retrack_object(
        &mut self,
        object: ObjectId,
        drawn_at: Time,
        outline: Outline,
        path: MotionPath,
    ) -> Result<EditOutcome, ClipOpError> {
        if !outline.is_sound() {
            return Err(ClipOpError::FollowRejected);
        }
        self.change_object(object, |spec| {
            spec.drawn_at = drawn_at;
            spec.outline = outline;
            spec.path = path;
        })
    }

    fn rename_object(&mut self, object: ObjectId, name: &str) -> Result<EditOutcome, ClipOpError> {
        let name = name.trim();
        if name.is_empty() {
            // Стёртое имя — это отказ от правки, а не безымянный предмет.
            return Ok(EditOutcome::Unchanged);
        }
        self.change_object(object, |spec| name.clone_into(&mut spec.name))
    }

    fn change_object(
        &mut self,
        object: ObjectId,
        change: impl FnOnce(&mut ObjectSpec),
    ) -> Result<EditOutcome, ClipOpError> {
        let before = self.objects.clone();
        self.objects
            .change(object, change)
            .ok_or(ClipOpError::ObjectNotFound)?;
        Ok(EditOutcome::of(self.objects != before))
    }

    /// Убирает предмет. Привязанное к нему во всех монтажах остаётся на своих ручках.
    fn remove_tracked_object(&mut self, object: ObjectId) -> Result<EditOutcome, ClipOpError> {
        self.ensure_object(object)?;
        self.objects.remove(object);
        self.drop_lost_follows();
        Ok(EditOutcome::Changed)
    }

    /// Материала больше нет, и предметам взяться неоткуда.
    pub(super) fn forget_objects_of(&mut self, media: MediaId) {
        let lost: Vec<_> = self.objects.of(media).map(|object| object.id()).collect();
        for object in &lost {
            self.objects.remove(*object);
        }
        if !lost.is_empty() {
            self.drop_lost_follows();
        }
    }

    /// Привязок к несуществующим предметам в документе не бывает.
    pub(super) fn drop_lost_follows(&mut self) {
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            // Порядковые номера только что взяты у самого документа: такой монтаж есть всегда.
            let _ = self.in_sequence(sequence, |project| {
                let objects = project.objects.clone();
                let clips = project.tracks.iter_mut().flat_map(|track| &mut track.clips);
                clips.for_each(|clip| clip.forget_lost_objects(&objects));
            });
        }
    }

    pub(super) fn ensure_object(&self, object: ObjectId) -> Result<(), ClipOpError> {
        self.objects
            .get(object)
            .map(|_| ())
            .ok_or(ClipOpError::ObjectNotFound)
    }

    /// Привязывает клип к предмету или отпускает его. Отпущенный остаётся там, где его видят в
    /// момент `seen_at`.
    fn set_clip_follow(
        &mut self,
        clip: ClipId,
        follow: Option<Follow>,
        seen_at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        if let Some(follow) = &follow {
            self.ensure_object(follow.object)?;
        }
        let sights = self.sights_of(clip);
        let own_media = self.clip(clip).and_then(Clip::media_source);
        let target = follow.and_then(|follow| self.objects.get(follow.object));
        // Клип, едущий за предметом на самом себе, — это уже стабилизация, а не привязка.
        let is_itself = target.is_some_and(|object| own_media == Some(object.source()));
        let clip = self.editable_clip_mut(clip)?;
        if is_itself || (follow.is_some() && !clip.can_follow()) {
            return Err(ClipOpError::FollowRejected);
        }
        if clip.follow == follow {
            return Ok(EditOutcome::Unchanged);
        }
        if follow.is_none() {
            clip.settle(seen_at, &sights);
        }
        clip.follow = follow;
        Ok(EditOutcome::Changed)
    }

    /// Привязка, при которой ничего не сдвинется с места в момент `at`. `None` — предмета рядом
    /// с привязываемым нет.
    pub fn follow_from_here(
        &self,
        follower: Follower,
        object: ObjectId,
        at: Time,
    ) -> Option<Follow> {
        // Настоящее место предмета, даже если его сейчас не видно.
        const PLAIN: WhenHidden = WhenHidden::Continue;
        let nowhere = Pose {
            place: MaskVector::ZERO,
            scale: 1.0,
            rotation: 0.0,
        };
        // Примеряем привязку на копии документа: место предмета считает тот же код, что и на
        // экране, вместе со всеми правилами о том, какой клип его показывает.
        let mut trial = self.clone();
        let clip = follower.clip();
        let mut follow = match follower {
            Follower::Clip(_) => Follow::beside(object, nowhere),
            Follower::Mask { .. } => Follow::covering(object, nowhere),
        };
        follow.when_hidden = PLAIN;
        let target = trial.editable_clip_mut(clip).ok()?;
        match follower {
            Follower::Clip(_) => target.follow = Some(follow),
            Follower::Mask { mask, .. } => target.mask_mut(mask)?.set_follow(Some(follow)),
        }
        let sights = trial.sights_of(clip);
        let target = trial.clip(clip)?;
        let carry = match follower {
            Follower::Clip(_) => target.carry_at(at, &sights)?,
            Follower::Mask { mask, .. } => target.mask_carry_at(target.mask(mask)?, at, &sights)?,
        };
        Some(Follow {
            home: carry.target(),
            when_hidden: WhenHidden::default(),
            ..follow
        })
    }

    /// Предмет в кадре проекта на клипе `clip`, который его показывает: середина, размер и
    /// поворот, и насколько его видно.
    pub fn object_on_clip(
        &self,
        clip: ClipId,
        object: ObjectId,
        at: Time,
    ) -> Option<(Pose, Outline)> {
        let shown = self.clip(clip)?;
        let known = self.objects.get(object)?;
        (shown.media_source() == Some(known.source())).then_some(())?;
        let point = known
            .path()
            .sight_at(shown.source_time_at(at), 0.0, WhenHidden::Continue);
        let look = shown.shown_style_at(at, &self.sights_of(clip));
        let on_picture = Pose {
            place: point.pose.place.times(self.picture_width(known)?),
            ..point.pose
        };
        let pose = MaskPlane::new(MaskAnchor::Clip, &look).pose_to_frame(&on_picture);
        Some((pose, *known.outline()))
    }
}

impl Clip {
    /// Ехать за предметом может всё, что видно, кроме слоя эффектов: у него нет места.
    pub fn can_follow(&self) -> bool {
        self.accepts_effects_on(EffectTarget::Picture)
            && !matches!(self.content(), super::ClipContent::Adjustment)
    }

    /// Ставит ручки без ключей туда, где клип показала привязка.
    fn settle(&mut self, seen_at: Time, sights: &ClipSights) {
        let Some(carry) = self.carry_at(seen_at, sights) else {
            return;
        };
        let shown = carry.show_style(&self.evaluated_style_at(seen_at));
        let mut style = self.style.clone();
        for parameter in [
            StyleParameter::PositionX,
            StyleParameter::PositionY,
            StyleParameter::Rotation,
            StyleParameter::Scale,
            StyleParameter::ScaleY,
        ] {
            // У анимированной ручки одного значения нет: она остаётся при своих ключах.
            if self.keyframes.track(parameter).is_none() {
                parameter.write(&mut style, parameter.read(&shown));
            }
        }
        self.style = style;
    }

    fn forget_lost_objects(&mut self, objects: &TrackedObjects) {
        let exists = |follow: &Follow| objects.get(follow.object).is_some();
        self.follow = self.follow.filter(exists);
        self.change_mask_animation(|mask| {
            let kept = mask.follow().copied().filter(exists);
            mask.set_follow(kept);
        });
    }
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tests;
