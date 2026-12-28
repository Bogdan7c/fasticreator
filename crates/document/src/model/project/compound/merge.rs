//! Клип вида графики: что в нём от основы, а что своё.
use super::{Clip, ClipContent};
use crate::model::project::parts;
use crate::model::{
    inherit::{Inherit, Way, pick},
    keyframe::KeyframeParameter,
};

impl Clip {
    /// То же место на таймлайне и тот же отрезок материала: это у всех видов общее.
    pub(super) fn stands_like(&self, other: &Self) -> bool {
        self.has_same_material(other) && self.is_placed_like(other)
    }

    /// Одно и то же ли оба показывают: тот же файл, та же графика или свой рисунок того же вида.
    pub(in crate::model::project) fn has_same_material(&self, other: &Self) -> bool {
        match (&self.content, &other.content) {
            (ClipContent::Media(own), ClipContent::Media(others)) => own == others,
            (ClipContent::Compound(own), ClipContent::Compound(others)) => own == others,
            (ClipContent::Instrument(own), ClipContent::Instrument(others)) => {
                own.instrument() == others.instrument()
            }
            (own, others) => std::mem::discriminant(own) == std::mem::discriminant(others),
        }
    }

    /// Нечего ли менять в [`Self::stand_like`].
    pub(in crate::model::project) fn is_placed_like(&self, base: &Self) -> bool {
        self.id == base.id && self.link == base.link && self.stands_where(base)
    }

    /// Тот же ли это отрезок таймлайна с тем же материалом под ним.
    fn stands_where(&self, base: &Self) -> bool {
        self.stream == base.stream
            && self.timeline == base.timeline
            && self.source_start == base.source_start
            && self.speed == base.speed
            && self.motion == base.motion
            && self.content_length == base.content_length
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

    /// Этот клип после чужой правки: `then` — каким он был до неё, `now` — каким стал. У вида графики чужая правка — это
    /// правка основы, и место на таймлайне всегда берут у неё.
    pub(in crate::model::project) fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let words = |clip: &Self| match &clip.content {
            ClipContent::Text { text } => Some(text.clone()),
            _ => None,
        };
        let content = match (&self.content, &then.content, &now.content) {
            (ClipContent::Shape(own), ClipContent::Shape(then), ClipContent::Shape(now)) => {
                ClipContent::Shape(Box::new(own.inherited(then, now, way)))
            }
            (
                ClipContent::Simulation(own),
                ClipContent::Simulation(then),
                ClipContent::Simulation(now),
            ) => ClipContent::Simulation(Box::new(own.inherited(then, now, way))),
            (
                ClipContent::Instrument(own),
                ClipContent::Instrument(then),
                ClipContent::Instrument(now),
            ) => ClipContent::Instrument(Box::new(own.inherited(then, now, way))),
            (own, then, now) => pick(own, then, now),
        };
        let presentations = [self, then, now].map(|clip| clip.text_presentation.as_deref());
        let text_presentation = match presentations {
            [Some(own), Some(before), Some(after)] => {
                let is_same_text = words(self) == words(then);
                Some(Box::new(own.inherited(before, after, is_same_text, way)))
            }
            _ if way == Way::Look => now.text_presentation.clone(),
            _ => pick(
                &self.text_presentation,
                &then.text_presentation,
                &now.text_presentation,
            ),
        };
        let is_moved = way == Way::Edits && !self.stands_where(then);
        // Место — одно целое: дорожка, края, начало материала и скорость не сходятся по частям.
        let placed = if is_moved { self } else { now };
        // Перечислены все поля: забытое новое поле не соберётся.
        let mut merged: Self = parts::Clip {
            id: now.id,
            name: pick(&self.name, &then.name, &now.name),
            content,
            text_presentation,
            stream: placed.stream,
            timeline: placed.timeline,
            source_start: placed.source_start,
            speed: placed.speed.clone(),
            speed_rendering: pick(
                &self.speed_rendering,
                &then.speed_rendering,
                &now.speed_rendering,
            ),
            motion: placed.motion,
            enabled: pick(&self.enabled, &then.enabled, &now.enabled),
            fades: pick(&self.fades, &then.fades, &now.fades),
            motions: self.motions.inherited(&then.motions, &now.motions, way),
            ends: pick(&self.ends, &then.ends, &now.ends),
            blur: pick(&self.blur, &then.blur, &now.blur),
            voice_care: pick(&self.voice_care, &then.voice_care, &now.voice_care),
            style: self.style.inherited(&then.style, &now.style, way),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            effects: self.effects.inherited(&then.effects, &now.effects, way),
            masks: self.masks.inherited(&then.masks, &now.masks, way),
            silhouette: self
                .silhouette
                .inherited(&then.silhouette, &now.silhouette, way),
            follow: pick(&self.follow, &then.follow, &now.follow),
            belonging: pick(&self.belonging, &then.belonging, &now.belonging),
            beside: pick(&self.beside, &then.beside, &now.beside),
            matte: pick(&self.matte, &then.matte, &now.matte),
            pins: self.pins.inherited(&then.pins, &now.pins, way),
            copies: self.copies.inherited(&then.copies, &now.copies, way),
            physics: self.physics.inherited(&then.physics, &now.physics, way),
            repaint: self.repaint.inherited(&then.repaint, &now.repaint, way),
            outside: self.outside.inherited(&then.outside, &now.outside, way),
            content_length: placed.content_length,
            frames: self.frames.inherited(&then.frames, &now.frames, way),
            steadiness: pick(&self.steadiness, &then.steadiness, &now.steadiness),
            link: match way {
                Way::Look => now.link,
                Way::Edits => pick(&self.link, &then.link, &now.link),
            },
        }
        .into();
        if way == Way::Look && !merged.has_one_way_to_move() {
            merged.move_like(self);
        }
        merged
    }

    /// Сведённый из двух правок клип, у вещей которого разные подписи. `base` — от кого часть их пришла: у вида графики это
    /// его основа.
    #[must_use]
    pub(in crate::model::project) fn with_own_labels(mut self, base: Option<&Self>) -> Self {
        self.pins.part_labels(base.map(|base| &base.pins));
        if let Some(copies) = &mut self.copies {
            copies.part_labels(base.and_then(Self::copies));
        }
        if let ClipContent::Simulation(particles) = &mut self.content {
            particles.part_labels(base.and_then(Self::simulation));
        }
        self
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
