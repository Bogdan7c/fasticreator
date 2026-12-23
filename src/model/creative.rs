//! Творческие данные проекта: эффекты и переходы клипов. Титры — в [`crate::model::text`].
//!
//! Сами эффекты и переходы описаны в крейте `effect-catalog`; здесь — то, что хранит документ:
//! какой эффект назначен клипу или склейке, с какими значениями и в каком порядке.

use crate::model::effect_name::EffectName;
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::{ClipId, EffectId, IdAllocator, TransitionId};
use crate::model::keyframe::{Easing, KeyframeError, ParameterTracks, TrackEdit};
use crate::model::lut::LutSettings;
use crate::model::mask::MaskStack;
use crate::model::time::Time;
use effect_catalog::{
    Effect, EffectFiles, Id, Interpolation, Knob, KnobValue, KnobValues, Role, Settings,
};
use std::sync::Arc;

/// Что именно назначено клипу или склейке: переход — такой же эффект, только картинок у него две.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectKind {
    /// Эффект каталога.
    Catalog(Settings),
    /// Таблица цвета из файла .cube.
    Lut(LutSettings),
    /// Эффект, которого в этой программе нет: хранится со всеми настройками, но не рисуется.
    Unknown(UnknownEffect),
}

/// То, что известно об отсутствующем эффекте. Появится он сам — появятся и его ручки.
#[derive(Debug, Clone, PartialEq)]
pub struct UnknownEffect {
    pub provider_id: String,
    pub kind_id: String,
    pub values: KnobValues,
    /// Файлы, которые прочитать не удалось. `None` — проект их не хранит.
    pub copy: Option<Arc<EffectFiles>>,
}

impl From<&Arc<Effect>> for EffectKind {
    /// Эффект с заводскими значениями.
    fn from(effect: &Arc<Effect>) -> Self {
        Self::Catalog(Settings::new(Arc::clone(effect)))
    }
}

impl From<BuiltInEffect> for EffectKind {
    fn from(effect: BuiltInEffect) -> Self {
        Self::Catalog(effect.settings())
    }
}

impl EffectKind {
    /// Этот ли встроенный эффект, каких бы значений ни были его ручки.
    pub fn is(&self, effect: BuiltInEffect) -> bool {
        let settings = self.settings();
        settings.is_some_and(|settings| settings.effect().id() == effect.description().id())
    }

    /// На что действует эффект; для неизвестного ответа нет.
    pub fn target(&self) -> Option<EffectTarget> {
        self.settings().map(|settings| settings.effect().target())
    }

    /// Куда эффект кладут: на клип или на склейку. Для неизвестного ответа нет.
    pub fn role(&self) -> Option<Role> {
        self.settings().map(|settings| settings.effect().role())
    }

    /// Подпись для пользователя: таблицу цвета называем именем её файла.
    pub fn label(&self) -> &str {
        match self {
            Self::Catalog(settings) => settings.effect().name(),
            Self::Lut(settings) => settings.table().name(),
            Self::Unknown(effect) => &effect.kind_id,
        }
    }

    /// Описание эффекта и положение его ручек. У неизвестного описания нет.
    pub const fn settings(&self) -> Option<&Settings> {
        match self {
            Self::Catalog(settings) => Some(settings),
            Self::Lut(settings) => Some(settings.settings()),
            Self::Unknown(_) => None,
        }
    }

    /// Постоянное имя эффекта. `None` — это таблица цвета или имя негодное.
    pub fn catalog_id(&self) -> Option<Id> {
        match self {
            Self::Catalog(settings) => Some(settings.effect().id()),
            Self::Lut(_) => None,
            Self::Unknown(effect) => Id::new(&effect.kind_id),
        }
    }

    /// Ручки эффекта в порядке показа.
    pub fn knobs(&self) -> &[Knob] {
        self.settings()
            .map_or(&[], |settings| settings.effect().knobs())
    }

