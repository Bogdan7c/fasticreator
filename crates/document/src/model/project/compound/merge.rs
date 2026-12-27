//! Клип вида графики: что в нём от основы, а что своё.
use super::{Clip, ClipContent};
use crate::model::project::parts;
use crate::model::{
    inherit::{Inherit, pick},
    keyframe::KeyframeParameter,
};

impl Clip {
    /// То же место на таймлайне и тот же отрезок материала: это у всех видов общее.
    pub(super) fn stands_like(&self, other: &Self) -> bool {
        let is_same_source = match (&self.content, &other.content) {
            (ClipContent::Media(own), ClipContent::Media(others)) => own == others,
            (ClipContent::Compound(own), ClipContent::Compound(others)) => own == others,
            (own, others) => std::mem::discriminant(own) == std::mem::discriminant(others),
        };
        is_same_source && self.is_placed_like(other)
    }

    /// Нечего ли менять в [`Self::stand_like`].
    pub(in crate::model::project) fn is_placed_like(&self, base: &Self) -> bool {
        self.id == base.id
            && self.stream == base.stream
            && self.timeline == base.timeline
            && self.source_start == base.source_start
            && self.speed == base.speed
            && self.motion == base.motion
            && self.content_length == base.content_length
            && self.link == base.link
    }

    /// Ставит клип туда, где стоит `base`.
    pub(super) fn stand_like(&mut self, base: &Self) {
        self.id = base.id;
        self.stream = base.stream;
        self.timeline = base.timeline;
        self.source_start = base.source_start;
        self.speed.clone_from(&base.speed);
        self.motion = base.motion;
        self.content_length = base.content_length;
        self.link = base.link;
    }

    /// Этот клип вида после правки основы. `then` — основа до неё, `now` — после.
    pub(super) fn inherited(&self, then: &Self, now: &Self) -> Self {
        let words = |clip: &Self| match &clip.content {
            ClipContent::Text { text } => Some(text.clone()),
            _ => None,
        };
        let content = match (&self.content, &then.content, &now.content) {
            (ClipContent::Shape(own), ClipContent::Shape(then), ClipContent::Shape(now)) => {
                ClipContent::Shape(Box::new(own.inherited(then, now)))
            }
            (
                ClipContent::Simulation(own),
                ClipContent::Simulation(then),
                ClipContent::Simulation(now),
            ) => ClipContent::Simulation(Box::new(own.inherited(then, now))),
            (own, then, now) => pick(own, then, now),
        };
        let presentations = [self, then, now].map(|clip| clip.text_presentation.as_deref());
        let text_presentation = match presentations {
            [Some(own), Some(before), Some(after)] => {
                let is_same_text = words(self) == words(then);
                Some(Box::new(own.inherited(before, after, is_same_text)))
            }
            _ => now.text_presentation.clone(),
        };
        // Перечислены все поля: забытое новое поле не соберётся.
        parts::Clip {
            id: now.id,
            name: pick(&self.name, &then.name, &now.name),
            content,
            text_presentation,
            stream: now.stream,
            timeline: now.timeline,
            source_start: now.source_start,
            speed: now.speed.clone(),
            speed_rendering: pick(
                &self.speed_rendering,
                &then.speed_rendering,
                &now.speed_rendering,
            ),
            motion: now.motion,
            enabled: pick(&self.enabled, &then.enabled, &now.enabled),
            fades: pick(&self.fades, &then.fades, &now.fades),
            motions: self.motions.inherited(&then.motions, &now.motions),
            ends: pick(&self.ends, &then.ends, &now.ends),
            blur: pick(&self.blur, &then.blur, &now.blur),
            voice_care: pick(&self.voice_care, &then.voice_care, &now.voice_care),
            style: self.style.inherited(&then.style, &now.style),
            keyframes: self.keyframes.inherited(&then.keyframes, &now.keyframes),
            effects: self.effects.inherited(&then.effects, &now.effects),
            masks: self.masks.inherited(&then.masks, &now.masks),
            silhouette: self.silhouette.inherited(&then.silhouette, &now.silhouette),
            follow: pick(&self.follow, &then.follow, &now.follow),
            belonging: pick(&self.belonging, &then.belonging, &now.belonging),
            beside: pick(&self.beside, &then.beside, &now.beside),
            matte: pick(&self.matte, &then.matte, &now.matte),
            pins: self.pins.inherited(&then.pins, &now.pins),
            copies: self.copies.inherited(&then.copies, &now.copies),
            physics: self.physics.inherited(&then.physics, &now.physics),
            repaint: self.repaint.inherited(&then.repaint, &now.repaint),
            outside: self.outside.inherited(&then.outside, &now.outside),
            content_length: now.content_length,
            frames: pick(&self.frames, &then.frames, &now.frames),
            steadiness: pick(&self.steadiness, &then.steadiness, &now.steadiness),
            link: now.link,
        }
        .into()
    }

    /// Стоит ли ручка у обоих клипов одинаково: и значение, и ключи, и связь.
    pub fn has_same_knob(&self, other: &Self, parameter: KeyframeParameter) -> bool {
        // Постоянное значение видно там, где ключей ещё нет: дорожки сравниваются отдельно.
        let shown = |clip: &Self| clip.parameter_at(parameter, clip.start());
        self.lead(parameter) == other.lead(parameter)
            && self.keyframe_track(parameter) == other.keyframe_track(parameter)
            && shown(self) == shown(other)
    }

    /// Одинаковы ли клипы во всём, кроме места на таймлайне.
    pub fn looks_like(&self, other: &Self) -> bool {
        let mut placed = self.clone();
        placed.stand_like(other);
        placed == *other
    }
}
