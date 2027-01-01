//! Клип, который звучит сам: инструмент и то, что его заставляет играть.
//!
//! Инструмент и ноты лежат в проекте, а клип хранит только своё: на что он смотрит, ходит ли паттерн по кругу и ключи ручек.
//! Постоянные значения ручек — у инструмента: ими звучат все его клипы. Чтобы спросить ручку, не зная о проекте, клип держит
//! найденный для него инструмент; документом это не считается.
use crate::model::{
    difference::{Detail, Property},
    ids::{ClipId, InstrumentId, PatternId},
    inherit::{Inherit, Way, pick},
    instrument::Instrument,
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit},
    time::{TICKS_PER_SECOND, Time},
    wanted::{Picked, Wanted},
    weight::Weight,
};
use property::{Id, Knob, KnobValue};
use sound::{Anchor, Beat};
use std::sync::Arc;

/// Что бывает, когда паттерн кончился, а клип — ещё нет.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Repeats {
    /// Дальше тихо: играют только нарисованные ноты.
    #[default]
    Once,
    /// Паттерн идёт сначала, пока не кончится клип.
    Round,
}

essence::essence! {
    enum Repeats { Once, Round }
}

/// Удары, на каждый из которых инструмент отвечает.
#[derive(Debug, Clone, PartialEq)]
pub struct Hits {
    /// Клипы, чьи столкновения слышны. Клип могли разрезать: тогда здесь все его куски.
    pub of: Vec<ClipId>,
    /// Высота ответа. `None` — какая у инструмента для ударов своя, а у тех, кто играет только ноты, — тоника проекта.
    pub pitch: Option<f32>,
    /// Сколько держать ноту после удара. Колоколу и барабану это безразлично.
    pub length: Anchor,
}

essence::essence! {
    struct Hits { of, pitch, length }
}

impl Hits {
    /// Держать восьмую: короче — щелчок, а дольше удары сливались бы.
    const USUAL_LENGTH: Anchor = Anchor::Beat(Beat::new(0, 1, 2));

    pub const fn of(clips: Vec<ClipId>) -> Self {
        Self {
            of: clips,
            pitch: None,
            length: Self::USUAL_LENGTH,
        }
    }
}

/// Что инструмент играет.
#[derive(Debug, Clone, PartialEq)]
pub enum Plays {
    Pattern {
        pattern: PatternId,
        repeats: Repeats,
    },
    Hits(Hits),
}

essence::essence! {
    enum Plays { Pattern { pattern, repeats }, Hits(part) }
}

#[derive(Debug, Clone)]
pub struct Performance {
    instrument: InstrumentId,
    plays: Plays,
    /// Ноты, которые клип играл, пока его не повели удары. Вернут ноты — вернутся и они.
    resting: Option<(PatternId, Repeats)>,
    /// Ключи и ведущие ручек инструмента. То, чего нынешний инструмент не знает, тоже здесь.
    keyframes: KnobKeyframes,
    /// Инструмент, каким его нашёл проект.
    found: Option<Arc<Instrument>>,
}

essence::essence! {
    struct Performance { instrument, plays, resting, keyframes, found }
}

/// Одинаковы просьбы. Каким нашли инструмент, решает [`Performance::sounds_like`].
impl PartialEq for Performance {
    fn eq(&self, other: &Self) -> bool {
        self.instrument == other.instrument
            && self.plays == other.plays
            && self.resting == other.resting
            && self.keyframes == other.keyframes
    }
}

impl Performance {
    /// Начало паттерна на шкале материала. Клип тянут и влево, дальше первой ноты, а время материала отрицательным не
    /// бывает.
    pub const ORIGIN: Time = Time::from_ticks(3_600 * TICKS_PER_SECOND);

    pub fn new(instrument: InstrumentId, plays: Plays) -> Self {
        Self::restored(instrument, plays, None, KnobKeyframes::default())
    }