    /// Копия с другим постоянным значением ручки. `None` — такой ручки нет или значение не для
    /// неё.
    pub fn with_value(&self, key: Id, value: &KnobValue) -> Option<Self> {
        let changed = self.settings()?.with_value(key, value)?;
        match self {
            Self::Catalog(_) => Some(Self::Catalog(changed)),
            Self::Lut(settings) => Some(Self::Lut(settings.with_settings(changed))),
            Self::Unknown(_) => None,
        }
    }

    /// Копия, в которой ручки стоят как в наборе `values`. Чего в этой версии эффекта нет,
    /// пропускается.
    #[must_use]
    pub fn with_values(&self, values: &KnobValues) -> Self {
        let values = values.iter();
        values.fold(self.clone(), |kind, (key, value)| {
            kind.with_value(*key, value).unwrap_or(kind)
        })
    }

    /// Копия с заводскими значениями ручек.
    #[must_use]
    pub fn with_factory_values(&self) -> Self {
        let knobs = self.knobs().iter();
        self.with_values(&knobs.map(|knob| (knob.id(), knob.default())).collect())
    }

    /// Тот же эффект с кодом `code`. Положение ручек остаётся: то, чего в новой версии нет,
    /// хранится и вернётся вместе с прежней. `None` — у таблицы цвета своего кода нет.
    pub fn with_code(&self, code: &Arc<Effect>) -> Option<Self> {
        let values = match self {
            Self::Catalog(settings) => settings.values().clone(),
            Self::Unknown(effect) => effect.values.clone(),
            Self::Lut(_) => return None,
        };
        let settings = Settings::restored(Arc::clone(code), values);
        Some(Self::Catalog(settings))
    }

    /// Чем станет этот эффект, если вместо него выбрать `effect`. Тот же самый сохраняет ручки,
    /// другой приходит с заводскими.
    pub fn switched_to(&self, effect: &Arc<Effect>) -> Self {
        let is_same = self.catalog_id() == Some(effect.id());
        let kept = is_same.then(|| self.with_code(effect)).flatten();
        kept.unwrap_or_else(|| Self::from(effect))
    }

    /// Ручки, которые при постоянных значениях на что-то влияют, в порядке показа.
    pub fn shown_knobs(&self) -> Vec<&Knob> {
        let value_of = |knob: &Knob| {
            let value = self.settings().and_then(|it| it.value(knob.id()));
            value.cloned().unwrap_or_else(|| knob.default())
        };
        self.shown_knobs_with(&value_of)
    }

    /// То же для значений, которые отвечает `value_of`.
    fn shown_knobs_with(&self, value_of: &impl Fn(&Knob) -> KnobValue) -> Vec<&Knob> {
        let Some(settings) = self.settings() else {
            return Vec::new();
        };
        let effect = settings.effect();
        let knobs = effect.knobs().iter();
        knobs
            .filter(|knob| effect.is_shown(knob, value_of))
            .collect()
    }

    /// Тот же это эффект, пусть и с другими значениями ручек.
    pub fn is_same_effect(&self, other: &Self) -> bool {
        // Ручки таблиц цвета значат одно и то же, какая бы таблица ни стояла.
        match (self.settings(), other.settings()) {
            (Some(one), Some(other)) => one.effect().id() == other.effect().id(),
            _ => false,
        }
    }
}

/// Один эффект клипа. Ключи его ручек живут вместе с ним: переезжают при копировании,
/// вставке и разрезе и исчезают, когда эффект убирают.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectInstance {
    id: EffectId,
    kind: EffectKind,
    enabled: bool,
    /// Ключи ручек по их постоянным именам.
    keyframes: EffectKeyframes,
    /// Где эффект действует; без масок — везде.
    masks: MaskStack,
    /// Сколько эффект уже идёт к началу клипа: растёт, когда у клипа отрезают начало.
    head_start: Time,
    name: Option<EffectName>,
}

