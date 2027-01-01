//! Расчёт внутри клипа: пока частицы, дальше сюда встанут вода, дым и ткань.
//!
//! Документ хранит только ручки. Где сейчас каждая частица, знает видеокарта: она проходит те же шаги с
//! начала и потому всегда приходит к той же картинке. Чтобы разрез и обрезка ничего в ней не меняли, клип
//! помнит и то, чего на нём уже не видно: ключи отрезанной части ([`past`]).
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `particles` | Имена ручек частиц |
//! | `forces` | Силы: места на картинке, которые тянут, крутят и дуют |
//! | `past` | Ключи отрезанного начала |
//! | `preset` | Готовые наборы: снег, искры, конфетти |
mod forces;
mod particles;
mod past;
mod preset;

pub use forces::{Force, ForceKnob, ForceNumber, ForcePush, MOST_FORCES};
pub use particles::{ParticleKnob, ParticleLanding, ParticleOrigin, ParticleShape};
pub use past::{PastKeys, PastSpan};
pub use preset::ParticlePreset;

use super::{
    difference::{Compare, Detail, DocumentObject, Property, changed_knobs, compares},
    ids::{ClipId, MediaId},
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit},
    mask::MaskVector,
    settings::FrameSize,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick, pick_each};
use crate::model::marks::Marks;
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue, holds};

/// Высота кадра, под которую подобраны заводские размеры.
const USUAL_FRAME: f32 = 1080.0;

/// Чем нарисована каждая частица, когда у неё своя картинка.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParticlePicture {
    /// Файл проекта.
    Media(MediaId),
    /// Клип монтажа: титр, фигура, логотип. Разрезанный — всеми кусками.
    Clips(Vec<ClipId>),
}

essence::essence! {
    enum ParticlePicture { Media(part), Clips(part) }
}

/// Как частицы встречаются с чужим клипом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MeetingKind {
    LandsOn,
    GoesBehind,
}

impl MeetingKind {
    pub const BOTH: [Self; 2] = [Self::LandsOn, Self::GoesBehind];
}

/// Частицы клипа со значениями ручек и их ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Simulation {
    /// Из какого набора они взяты: к нему возвращает сброс.
    preset: Option<Id>,
    values: KnobValues,
    keyframes: KnobKeyframes,
    /// Ключи той части, которую отрезали слева.
    past: PastKeys,
    /// Клип, с края или изнутри которого летят частицы; разрезанный — всеми кусками.
    source: Vec<ClipId>,
    picture: Option<ParticlePicture>,
    /// На кого частицы садятся и кто закрывает собой дальние. Каждый клип — всеми своими кусками.
    lands_on: Vec<ClipId>,
    behind: Vec<ClipId>,
    forces: Marks<ForceNumber>,
}

essence::essence! {
    struct Simulation { preset, values, keyframes, past, source, picture, lands_on, behind, forces }
}

compares!(Simulation {
    preset, past, source, picture, lands_on, behind;
    values, keyframes, forces
});

impl Inherit for Simulation {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            preset: pick(&self.preset, &then.preset, &now.preset),
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            past: pick(&self.past, &then.past, &now.past),
            source: pick(&self.source, &then.source, &now.source),
            picture: pick(&self.picture, &then.picture, &now.picture),
            lands_on: pick(&self.lands_on, &then.lands_on, &now.lands_on),
            behind: pick(&self.behind, &then.behind, &now.behind),
            forces: self.forces.inherited(&then.forces, &now.forces, way),
        }
    }
}

/// Всё, что частицы хранят в файле, кроме ручек и ключей.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimulationParts {
    pub preset: Option<Id>,
    pub past: PastKeys,
    pub source: Vec<ClipId>,
    pub picture: Option<ParticlePicture>,
    pub lands_on: Vec<ClipId>,
    pub behind: Vec<ClipId>,
    /// Силы вместе с подписями.
    pub forces: Vec<(ForceNumber, u64)>,
}

impl Simulation {
    pub(in crate::model) fn part_labels(&mut self, base: Option<&Self>) {
        self.forces.part_labels(base.map(|base| &base.forces));
    }