    pub const fn restored(
        instrument: InstrumentId,
        plays: Plays,
        resting: Option<(PatternId, Repeats)>,
        keyframes: KnobKeyframes,
    ) -> Self {
        Self {
            instrument,
            plays,
            resting,
            keyframes,
            found: None,
        }
    }

    pub const fn instrument(&self) -> InstrumentId {
        self.instrument
    }

    pub const fn plays(&self) -> &Plays {
        &self.plays
    }

    pub const fn resting(&self) -> Option<(PatternId, Repeats)> {
        self.resting
    }

    /// Паттерн, который клип играет сейчас.
    pub const fn pattern(&self) -> Option<(PatternId, Repeats)> {
        match self.plays {
            Plays::Pattern { pattern, repeats } => Some((pattern, repeats)),
            Plays::Hits(_) => None,
        }
    }

    pub const fn hits(&self) -> Option<&Hits> {
        match &self.plays {
            Plays::Hits(hits) => Some(hits),
            Plays::Pattern { .. } => None,
        }
    }

    /// Все паттерны, которые клип держит: и тот, что ждёт, пока удары не выключат.
    pub fn patterns(&self) -> impl Iterator<Item = PatternId> + use<> {
        let own = self.pattern().into_iter().chain(self.resting);
        own.map(|(pattern, _)| pattern)
    }

    /// Отвечает на удары. Ноты ждут своего часа.
    pub(in crate::model) fn play_hits(&mut self, hits: Hits) {
        if let Some(notes) = self.pattern() {
            self.resting = Some(notes);
        }
        self.plays = Plays::Hits(hits);
    }

    /// Играет ноты.
    pub(in crate::model) fn play_pattern(&mut self, pattern: PatternId, repeats: Repeats) {
        self.resting = None;
        self.plays = Plays::Pattern { pattern, repeats };
    }

    /// Смотрит на другие объекты проекта: у копии клипа свои инструмент и ноты.
    pub(in crate::model) fn move_to(
        &mut self,
        instrument: InstrumentId,
        mut pattern_of: impl FnMut(PatternId) -> PatternId,
    ) {
        self.instrument = instrument;
        self.found = None;
        if let Plays::Pattern { pattern, .. } = &mut self.plays {
            *pattern = pattern_of(*pattern);
        }
        if let Some((pattern, _)) = &mut self.resting {
            *pattern = pattern_of(*pattern);
        }
    }

    /// Меняет ссылки на клипы, чьи удары слышны.
    pub(in crate::model) fn change_clips(&mut self, change: impl Fn(&mut Vec<ClipId>)) {
        if let Plays::Hits(hits) = &mut self.plays {
            change(&mut hits.of);
        }
    }

    /// Перестаёт слушать удары и отпускает ведомые ручки. `false` — ни того, ни другого и не было.
    pub(in crate::model) fn let_go(&mut self) -> bool {
        let led: Vec<Id> = self.keyframes.leads().map(|(id, _)| id).collect();
        let is_struck = self.hits().is_some_and(|hits| !hits.of.is_empty());
        self.change_clips(Vec::clear);
        for id in &led {
            self.keyframes.set_lead(*id, None);
        }
        is_struck || !led.is_empty()
    }

    pub const fn found(&self) -> Option<&Arc<Instrument>> {
        self.found.as_ref()
    }

    /// Тот ли это инструмент, который клип уже держит.
    pub(in crate::model) fn is_found(&self, instrument: Option<&Arc<Instrument>>) -> bool {
        match (&self.found, instrument) {
            (Some(own), Some(other)) => Arc::ptr_eq(own, other),
            (None, None) => true,
            _ => false,
        }
    }

    pub(in crate::model) fn find(&mut self, instrument: Option<Arc<Instrument>>) {
        self.found = instrument;
    }