/// Ключи ручек одного эффекта.
pub type EffectKeyframes = ParameterTracks<Id, KnobValue>;

impl EffectInstance {
    pub(crate) fn new(id: EffectId, kind: EffectKind) -> Self {
        Self {
            id,
            kind,
            enabled: true,
            keyframes: EffectKeyframes::default(),
            masks: MaskStack::default(),
            head_start: Time::ZERO,
            name: None,
        }
    }

    pub(crate) const fn restored(
        id: EffectId,
        kind: EffectKind,
        enabled: bool,
        keyframes: EffectKeyframes,
        masks: MaskStack,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            keyframes,
            masks,
            head_start: Time::ZERO,
            name: None,
        }
    }

    #[must_use]
    pub(crate) fn named(mut self, name: Option<EffectName>) -> Self {
        self.name = name;
        self
    }

    /// Имя, которое дал пользователь.
    pub const fn name(&self) -> Option<&EffectName> {
        self.name.as_ref()
    }

    /// Как правка называется в списке: своим именем или именем эффекта.
    pub fn title(&self) -> &str {
        self.name
            .as_ref()
            .map_or(self.kind.label(), EffectName::as_str)
    }

    /// Начинает эффект не с нуля. Раньше нуля эффект не начинается.
    #[must_use]
    pub(crate) fn started_before(mut self, head_start: Time) -> Self {
        self.head_start = head_start.max(Time::ZERO);
        self
    }

    pub const fn head_start(&self) -> Time {
        self.head_start
    }

    /// Начало клипа ушло на `by` вперёд, а с отрицательным `by` — назад: движение эффекта
    /// остаётся на своих кадрах.
    fn follow_start(&mut self, by: Time) {
        let moved = self.head_start.ticks().saturating_add(by.ticks());
        self.head_start = Time::from_ticks(moved.max(0));
    }

    pub const fn id(&self) -> EffectId {
        self.id
    }

    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    pub const fn keyframes(&self) -> &EffectKeyframes {
        &self.keyframes
    }

    pub const fn masks(&self) -> &MaskStack {
        &self.masks
    }

    pub(crate) const fn masks_mut(&mut self) -> &mut MaskStack {
        &mut self.masks
    }

    /// Описание ручки, если она у эффекта есть.
    pub fn knob(&self, key: Id) -> Option<&Knob> {
        self.kind.settings()?.effect().knob(key)
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой ручки нет.
    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let settings = self.kind.settings()?;
        let knob = settings.effect().knob(key)?;
        let animated = self.keyframes.track(key);
        // Плавная кривая вправе проскочить цель; за предел ручки эффект не выходит.
        let shown = animated.and_then(|track| knob.accepted(&track.evaluate(at)?));
        shown.or_else(|| settings.value(key).cloned())
    }

    /// Все ручки со значениями на момент `at` от начала клипа. `None` — описания эффекта нет.
    pub fn settings_at(&self, at: Time) -> Option<Settings> {
        let settings = self.kind.settings()?;
        let animated = self.keyframes.iter().map(|(key, _)| key);
        Some(animated.fold(settings.clone(), |settings, key| {
            let value = self.value_at(key, at);
            // Дорожка могла остаться от ручки, которой в этой версии эффекта уже нет.
            let changed = value.and_then(|value| settings.with_value(key, &value));
            changed.unwrap_or(settings)
        }))
    }

    /// Ручки, которые сейчас на что-то влияют, в порядке показа.
    pub fn shown_knobs(&self, at: Time) -> Vec<&Knob> {
        self.kind.shown_knobs_with(&|knob| {
            self.value_at(knob.id(), at)
                .unwrap_or_else(|| knob.default())
        })
    }

    /// Ставит постоянное значение ручки. Неизвестная ручка ничего не меняет.
    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        if let Some(kind) = self.kind.with_value(key, value) {
            self.kind = kind;
        }
    }

    /// Ставит ручке ключ или меняет стоящий.
    pub(crate) fn upsert_key(
        &mut self,
        key: Id,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        let knob = self.knob(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        let interpolation = knob.interpolation();
        if interpolation == Interpolation::Never {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        if !value.is_finite() {
            return Err(KeyframeError::NotFiniteValue);
        }
        let value = knob
            .accepted(value)
            .ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert(key, at, value)?;
        if interpolation == Interpolation::Step {
            // Значение держится до следующего ключа, и разрез клипа новых значений не придумает.
            let easing = Easing::Hold;
            let hold = TrackEdit::Ease { at, easing };
            self.keyframes.change(key, |track| hold.apply(track))?;
        }
        Ok(())
    }

    /// Правит уже стоящие ключи ручки.
    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        let is_easing = matches!(edit, TrackEdit::Ease { .. });
        if is_easing && !self.changes_smoothly(key) {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        self.keyframes.change(key, |track| edit.apply(track))
    }

    /// Есть ли у ручки ход между ключами. Без него плавность выбирать незачем.
    pub fn changes_smoothly(&self, key: Id) -> bool {
        let knob = self.knob(key);
        knob.is_some_and(|knob| knob.interpolation() == Interpolation::Smooth)
    }
}

/// Куда переставить instance без неясного числового индекса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPlacement {
    Before(EffectId),
    Last,
}