    /// Берёт у `now` выбранное у частиц клипа `clip`: ручки, связи и силы.
    pub(in crate::model) fn take_all(&mut self, now: &Self, clip: ClipId, picked: Picked<'_>) {
        let object = |force| DocumentObject::Force { clip, force };
        self.forces.take(&now.forces, object, picked);
        let owner = |knob| ForceKnob::from_id(knob).map(|(force, _)| object(force));
        let has = |property| picked.takes_in_part(clip, "particles", property, owner);
        let wanted = Wanted::of(&has);
        self.take(now, wanted);
        wanted.put_values(&mut self.values, &now.values);
        self.keyframes.take(&now.keyframes, |knob| knob, wanted);
    }

    /// Все отличия от `before`, вместе с ручками. Сами силы сюда не входят.
    pub(in crate::model) fn all_changes_since(
        &self,
        before: &Self,
        detail: Detail,
    ) -> Vec<Property> {
        let knobs = changed_knobs(
            [&before.values, &self.values],
            [&before.keyframes, &self.keyframes],
            detail,
        );
        self.changed_since(before)
            .into_iter()
            .chain(knobs)
            .collect()
    }

    /// Начало расчёта на шкале материала. Клип можно вытянуть влево дальше того места, где его создали, а время
    /// материала отрицательным не бывает.
    pub const ORIGIN: Time = Time::from_ticks(3_600 * super::time::TICKS_PER_SECOND);

    /// Частицы из файла. Чужие и негодные значения не остаются.
    pub fn restored(
        saved: &KnobValues,
        mut keyframes: KnobKeyframes,
        parts: SimulationParts,
    ) -> Self {
        let mut fresh = Self {
            preset: parts.preset,
            past: parts.past,
            source: parts.source,
            picture: parts.picture,
            lands_on: parts.lands_on,
            behind: parts.behind,
            forces: Marks::restored(parts.forces, MOST_FORCES),
            ..Self::default()
        };
        for (key, value) in saved {
            fresh.set_constant(*key, value);
        }
        keyframes.retain(|key| fresh.knob(key).is_some());
        fresh.keyframes = keyframes;
        fresh
    }

