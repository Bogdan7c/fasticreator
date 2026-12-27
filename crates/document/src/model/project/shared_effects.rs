//! Правки, общие для нескольких клипов: группы и всех клипов одного файла.
//!
//! У каждого клипа лежит своя копия (`creative::shared`), а этот модуль следит, чтобы изменение
//! одной дошло до остальных — в составных клипах тоже. Запертые дорожки не меняются: замок
//! сильнее. Такой клип догонит остальных при следующей правке после того, как дорожку отопрут.
use super::{Clip, ClipOpError, EditOutcome, Project};
use crate::model::{
    creative::{EffectInstance, EffectKind, ShareScope, SharedEffect, StackEnd},
    ids::{ClipId, EffectId, IdAllocator, MaskId, MediaId, ShareId},
    time::Time,
};

/// К чему относится правка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareTarget {
    /// К этому клипу и ещё к названным.
    Clips(Vec<ClipId>),
    /// Ко всем клипам файла, из которого взят этот.
    Source,
}

impl Clip {
    fn accepts_kind(&self, kind: &EffectKind) -> bool {
        kind.target()
            .is_some_and(|target| self.accepts_effects_on(target))
    }

    /// Кладёт копию общей правки. Ключи за концом клипа не нужны.
    fn receive_shared(&mut self, sample: &EffectInstance, end: StackEnd, ids: &mut IdAllocator) {
        let mut copy = sample.copy_for_sharing(ids);
        copy.keep_animation(Time::ZERO, self.duration());
        self.effects.place_copy(copy, end);
    }
}

impl Project {
    /// Делает правку общей. Клип, на котором она уже лежит, второй раз её не получает.
    pub(crate) fn share_clip_effect(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        target: ShareTarget,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip_id)?;
        let stack = clip.effects.instances();
        let index = stack
            .iter()
            .position(|instance| instance.id() == effect)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        let mut sample = stack[index].clone();
        let is_last = index > 0 && index + 1 == stack.len();
        // Правка до всех остальных готовит картинку, последняя — придаёт общий вид.
        let end = if is_last {
            StackEnd::Last
        } else {
            StackEnd::First
        };
        let media = clip.media_source();
        if !clip.accepts_kind(sample.kind()) {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        let scope = match &target {
            ShareTarget::Clips(_) => ShareScope::Clips,
            ShareTarget::Source => ShareScope::Source,
        };
        let earlier = sample.shared();
        // Группу расширяют под прежней отметкой, иначе остальные её клипы остались бы в старой.
        let kept = earlier.filter(|shared| shared.scope == scope);
        let shared = kept.unwrap_or_else(|| SharedEffect {
            id: self.ids.share(),
            scope,
        });
        sample = sample.sharing(Some(shared));
        self.editable_clip_mut(clip_id)?
            .effects
            .share(effect, Some(shared));
        let spread = Spread {
            sample,
            earlier: earlier.map(|shared| shared.id),
            shared,
            end,
        };
        match target {
            ShareTarget::Clips(clips) => {
                for other in clips.into_iter().filter(|other| *other != clip_id) {
                    spread.reach(self.ids_and_clip(other)?);
                }
            }
            ShareTarget::Source => {
                let media = media.ok_or(ClipOpError::EffectUnsupportedForClip)?;
                self.share_with_source(media, &spread);
            }
        }
        Ok(EditOutcome::Changed)
    }

    /// Клип открытого монтажа вместе со счётчиком номеров.
    fn ids_and_clip(&mut self, clip: ClipId) -> Result<(&mut IdAllocator, &mut Clip), ClipOpError> {
        let mut tracks = self.montage.tracks.iter_mut();
        let track = tracks
            .find(|track| track.clips.iter().any(|known| known.id == clip))
            .ok_or(ClipOpError::ClipNotFound)?;
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        let mut clips = track.clips.iter_mut();
        let clip = clips
            .find(|known| known.id == clip)
            .ok_or(ClipOpError::ClipNotFound)?;
        Ok((&mut self.ids, clip))
    }

    fn share_with_source(&mut self, media: MediaId, spread: &Spread) {
        if let Some(source) = self.media.get_mut(media)
            && source.corrections().sharing(spread.shared.id).is_none()
        {
            // У файла нет ни начала, ни конца клипа: ключам там не на что опереться.
            let mut template = spread.sample.copy_for_sharing(&mut self.ids);
            template.forget_animation();
            source.corrections_mut().place_copy(template, spread.end);
        }
        self.each_open_clip_everywhere(|ids, clip| {
            if clip.media_source() == Some(media) {
                spread.reach((ids, clip));
            }
        });
    }

    /// Новая общая правка сразу на нескольких клипах.
    pub(crate) fn add_shared_effect(
        &mut self,
        clips: &[ClipId],
        kind: EffectKind,
    ) -> Result<EffectId, ClipOpError> {
        let [first, others @ ..] = clips else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Первой: цвет правят до таблиц и бликов, пока в картинке есть весь запас яркости.
        let place = crate::model::creative::EffectPlacement::First;
        let effect = self.place_clip_effect(*first, kind, place)?;
        self.share_clip_effect(*first, effect, ShareTarget::Clips(others.to_vec()))?;
        Ok(effect)
    }