/// Упорядоченный стек instances клипа. Порядок — это данные документа и переживает Save/Open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectStack {
    instances: Vec<EffectInstance>,
}

impl EffectStack {
    pub(crate) const EMPTY: Self = Self {
        instances: Vec::new(),
    };

    /// Эффекты, после которых звук проходит ещё и через `next`.
    pub(crate) fn followed_by(&self, next: &Self) -> Self {
        let both = self.instances.iter().chain(&next.instances);
        Self::from_instances(both.cloned().collect())
    }

    pub fn instances(&self) -> &[EffectInstance] {
        &self.instances
    }

    pub fn instance(&self, id: EffectId) -> Option<&EffectInstance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    /// Соседа, которого нет, вызывающий код уже отсеял; без него эффект встал бы последним.
    pub(crate) fn place(&mut self, id: EffectId, kind: EffectKind, placement: EffectPlacement) {
        let before = match placement {
            EffectPlacement::Before(other) => self.instances.iter().position(|it| it.id == other),
            EffectPlacement::Last => None,
        };
        let at = before.unwrap_or(self.instances.len());
        self.instances.insert(at, EffectInstance::new(id, kind));
    }

    pub(crate) fn set_enabled(&mut self, id: EffectId, enabled: bool) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.enabled == enabled {
            return Some(false);
        }
        instance.enabled = enabled;
        Some(true)
    }

    /// `None` в ответе — такой правки нет.
    pub(crate) fn rename(&mut self, id: EffectId, name: Option<EffectName>) -> Option<bool> {
        let instance = self.instance_mut(id)?;
        let is_changed = instance.name != name;
        instance.name = name;
        Some(is_changed)
    }

    pub(crate) fn replace_kind(&mut self, id: EffectId, kind: EffectKind) -> Option<bool> {
        let instance = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id)?;
        if instance.kind == kind {
            return Some(false);
        }
        // Ключи принадлежат ручкам прежнего эффекта: у другого таких ручек нет.
        if !instance.kind.is_same_effect(&kind) {
            instance.keyframes = EffectKeyframes::default();
        }
        instance.kind = kind;
        Some(true)
    }

    /// Меняет код эффекта. Ручки, ключи и маски остаются: то, чего в новой версии нет, хранится
    /// и вернётся вместе с прежней. `None` — такого эффекта в стеке нет.
    pub(crate) fn change_code(&mut self, id: EffectId, code: &Arc<Effect>) -> Option<bool> {
        let instance = self.instance_mut(id)?;
        let updated = instance.kind.with_code(code);
        let Some(updated) = updated.filter(|updated| *updated != instance.kind) else {
            return Some(false);
        };
        instance.kind = updated;
        Some(true)
    }

    pub(crate) fn remove(&mut self, id: EffectId) -> Option<EffectInstance> {
        let position = self
            .instances
            .iter()
            .position(|instance| instance.id == id)?;
        Some(self.instances.remove(position))
    }

    /// `None` — нет самой правки или соседа, `Some(false)` — она и так стоит на этом месте.
    pub(crate) fn move_to(&mut self, id: EffectId, placement: EffectPlacement) -> Option<bool> {
        let position = |id: EffectId| self.instances.iter().position(|item| item.id == id);
        let from = position(id)?;
        // Место среди остальных: сама правка на время переноса из списка уходит.
        let to = match placement {
            EffectPlacement::Before(other) => {
                let next = position(other)?;
                if from < next { next - 1 } else { next }
            }
            EffectPlacement::Last => self.instances.len() - 1,
        };
        if from == to {
            return Some(false);
        }
        let instance = self.instances.remove(from);
        self.instances.insert(to, instance);
        Some(true)
    }

    pub(crate) fn from_instances(instances: Vec<EffectInstance>) -> Self {
        Self { instances }
    }

    /// Создаёт независимую копию эффектов для вставленного клипа.
    ///
    /// ID instance-ов адресуют конкретный стек клипа. Их нельзя переносить вместе с копией,
    /// иначе команда редактирования эффекта могла бы обратиться сразу к двум разным клипам.
    pub(crate) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        Self::from_instances(
            self.instances
                .iter()
                .map(|instance| {
                    let mut copy = instance.clone();
                    copy.id = ids.effect();
                    copy.masks = instance.masks.with_fresh_ids(ids);
                    copy
                })
                .collect(),
        )
    }

    pub(crate) fn instance_mut(&mut self, id: EffectId) -> Option<&mut EffectInstance> {
        self.instances.iter_mut().find(|item| item.id == id)
    }

    pub(crate) fn mask_stacks_mut(&mut self) -> impl Iterator<Item = &mut MaskStack> {
        self.instances.iter_mut().map(|item| &mut item.masks)
    }

    /// Правит ключи каждого эффекта: клип изменил свой отрезок или длину.
    pub(crate) fn change_keyframes(&mut self, mut change: impl FnMut(&mut EffectKeyframes)) {
        for instance in &mut self.instances {
            change(&mut instance.keyframes);
        }
    }

    /// Оставляет анимацию отрезка `[start, end]`; его начало станет нулём.
    pub(crate) fn keep_animation(&mut self, start: Time, end: Time) {
        for instance in &mut self.instances {
            instance.keyframes = instance.keyframes.window(start, end);
            instance.follow_start(start);
        }
    }

    /// Клип вырос влево на `amount`: анимация остаётся на своих кадрах.
    pub(crate) fn shift_animation(&mut self, amount: Time) {
        for instance in &mut self.instances {
            instance.keyframes.shift_right(amount);
            instance.follow_start(Time::from_ticks(amount.ticks().saturating_neg()));
        }
    }

    /// Останавливает ключи на том, что видно в момент `at`. Эффект, который движется сам, идёт
    /// дальше с этого места.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        for instance in &mut self.instances {
            instance.follow_start(at);
            let shown: Vec<_> = instance
                .keyframes
                .iter()
                .filter_map(|(key, _)| Some((key, instance.value_at(key, at)?)))
                .collect();
            for (key, value) in shown {
                instance.set_constant(key, &value);
            }
            instance.keyframes = EffectKeyframes::default();
        }
    }
}

