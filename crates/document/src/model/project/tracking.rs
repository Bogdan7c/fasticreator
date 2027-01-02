//! Правка отслеженных предметов и привязок к ним.
use super::{Clip, ClipOpError, ClipSights, EditOutcome, LaidArea, Laying, MaskEdit, Project};
use crate::model::{
    ids::{ClipId, MaskId, MediaId, ObjectId},
    keyframe::{KeyframeParameter, StyleParameter},
    knowledge::Knowledge,
    shape::{EndShifts, LineEnd, Shape, ShapeBuild},
    steadiness::SteadyMode,
    time::Time,
    tracking::{FitEdit, Follow, MotionPath, NOWHERE, ObjectSpec, TrackedObjects, WhenHidden},
};

/// Что привязывают к предмету.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Follower {
    Clip(ClipId),
    Mask {
        clip: ClipId,
        mask: MaskId,
    },
    /// Конец линии: остальная её часть стоит, где стояла.
    LineEnd {
        clip: ClipId,
        end: LineEnd,
    },
    /// Кадр самого клипа: стабилизация держит предмет на месте.
    Frame(ClipId),
}

impl Follower {
    pub const fn clip(self) -> ClipId {
        match self {
            Self::Clip(clip)
            | Self::Mask { clip, .. }
            | Self::LineEnd { clip, .. }
            | Self::Frame(clip) => clip,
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
        /// Что положить на поверхность предмета, если её показали. `None` — привязанное остаётся
        /// там, где стояло.
        lay: Option<LaidArea>,
        /// Что делать привязанному, пока предмета не видно.
        when_hidden: WhenHidden,
    },
    /// Клип, который едет за поверхностью, встаёт внутрь неё или растягивается по углам.
    Lay {
        clip: ClipId,
        laying: Laying,
        area: LaidArea,
        /// Момент монтажа, в который предмет виден.
        at: Time,
    },
    /// Путь предмета починили или досчитали. Отсчёт у него прежний — от первой рамки.
    Mend {
        object: ObjectId,
        path: MotionPath,
        /// Кадр файла, на котором человек поправил рамку или решил, как быть. `None` — путь просто
        /// продолжили.
        checked: Option<Time>,
    },
    /// Весь путь нашли заново от первой рамки, по тому видео, которое в файле теперь. Кадры, проверенные человеком на прежнем, больше ничего не значат.
    Retrack {
        object: ObjectId,
        path: MotionPath,
    },
    /// Путь найден по прежнему видео, а человек посмотрел и сказал, что он годится и для нынешнего.
    LooksRight {
        object: ObjectId,
    },
    /// Углы плоской поверхности предмета.
    Surface {
        object: ObjectId,
        edit: FitEdit,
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
    /// Конец линии едет за предметом или, без привязки, стоит сам.
    HoldEnd {
        clip: ClipId,
        end: LineEnd,
        follow: Option<Follow>,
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
    pub(crate) fn edit_tracking(
        &mut self,
        edit: TrackingEdit,
        knowledge: &Knowledge,
    ) -> Result<TrackingOutcome, ClipOpError> {
        let outcome = match edit {
            TrackingEdit::Add {
                object,
                attach,
                at,
                lay,
                when_hidden,
            } => {
                let is_flat = !object.surface.is_empty();
                let object = self.add_tracked_object(*object)?;
                if let Some(follower) = attach {
                    self.attach(follower, object, at, when_hidden, knowledge)?;
                    if let Some(area) = lay.filter(|_| is_flat) {
                        self.lay_attached(follower, area, at, knowledge)?;
                    }
                }
                return Ok(TrackingOutcome::Added(object));
            }
            TrackingEdit::Mend {
                object,
                path,
                checked,
            } => self.change_object(object, |spec| {
                spec.surface = spec.surface.after_mending(&spec.outline, &spec.path, &path);
                spec.path = path;
                if let Some(checked) = checked
                    && let Err(index) = spec.checked.binary_search(&checked)
                {
                    spec.checked.insert(index, checked);
                }
            }),
            TrackingEdit::Retrack { object, path } => {
                let made_from = self.content_under(object)?;
                // Углы поверхности отсчитаны от рамки предмета, а она прежняя: где бы он теперь ни был, они поедут с ним.
                self.change_object(object, |spec| {
                    spec.path = path;
                    spec.checked = Vec::new();
                    spec.made_from = made_from;
                })
            }
            TrackingEdit::LooksRight { object } => self.accept_object(object),
            TrackingEdit::Surface { object, edit } => self.edit_surface(object, edit),
            TrackingEdit::Lay {
                clip,
                laying,
                area,
                at,
            } => self.lay_clip(clip, laying, area, at, knowledge),
            TrackingEdit::Rename { object, name } => self.rename_object(object, &name),
            TrackingEdit::Remove { object } => self.remove_tracked_object(object),
            TrackingEdit::Follow {
                clip,
                follow,
                seen_at,
            } => self.set_clip_follow(clip, follow, seen_at, knowledge),
            TrackingEdit::HoldEnd {
                clip,
                end,
                follow,
                seen_at,
            } => self.set_end_follow((clip, end), follow, seen_at, knowledge),
        };
        outcome.map(TrackingOutcome::Edited)
    }

    fn edit_surface(
        &mut self,
        object: ObjectId,
        edit: FitEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        if let FitEdit::Put { corners, .. } = edit
            && corners.sound().is_none()
        {
            return Err(ClipOpError::FollowRejected);
        }
        self.change_object(object, |spec| spec.change_surface(edit))
    }

    fn attach(
        &mut self,
        follower: Follower,
        object: ObjectId,
        at: Time,
        when_hidden: WhenHidden,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        if let Follower::Frame(clip) = follower {
            return self.hold_object(clip, object);
        }
        let follow = self
            .follow_from_here(follower, object, at, knowledge)
            .ok_or(ClipOpError::FollowRejected)?;
        let follow = Follow {
            when_hidden,
            ..follow
        };
        match follower {
            // Кадр держится за предмет стабилизацией, а не привязкой.
            Follower::Frame(_) => Err(ClipOpError::FollowRejected),
            Follower::Clip(clip) => self.set_clip_follow(clip, Some(follow), at, knowledge),
            Follower::LineEnd { clip, end } => {
                self.set_end_follow((clip, end), Some(follow), at, knowledge)
            }
            Follower::Mask { clip, mask } => {
                let follow = Some(follow);
                let seen_at = at;
                let edit = MaskEdit::Follow {
                    mask,
                    follow,
                    seen_at,
                };
                self.edit_clip_mask(clip, edit, knowledge)
            }
        }
    }

    /// Стабилизация клипа держит предмет на месте. Остальные её ручки не меняются.
    fn hold_object(&mut self, clip: ClipId, object: ObjectId) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let steadiness = known.steadiness().copied();
        let steadiness = steadiness.unwrap_or_default();
        self.set_clip_steadiness(clip, Some(steadiness.with_mode(SteadyMode::Object(object))))
    }

    pub const fn tracked_objects(&self) -> &TrackedObjects {
        &self.objects
    }

    fn add_tracked_object(&mut self, mut spec: ObjectSpec) -> Result<ObjectId, ClipOpError> {
        let source = self
            .media_source(spec.source)
            .ok_or(ClipOpError::MediaSourceNotFound)?;
        if source.frame_size().is_none() || !spec.outline.is_sound() {
            return Err(ClipOpError::FollowRejected);
        }
        // Кто искал, знает ролик в лицо точнее: документ о подмене файла узнаёт позже.
        spec.made_from = spec.made_from.or(source.content_mark());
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

    fn rename_object(&mut self, object: ObjectId, name: &str) -> Result<EditOutcome, ClipOpError> {
        let name = name.trim();
        if name.is_empty() {
            // Стёртое имя — это отказ от правки, а не безымянный предмет.
            return Ok(EditOutcome::Unchanged);
        }
        self.change_object(object, |spec| name.clone_into(&mut spec.name))
    }

    pub(super) fn change_object(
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
        // Открыть вложенный монтаж стоит дорого, а за предметами следят немногие.
        let sequences = self.sequences();
        let watching = sequences.filter(|(_, montage)| montage.clips().any(Clip::watches_objects));
        for sequence in watching.map(|(sequence, _)| sequence).collect::<Vec<_>>() {
            // Порядковые номера только что взяты у самого документа: такой монтаж есть всегда.
            let _ = self.in_sequence(sequence, |project| {
                let objects = project.objects.clone();
                let clips = project.clips_where(Clip::watches_objects);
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

    /// Может ли этот клип ехать за предметом из файла `source`. Спрашивают и раньше, чем предмет нашли: искать его минуты, чтобы потом отказать, незачем.
    pub fn may_follow(&self, clip: ClipId, source: MediaId) -> Result<(), ClipOpError> {
        let clip = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        // Клип, едущий за предметом на самом себе, — это уже стабилизация, а не привязка.
        let is_itself = clip.media_source() == Some(source);
        if is_itself || !clip.can_follow() {
            return Err(ClipOpError::FollowRejected);
        }
        Ok(())
    }

    /// Привязывает клип к предмету или отпускает его. Отпущенный остаётся там, где его видят в
    /// момент `seen_at`.
    fn set_clip_follow(
        &mut self,
        clip: ClipId,
        follow: Option<Follow>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        if let Some(follow) = &follow {
            self.ensure_object(follow.object)?;
        }
        let sights = self.sights_of(clip, knowledge);
        let target = follow.and_then(|follow| self.objects.get(follow.object));
        let may_follow = target.map_or(Ok(()), |object| self.may_follow(clip, object.source()));
        let recounted = follow.and_then(|follow| {
            let follower = Follower::Clip(clip);
            self.counted_from_here(follower, follow, seen_at, knowledge)
        });
        let clip = self.editable_clip_mut(clip)?;
        may_follow?;
        if clip.follow == follow {
            return Ok(EditOutcome::Unchanged);
        }
        let object = |follow: Option<Follow>| follow.map(|follow| follow.object);
        let lies = |follow: Option<Follow>| follow.map(|follow| follow.surface);
        let is_same_object = object(clip.follow) == object(follow);
        // У другого предмета свой отсчёт: до него ручки тоже ставятся туда, где клип видят. То же,
        // когда клип кладут на поверхность или поднимают с неё: ручки начинают значить другое.
        let is_laid_anew = is_same_object && lies(clip.follow) != lies(follow);
        // Ключи описывают весь путь клипа, и одним кадром их не пересчитать: отсчёт остаётся.
        let recounted = recounted.filter(|_| is_laid_anew && !clip.has_place_keys());
        if !is_same_object || recounted.is_some() {
            clip.settle(seen_at, &sights);
        }
        clip.follow = recounted.or(follow);
        Ok(EditOutcome::Changed)
    }

    /// Привязывает конец линии к предмету или отпускает его там, где его видят в момент `seen_at`.
    fn set_end_follow(
        &mut self,
        (clip, end): (ClipId, LineEnd),
        follow: Option<Follow>,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        if let Some(follow) = &follow {
            self.ensure_object(follow.object)?;
        }
        let sights = self.sights_of(clip, knowledge);
        let clip = self.editable_clip_mut(clip)?;
        let shape = clip.shape().ok_or(ClipOpError::ShapeExpected)?;
        if shape.kind().build() != ShapeBuild::Line {
            return Err(ClipOpError::FollowRejected);
        }
        let before = shape.tie(end).copied();
        if before == follow {
            return Ok(EditOutcome::Unchanged);
        }
        let object = |follow: Option<Follow>| follow.map(|follow| follow.object);
        let is_same_object = object(before) == object(follow);
        // Одним кадром ключи не пересчитать: анимированный конец остаётся при них.
        let is_keyed = clip.moves(KeyframeParameter::Shape(end.knob().id()));
        let released = (!is_same_object && !is_keyed).then(|| {
            let EndShifts { ends: shifts, .. } = clip.held_ends_at(seen_at, &sights).shifts;
            let own = shape.end_at(end, clip.local_time(seen_at));
            own.plus(shifts[end as usize])
        });
        clip.change_shape(|shape| {
            if let Some(place) = released {
                shape.set_constant(end.knob().id(), &place.into());
            }
            *shape.tie_mut(end) = follow;
        });
        Ok(EditOutcome::Changed)
    }

    /// Привязка, при которой ничего не сдвинется с места в момент `at`. `None` — предмета рядом
    /// с привязываемым нет.
    pub fn follow_from_here(
        &self,
        follower: Follower,
        object: ObjectId,
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<Follow> {
        let corners = self.objects.get(object)?.outline().corners();
        let follow = match follower {
            Follower::Clip(_) | Follower::LineEnd { .. } => {
                Follow::beside(object, NOWHERE, corners)
            }
            Follower::Mask { .. } => Follow::covering(object, NOWHERE, corners),
            Follower::Frame(_) => return None,
        };
        self.counted_from_here(follower, follow, at, knowledge)
    }

    /// Та же привязка, но с отсчётом от места предмета в момент `at`.
    fn counted_from_here(
        &self,
        follower: Follower,
        follow: Follow,
        at: Time,
        knowledge: &Knowledge,
    ) -> Option<Follow> {
        // Примеряем привязку на копии документа: место предмета считает тот же код, что и на
        // экране, вместе со всеми правилами о том, какой клип его показывает.
        let mut trial = self.clone();
        let clip = follower.clip();
        let plain = Follow {
            // Настоящее место предмета, даже если его сейчас не видно.
            when_hidden: WhenHidden::Continue,
            ..follow
        };
        let target = trial.editable_clip_mut(clip).ok()?;
        match follower {
            Follower::Clip(_) => target.follow = Some(plain),
            Follower::LineEnd { end, .. } => *target.shape_mut()?.tie_mut(end) = Some(plain),
            Follower::Mask { mask, .. } => target.mask_mut(mask)?.set_follow(Some(plain)),
            Follower::Frame(_) => return None,
        }
        let sights = trial.sights_of(clip, knowledge);
        let target = trial.clip(clip)?;
        let carry = match follower {
            Follower::Clip(_) => target.carry_at(at, &sights)?,
            Follower::LineEnd { end, .. } => target.end_carry_at(end, at, &sights)?,
            Follower::Mask { mask, .. } => target.mask_carry_at(target.mask(mask)?, at, &sights)?,
            Follower::Frame(_) => return None,
        };
        Some(Follow {
            home: carry.target(),
            home_corners: carry.target_corners(),
            ..follow
        })
    }
}

/// Ручки, которые вместе ставят клип в кадр.
pub(super) const PLACE_KNOBS: [StyleParameter; 5] = [
    StyleParameter::PositionX,
    StyleParameter::PositionY,
    StyleParameter::Rotation,
    StyleParameter::Scale,
    StyleParameter::ScaleY,
];

impl Clip {
    /// Ехать за предметом может всё, что видно, кроме слоя эффектов: у него нет места.
    pub fn can_follow(&self) -> bool {
        self.has_place()
    }

    /// Ставит ручки без ключей туда, где клип показала привязка.
    fn settle(&mut self, seen_at: Time, sights: &ClipSights) {
        let Some(carry) = self.carry_at(seen_at, sights) else {
            return;
        };
        let shown = carry.released_style(&self.evaluated_style_at(seen_at));
        let mut style = self.style.clone();
        for parameter in PLACE_KNOBS {
            // У анимированной ручки одного значения нет: она остаётся при своих ключах.
            if !self.keyframes.drives(parameter) {
                parameter.write(&mut style, parameter.read(&shown));
            }
        }
        self.style = style;
    }

    /// Есть ли ключи у места, размера или поворота.
    fn has_place_keys(&self) -> bool {
        let is_keyed = |parameter: &StyleParameter| self.keyframes.drives(*parameter);
        PLACE_KNOBS.iter().any(is_keyed)
    }

    /// Держится ли за отслеженные предметы сам клип, концы его линии или его маски.
    pub(super) fn watches_objects(&self) -> bool {
        let is_tied = |shape: &Shape| shape.ties().iter().any(Option::is_some);
        self.follow.is_some()
            || self.steadiness.is_some()
            || self.shape().is_some_and(is_tied)
            || self.all_masks().any(|(_, mask)| mask.follow().is_some())
    }

    fn forget_lost_objects(&mut self, objects: &TrackedObjects) {
        let exists = |follow: &Follow| objects.get(follow.object).is_some();
        self.follow = self.follow.filter(exists);
        // Держаться больше не за что: клип снова показан как снят.
        self.steadiness = self
            .steadiness
            .filter(|steadiness| match steadiness.mode() {
                SteadyMode::Object(object) => objects.get(object).is_some(),
                SteadyMode::Smooth | SteadyMode::Tripod => true,
            });
        if let Some(shape) = self.shape_mut() {
            for end in LineEnd::BOTH {
                let tie = shape.tie_mut(end);
                *tie = tie.filter(exists);
            }
        }
        self.change_mask_animation(|mask| {
            let kept = mask.follow().copied().filter(exists);
            mask.set_follow(kept);
        });
    }
}

#[cfg(test)]
#[path = "line_ends_tests.rs"]
mod line_ends_tests;

#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tests;