    /// Одинаково ли оба звучат: просят об одном, и инструмент у них один.
    pub fn sounds_like(&self, other: &Self) -> bool {
        self == other && self.found == other.found
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub fn knob(&self, id: Id) -> Option<&'static Knob> {
        self.found.as_ref()?.knob(id)
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой у инструмента нет.
    pub fn value_at(&self, id: Id, at: Time) -> Option<KnobValue> {
        let instrument = self.found.as_ref()?;
        let (knob, own) = (instrument.knob(id)?, instrument.value(id)?);
        Some(self.keyframes.settle(id, knob, own, at))
    }

    /// Ставит постоянное значение найденному инструменту. В проект его заносит тот, кто правит клип.
    pub(crate) fn set_constant(&mut self, id: Id, value: &KnobValue) {
        if let Some(found) = &mut self.found
            && found.value(id) != Some(value)
        {
            Arc::make_mut(found).set(id, value);
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        id: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(id).ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(knob, at, value)
    }

    pub(crate) fn change_track(&mut self, id: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let knob = self.knob(id);
        self.keyframes.change_knob(id, knob, edit)
    }

    /// Останавливает ручки на том, что слышно в момент `at`. Инструмент бывает общим с соседним клипом, поэтому значение
    /// остаётся ключом этого клипа.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        let shown = moving.into_iter();
        let shown = shown.filter_map(|id| Some((id, self.value_at(id, at)?)));
        let shown: Vec<(Id, KnobValue)> = shown.collect();
        self.keyframes = KnobKeyframes::default();
        for (id, value) in shown {
            // Значение только что взято у этой самой ручки, а начало есть у любого клипа.
            let _ = self.upsert_key(id, Time::ZERO, &value);
        }
    }

    /// Все отличия от `before`, вместе с ручками.
    pub(in crate::model) fn all_changes_since(
        &self,
        before: &Self,
        detail: Detail,
    ) -> Vec<Property> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            instrument,
            plays,
            resting,
            keyframes,
            found: _,
        } = self;
        let is_other_music = *plays != before.plays || *resting != before.resting;
        let fields = [
            (*instrument != before.instrument).then_some(INSTRUMENT),
            is_other_music.then_some(PLAYS),
        ];
        let fields = fields.into_iter().flatten().map(Property::Field);
        fields
            .chain(keyframes.curves_since(&before.keyframes, detail, |knob| knob))
            .collect()
    }
}

impl Performance {
    /// Берёт у `now` выбранное у партии клипа `clip`. Самого инструмента в клипе нет: его найдёт проект.
    pub(in crate::model) fn take_all(&mut self, now: &Self, clip: ClipId, picked: Picked<'_>) {
        let has = |property| picked.takes_in_part(clip, INSTRUMENT, property, |_| None);
        let wanted = Wanted::of(&has);
        wanted.put(INSTRUMENT, &mut self.instrument, &now.instrument);
        wanted.put(PLAYS, &mut self.plays, &now.plays);
        wanted.put(PLAYS, &mut self.resting, &now.resting);
        self.keyframes.take(&now.keyframes, |knob| knob, wanted);
    }
}

/// Имя части клипа, которая звучит сама: под ним названы и её ручки.
pub(in crate::model) const INSTRUMENT: &str = "instrument";
/// Что клип играет.
pub(in crate::model) const PLAYS: &str = "plays";

impl Inherit for Performance {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            instrument: pick(&self.instrument, &then.instrument, &now.instrument),
            plays: pick(&self.plays, &then.plays, &now.plays),
            resting: pick(&self.resting, &then.resting, &now.resting),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            found: now.found.clone(),
        }
    }
}

impl Weight for Performance {
    fn heap(&self) -> usize {
        let clips = self
            .hits()
            .map_or(0, |hits| hits.of.capacity() * size_of::<ClipId>());
        // Найденный инструмент — тот же, что лежит в проекте: его вес уже посчитан там.
        size_of::<Self>() + clips + self.keyframes.heap()
    }
}