/// Где стоит переход. Место названо клипами, а не временем: монтаж вокруг может сдвинуться.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Joint {
    /// На склейке двух соседних клипов; середина перехода — ровно на ней.
    Cut { outgoing: ClipId, incoming: ClipId },
    /// В начале клипа: он появляется из пустоты.
    Entrance(ClipId),
    /// В конце клипа: он уходит в пустоту.
    Exit(ClipId),
}

impl Joint {
    pub const fn outgoing(self) -> Option<ClipId> {
        match self {
            Self::Cut { outgoing, .. } | Self::Exit(outgoing) => Some(outgoing),
            Self::Entrance(_) => None,
        }
    }

    pub const fn incoming(self) -> Option<ClipId> {
        match self {
            Self::Cut { incoming, .. } | Self::Entrance(incoming) => Some(incoming),
            Self::Exit(_) => None,
        }
    }

    /// Один или оба клипа: чужих у перехода не бывает.
    pub fn clips(self) -> impl Iterator<Item = ClipId> {
        self.outgoing().into_iter().chain(self.incoming())
    }

    /// То же место у других клипов. `None` — хотя бы одному клипу замены нет.
    pub(crate) fn moved(self, place: impl Fn(ClipId) -> Option<ClipId>) -> Option<Self> {
        Some(match self {
            Self::Cut { outgoing, incoming } => Self::Cut {
                outgoing: place(outgoing)?,
                incoming: place(incoming)?,
            },
            Self::Entrance(clip) => Self::Entrance(place(clip)?),
            Self::Exit(clip) => Self::Exit(place(clip)?),
        })
    }
}