    /// Правка остаётся на клипе, но дальше живёт сама по себе.
    pub(crate) fn detach_clip_effect(
        &mut self,
        clip: ClipId,
        effect: EffectId,
    ) -> Result<EditOutcome, ClipOpError> {
        let stack = &mut self.editable_clip_mut(clip)?.effects;
        let instance = stack
            .instance(effect)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        if instance.shared().is_none() {
            return Ok(EditOutcome::Unchanged);
        }
        stack.share(effect, None);
        Ok(EditOutcome::Changed)
    }

    /// Убирает общую правку отовсюду, и у файла тоже.
    pub(crate) fn remove_shared_effect(
        &mut self,
        clip: ClipId,
        effect: EffectId,
    ) -> Result<EditOutcome, ClipOpError> {
        let instance = self.editable_clip_mut(clip)?.effects.instance(effect);
        let instance = instance.ok_or(ClipOpError::EffectNotFound { effect })?;
        let Some(shared) = instance.shared() else {
            return self.remove_clip_effect(clip, effect);
        };
        let remove = |stack: &mut crate::model::creative::EffectStack| {
            if let Some(own) = stack.sharing(shared.id).map(EffectInstance::id) {
                stack.remove(own);
            }
        };
        for source in self.media.sources_mut() {
            remove(source.corrections_mut());
        }
        self.each_open_clip_everywhere(|_, clip| remove(&mut clip.effects));
        Ok(EditOutcome::Changed)
    }

    /// Общие правки всех файлов проекта.
    pub(super) fn source_corrections(&self) -> impl Iterator<Item = &EffectInstance> {
        let sources = self.media.sources().iter();
        sources.flat_map(|source| source.corrections().instances())
    }

    /// На скольких клипах всех монтажей лежит общая правка.
    pub fn clips_sharing(&self, shared: ShareId) -> usize {
        let clips = self.clips_everywhere();
        clips
            .filter(|clip| clip.effects.sharing(shared).is_some())
            .count()
    }

    /// Выполняет правку одного эффекта и разносит её по клипам, у которых он общий.
    pub(super) fn edit_shared(
        &mut self,
        clip: ClipId,
        effect: EffectId,
        edit: impl FnOnce(&mut Self) -> Result<EditOutcome, ClipOpError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let instance = |project: &Self| {
            let effects = project.clip(clip)?.effects();
            effects.instance(effect).cloned()
        };
        let before = instance(self).filter(|it| it.shared().is_some());
        let outcome = edit(self)?;
        if let (Some(before), EditOutcome::Changed) = (before, outcome)
            && let Some(edited) = instance(self)
        {
            let masks = before.masks().masks().iter();
            let masks: Vec<MaskId> = masks.map(|mask| mask.id()).collect();
            for source in self.media.sources_mut() {
                let corrections = source.corrections_mut();
                corrections.follow_shared(&edited, &masks, &mut self.ids);
            }
            self.each_open_clip_everywhere(|ids, clip| {
                clip.effects.follow_shared(&edited, &masks, ids);
            });
        }
        Ok(outcome)
    }

    /// Новый клип файла сразу получает его общие правки.
    pub(super) fn dress_new_clip(&mut self, clip: &mut Clip) {
        let source = clip.media_source().and_then(|media| self.media.get(media));
        let Some(source) = source else {
            return;
        };
        for sample in source.corrections().instances() {
            if clip.accepts_kind(sample.kind()) {
                clip.receive_shared(sample, StackEnd::Last, &mut self.ids);
            }
        }
    }

    /// Все клипы незапертых дорожек во всех монтажах.
    fn each_open_clip_everywhere(&mut self, mut edit: impl FnMut(&mut IdAllocator, &mut Clip)) {
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        for sequence in sequences {
            let visited = self.in_sequence(sequence, |project| {
                let tracks = project
                    .montage
                    .tracks
                    .iter_mut()
                    .filter(|track| !track.locked);
                for clip in tracks.flat_map(|track| &mut track.clips) {
                    edit(&mut project.ids, clip);
                }
            });
            debug_assert!(visited.is_ok(), "монтажи только что перечислены");
        }
    }
}

/// Правка, которую раздают клипам.
struct Spread {
    sample: EffectInstance,
    /// Прежняя отметка: у клипов с ней правка уже есть, меняется только отметка.
    earlier: Option<ShareId>,
    shared: SharedEffect,
    end: StackEnd,
}

impl Spread {
    fn reach(&self, (ids, clip): (&mut IdAllocator, &mut Clip)) {
        let stack = &mut clip.effects;
        if stack.sharing(self.shared.id).is_some() || !clip.accepts_kind(self.sample.kind()) {
            return;
        }
        let earlier = self.earlier.and_then(|id| clip.effects.sharing(id));
        match earlier.map(EffectInstance::id) {
            Some(own) => {
                clip.effects.share(own, Some(self.shared));
            }
            None => clip.receive_shared(&self.sample, self.end, ids),
        }
    }
}

#[cfg(test)]
#[path = "shared_effects_tests.rs"]
mod tests;