    /// Описание ручки. `None` — такой здесь нет.
    pub fn knob(&self, key: Id) -> Option<&'static Knob> {
        ParticleKnob::described(key).or_else(|| {
            let (force, knob) = ForceKnob::from_id(key)?;
            self.forces.contains(force).then(|| knob.knob())
        })
    }

    pub const fn preset(&self) -> Option<Id> {
        self.preset
    }

    /// Каким значение ручки было у плитки, из которой частицы взяты.
    pub fn factory(&self, knob: &Knob, frame: FrameSize) -> KnobValue {
        if let Some((_, ForceKnob::Radius)) = ForceKnob::from_id(knob.id()) {
            return KnobValue::Number(Self::usual_reach(frame));
        }
        let preset = self.preset.and_then(ParticlePreset::find);
        let own = preset.and_then(|preset| preset.simulation(frame).constant(knob.id()));
        own.unwrap_or_else(|| knob.default())
    }

    /// Радиус новой силы: на экране её видно всю, и до края кадра она не достаёт.
    pub fn usual_reach(frame: FrameSize) -> f32 {
        /// Доля короткой стороны кадра.
        const SHARE: f32 = 0.3;
        frame.width().min(frame.height()) as f32 * SHARE
    }

    /// Название ручки для списка ключей: там не видно, какой она силы.
    pub fn knob_label(&self, id: Id) -> Option<String> {
        if let Some((force, knob)) = ForceKnob::from_id(id) {
            return Some(format!(
                "{}: {}",
                self.force_name(force),
                knob.knob().name()
            ));
        }
        ParticleKnob::described(id).map(|knob| knob.name().to_owned())
    }

    /// Имена всех ручек, видны они сейчас или нет.
    pub fn knob_ids(&self) -> Vec<Id> {
        let own = ParticleKnob::all().iter().map(Knob::id);
        let forces = self.forces();
        let forces = forces.flat_map(|force| ForceKnob::ALL.map(|knob| knob.id(force)));
        own.chain(forces).collect()
    }

    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    pub const fn keyframes(&self) -> &KnobKeyframes {
        &self.keyframes
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut KnobKeyframes {
        &mut self.keyframes
    }

    pub const fn past(&self) -> &PastKeys {
        &self.past
    }

    pub fn source(&self) -> &[ClipId] {
        &self.source
    }

    pub(crate) const fn source_mut(&mut self) -> &mut Vec<ClipId> {
        &mut self.source
    }

    /// Файл, картинка которого у каждой частицы.
    pub const fn media(&self) -> Option<MediaId> {
        match self.picture {
            Some(ParticlePicture::Media(media)) => Some(media),
            _ => None,
        }
    }

    /// Нужны ли частицам другие клипы монтажа.
    pub fn leans_on_others(&self) -> bool {
        let has_clips = matches!(&self.picture, Some(ParticlePicture::Clips(_)));
        has_clips
            || [&self.source, &self.lands_on, &self.behind]
                .iter()
                .any(|clips| !clips.is_empty())
    }

    /// Правит списки чужих клипов: их режут, копируют и убирают.
    pub(crate) fn change_clips(&mut self, change: impl Fn(&mut Vec<ClipId>)) {
        for clips in [&mut self.source, &mut self.lands_on, &mut self.behind] {
            change(clips);
        }
        if let Some(ParticlePicture::Clips(pieces)) = &mut self.picture {
            change(pieces);
            if pieces.is_empty() {
                self.picture = None;
            }
        }
    }

    /// Клипы, с которыми частицы встречаются.
    pub fn met(&self, meeting: MeetingKind) -> &[ClipId] {
        match meeting {
            MeetingKind::LandsOn => &self.lands_on,
            MeetingKind::GoesBehind => &self.behind,
        }
    }

    pub(crate) const fn met_mut(&mut self, meeting: MeetingKind) -> &mut Vec<ClipId> {
        match meeting {
            MeetingKind::LandsOn => &mut self.lands_on,
            MeetingKind::GoesBehind => &mut self.behind,
        }
    }

    pub const fn picture(&self) -> Option<&ParticlePicture> {
        self.picture.as_ref()
    }

    pub(crate) const fn picture_mut(&mut self) -> &mut Option<ParticlePicture> {
        &mut self.picture
    }

    pub fn constant(&self, key: Id) -> Option<KnobValue> {
        let knob = self.knob(key)?;
        let own = self.values.get(&key).cloned();
        Some(own.unwrap_or_else(|| knob.default()))
    }

    /// Значение ручки в момент `at` от начала клипа. До начала отвечают ключи отрезанной части.
    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let (knob, own) = (self.knob(key)?, self.constant(key)?);
        let (keyframes, at) = self.past.keys_at(at).unwrap_or((&self.keyframes, at));
        Some(keyframes.settle(key, knob, &own, at))
    }

    fn settled(&self, knob: ParticleKnob, at: Time) -> KnobValue {
        let value = self.value_at(knob.id(), at);
        value.unwrap_or_else(|| knob.knob().default())
    }

    pub fn number_at(&self, knob: ParticleKnob, at: Time) -> f32 {
        self.settled(knob, at).number().unwrap_or_default()
    }

    pub fn vector_at(&self, knob: ParticleKnob, at: Time) -> MaskVector {
        match self.settled(knob, at).vector() {
            Some(&[x, y]) => MaskVector::new(x, y),
            _ => MaskVector::ZERO,
        }
    }

    pub fn colors_at(&self, at: Time) -> Option<property::Gradient> {
        match self.settled(ParticleKnob::Colors, at) {
            KnobValue::Gradient(colors) => Some(colors),
            _ => None,
        }
    }

    /// Имя выбранного значения: «snowflake» у вида частицы.
    fn choice_at(&self, knob: ParticleKnob, at: Time) -> Option<Id> {
        match self.settled(knob, at) {
            KnobValue::Choice(id) => Some(id),
            _ => None,
        }
    }

    pub fn origin_at(&self, at: Time) -> ParticleOrigin {
        let id = self.choice_at(ParticleKnob::Origin, at);
        id.map_or(ParticleOrigin::Line, ParticleOrigin::named)
    }

    pub fn shape_at(&self, at: Time) -> ParticleShape {
        let id = self.choice_at(ParticleKnob::Kind, at);
        id.map_or(ParticleShape::Soft, ParticleShape::named)
    }

    /// Достаётся ли каждой частице свой цвет градиента.
    pub fn is_mixed_at(&self, at: Time) -> bool {
        let id = self.choice_at(ParticleKnob::Coloring, at);
        id.is_some_and(|id| id.as_str() == "mixed")
    }

    /// Возвращается ли унесённое ветром с другого конца источника.
    pub fn wraps_at(&self, at: Time) -> bool {
        self.settled(ParticleKnob::Wraps, at) == KnobValue::Flag(true)
    }

    /// Остаются ли уже вылетевшие частицы в кадре, когда клип едет.
    pub fn leaves_trail(&self) -> bool {
        self.settled(ParticleKnob::Trail, Time::ZERO) == KnobValue::Flag(true)
    }

    pub fn landing_at(&self, at: Time) -> ParticleLanding {
        match self.settled(ParticleKnob::Landing, at) {
            KnobValue::Choice(id) => ParticleLanding::named(id),
            _ => ParticleLanding::Stays,
        }
    }

    /// Идёт ли хоть одна ручка своим ходом: иначе все шаги расчёта одинаковы.
    pub fn changes_over_time(&self) -> bool {
        self.keyframes.changes_over_time() || !self.past.is_empty()
    }

    /// Ручки, которые сейчас на что-то влияют.
    pub fn shown_knobs(&self, at: Time) -> Vec<&'static Knob> {
        let value_of = |knob: &Knob| {
            let value = self.value_at(knob.id(), at);
            value.unwrap_or_else(|| knob.default())
        };
        let knobs = ParticleKnob::all();
        knobs
            .iter()
            .filter(|knob| holds(knobs, knob.shown_when(), &value_of))
            .collect()
    }

    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        let Some(knob) = self.knob(key) else {
            return;
        };
        let Some(value) = knob.accepted(value) else {
            return;
        };
        if value == knob.default() {
            self.values.remove(&key);
        } else {
            self.values.insert(key, value);
        }
    }

    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        // Описание у всех сил одно, а ключи у каждой свои: дорожку называет имя ручки.
        let own = knob.clone().called(key, knob.name());
        self.keyframes.upsert_knob(&own, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let knob = self.knob(key);
        self.keyframes.change_knob(key, knob, edit)
    }

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        let moving: Vec<Id> = self.keyframes.moving().collect();
        for key in moving {
            if let Some(value) = self.value_at(key, at) {
                self.set_constant(key, &value);
            }
        }
        self.keyframes = KnobKeyframes::default();
        self.past = PastKeys::default();
    }

    /// Начало клипа ушло вправо на `cut`: отрезанные ключи уходят в прошлое, а не пропадают.
    pub(crate) fn remember(&mut self, cut: Time) {
        self.past.cut(&self.keyframes, cut);
    }

    /// Клип пошёл с другой скоростью; `moved` переводит время от его начала.
    pub(crate) fn retime_past(&mut self, moved: &dyn Fn(Time) -> Time) {
        self.past.retime(moved);
    }

    /// Начало клипа ушло влево на `grown`, и нынешние ключи уже сдвинуты. На открывшуюся часть возвращаются те, что
    /// стояли там до обрезки: кадр не должен помнить, сколько раз трогали границу.
    pub(crate) fn recall(&mut self, grown: Time) {
        self.past.give_back(&mut self.keyframes, grown);
        self.past.grow(grown);
    }
}

/// Во сколько раз размеры в этом кадре больше заводских.
pub fn frame_ratio(frame: FrameSize) -> f32 {
    frame.width().min(frame.height()) as f32 / USUAL_FRAME
}

weighs!(Simulation {
    heap: [values, keyframes, past, picture, forces],
    lists: [source, lands_on, behind],
    plain: [preset],
    shared: [],
});

impl crate::model::weight::Weight for ParticlePicture {
    fn heap(&self) -> usize {
        match self {
            Self::Media(_) => 0,
            Self::Clips(pieces) => pieces.capacity() * size_of::<ClipId>(),
        }
    }
}

#[cfg(test)]
mod tests;