/// Переход между клипами или на краю одного клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    id: TransitionId,
    joint: Joint,
    duration: Time,
    /// Эффект для склейки или то, что известно об отсутствующем.
    kind: EffectKind,
}

impl Transition {
    pub(crate) fn new(id: TransitionId, joint: Joint, duration: Time, kind: EffectKind) -> Self {
        Self {
            id,
            joint,
            duration,
            kind,
        }
    }

    pub const fn id(&self) -> TransitionId {
        self.id
    }

    pub const fn joint(&self) -> Joint {
        self.joint
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }

    pub const fn kind(&self) -> &EffectKind {
        &self.kind
    }

    pub(crate) fn set_joint(&mut self, joint: Joint) {
        self.joint = joint;
    }

    pub(crate) fn set_kind(&mut self, kind: EffectKind) {
        self.kind = kind;
    }

    pub(crate) fn set_duration(&mut self, duration: Time) {
        self.duration = duration;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::effects::BuiltInEffect;
    use crate::model::ids::IdAllocator;

    fn built_in(effect: BuiltInEffect) -> EffectKind {
        EffectKind::from(effect)
    }

    #[test]
    fn moving_an_effect_keeps_its_identity_and_all_other_instances() {
        let mut ids = IdAllocator::default();
        let first = ids.effect();
        let second = ids.effect();
        let third = ids.effect();
        let mut stack = EffectStack::default();
        stack.place(
            first,
            built_in(BuiltInEffect::Monochrome),
            EffectPlacement::Last,
        );
        stack.place(second, built_in(BuiltInEffect::Tint), EffectPlacement::Last);
        stack.place(
            third,
            built_in(BuiltInEffect::Vignette),
            EffectPlacement::Last,
        );

        assert_eq!(
            stack.move_to(third, EffectPlacement::Before(first)),
            Some(true)
        );
        assert_eq!(
            stack
                .instances()
                .iter()
                .map(EffectInstance::id)
                .collect::<Vec<_>>(),
            vec![third, first, second]
        );
        assert_eq!(stack.instance(second).unwrap().kind().label(), "Tint");
        // Место рядом с самим собой — то же самое место: правкой это не считается.
        for (id, placement) in [
            (first, EffectPlacement::Before(second)),
            (first, EffectPlacement::Before(first)),
            (second, EffectPlacement::Last),
        ] {
            assert_eq!(stack.move_to(id, placement), Some(false));
        }
    }
}
