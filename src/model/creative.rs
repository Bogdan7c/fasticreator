//! Творческие данные проекта: эффекты и переходы клипов. Титры — в [`crate::model::text`].
//!
//! Набор встроенных эффектов и переходов описан в [`crate::model::effects`]; здесь — то, что
//! хранит документ: какой эффект назначен клипу, с какими значениями и в каком порядке.

use crate::model::effects::{BuiltInTransition, EffectParameter, EffectSettings, EffectTarget};
use crate::model::ids::{ClipId, EffectId, IdAllocator, TransitionId};
use crate::model::keyframe::ParameterTracks;
use crate::model::lut::LutSettings;
use crate::model::mask::MaskStack;
use crate::model::time::Time;
use std::borrow::Cow;

/// Что именно назначено клипу.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectKind {
    BuiltIn(EffectSettings),
    /// Таблица цвета из файла .cube.
    Lut(LutSettings),
    /// Эффект из чужого или более нового файла: хранится, но не рисуется.
    Unknown {
        provider_id: String,
        kind_id: String,
    },
}

impl EffectKind {
    /// На что действует эффект; для неизвестного ответа нет.
    pub const fn target(&self) -> Option<EffectTarget> {
        match self {
            Self::BuiltIn(settings) => Some(settings.effect().target()),
            Self::Lut(_) => Some(EffectTarget::Picture),
            Self::Unknown { .. } => None,
        }
    }

    /// Подпись для пользователя: таблицу цвета называем именем её файла.
    pub fn label(&self) -> Cow<'_, str> {
        match self {
            Self::BuiltIn(settings) => settings.effect().label().into(),
            Self::Lut(settings) => settings.table().name().into(),
            Self::Unknown { kind_id, .. } => kind_id.as_str().into(),
        }
    }

    /// Ручки эффекта; у неизвестного их нет.
    pub fn parameters(&self) -> &'static [EffectParameter] {
        match self {
            Self::BuiltIn(settings) => settings.effect().parameters(),
            Self::Lut(_) => LutSettings::parameters(),
            Self::Unknown { .. } => &[],
        }
    }

    /// Постоянное значение ручки `parameter`, полученной из [`Self::parameters`].
    fn constant(&self, parameter: &EffectParameter) -> Option<i32> {
        match self {
            Self::BuiltIn(settings) => Some(settings.value(parameter.key)),
            // Ручка у таблицы одна — сила.
            Self::Lut(settings) => Some(settings.strength()),
            Self::Unknown { .. } => None,
        }
    }

    /// Копия с другим постоянным значением ручки. `None` — такой ручки нет.
    pub fn with_value(&self, key: &str, value: i32) -> Option<Self> {
        let mut parameters = self.parameters().iter();
        parameters.find(|parameter| parameter.key == key)?;
        match self {
            Self::BuiltIn(settings) => Some(Self::BuiltIn(settings.with_value(key, value))),
            Self::Lut(settings) => Some(Self::Lut(settings.with_strength(value))),
            Self::Unknown { .. } => None,
        }
    }

    /// Тот же это эффект, пусть и с другими значениями ручек.
    fn is_same_effect(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::BuiltIn(one), Self::BuiltIn(other)) => one.effect() == other.effect(),
            // Сила значит одно и то же у любой таблицы.
            (Self::Lut(_), Self::Lut(_)) => true,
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
    /// Ключи ручек по ключу каталога.
    keyframes: EffectKeyframes,
    /// Где эффект действует; без масок — везде.
    masks: MaskStack,
}

/// Ключи ручек одного эффекта.
pub type EffectKeyframes = ParameterTracks<&'static str>;

impl EffectInstance {
    pub(crate) fn new(id: EffectId, kind: EffectKind) -> Self {
        Self {
            id,
            kind,
            enabled: true,
            keyframes: EffectKeyframes::default(),
            masks: MaskStack::default(),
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
        }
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

    pub(crate) const fn keyframes_mut(&mut self) -> &mut EffectKeyframes {
        &mut self.keyframes
    }

    pub const fn masks(&self) -> &MaskStack {
        &self.masks
    }

    pub(crate) const fn masks_mut(&mut self) -> &mut MaskStack {
        &mut self.masks
    }

    /// Описание ручки, если она у эффекта есть.
    pub fn parameter(&self, key: &str) -> Option<&'static EffectParameter> {
        let mut parameters = self.kind.parameters().iter();
        parameters.find(|parameter| parameter.key == key)
    }

    /// Значение ручки в момент `at` от начала клипа. `None` — такой ручки нет.
    pub fn value_at(&self, key: &str, at: Time) -> Option<f32> {
        let parameter = self.parameter(key)?;
        let constant = self.kind.constant(parameter)?;
        let animated = self.keyframes.track(parameter.key);
        let value = animated.and_then(|track| track.evaluate(at));
        // Плавная кривая вправе проскочить цель; за предел ручки эффект не выходит.
        let (min, max) = (parameter.min as f32, parameter.max as f32);
        Some(value.map_or_else(|| constant as f32, |value| value.clamp(min, max)))
    }

    /// Ставит постоянное значение ручки. Неизвестная ручка ничего не меняет.
    pub(crate) fn set_constant(&mut self, key: &str, value: f32) {
        if let Some(kind) = self.kind.with_value(key, value.round() as i32) {
            self.kind = kind;
        }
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

    pub(crate) fn add(&mut self, id: EffectId, kind: EffectKind) {
        self.instances.push(EffectInstance::new(id, kind));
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

    pub(crate) fn remove(&mut self, id: EffectId) -> Option<EffectInstance> {
        let position = self
            .instances
            .iter()
            .position(|instance| instance.id == id)?;
        Some(self.instances.remove(position))
    }

    pub(crate) fn move_to(&mut self, id: EffectId, placement: EffectPlacement) -> Option<bool> {
        let from = self
            .instances
            .iter()
            .position(|instance| instance.id == id)?;
        let (mut to, moves_to_last) = match placement {
            EffectPlacement::Before(other) => (
                self.instances.iter().position(|item| item.id == other)?,
                false,
            ),
            EffectPlacement::Last => (self.instances.len().saturating_sub(1), true),
        };
        if from == to {
            return Some(false);
        }
        let instance = self.instances.remove(from);
        if from < to && !moves_to_last {
            to = to.saturating_sub(1);
        }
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

    /// Останавливает анимацию на том, что видно в момент `at`.
    pub(crate) fn freeze_at(&mut self, at: Time) {
        for instance in &mut self.instances {
            let shown: Vec<_> = instance
                .keyframes
                .iter()
                .filter_map(|(key, _)| Some((key, instance.value_at(key, at)?)))
                .collect();
            for (key, value) in shown {
                instance.set_constant(key, value);
            }
            instance.keyframes = EffectKeyframes::default();
        }
    }
}

/// Вид перехода.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionKind {
    BuiltIn(BuiltInTransition),
    /// Переход из чужого или более нового файла: хранится, но показывается как склейка.
    Unknown {
        provider_id: String,
        kind_id: String,
    },
}

impl TransitionKind {
    pub fn label(&self) -> &str {
        match self {
            Self::BuiltIn(transition) => transition.label(),
            Self::Unknown { kind_id, .. } => kind_id,
        }
    }
}

/// Переход привязан к конкретной границе двух клипов, а не к неустойчивому месту на дорожке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    id: TransitionId,
    outgoing: ClipId,
    incoming: ClipId,
    duration: Time,
    kind: TransitionKind,
}

impl Transition {
    pub(crate) const fn new(
        id: TransitionId,
        outgoing: ClipId,
        incoming: ClipId,
        duration: Time,
        kind: TransitionKind,
    ) -> Self {
        Self {
            id,
            outgoing,
            incoming,
            duration,
            kind,
        }
    }

    pub const fn id(&self) -> TransitionId {
        self.id
    }

    pub const fn outgoing(&self) -> ClipId {
        self.outgoing
    }

    pub const fn incoming(&self) -> ClipId {
        self.incoming
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }

    pub const fn kind(&self) -> &TransitionKind {
        &self.kind
    }

    pub(crate) fn set_outgoing(&mut self, clip: ClipId) {
        self.outgoing = clip;
    }

    pub(crate) fn set_kind(&mut self, kind: TransitionKind) {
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
        EffectKind::BuiltIn(EffectSettings::new(effect))
    }

    #[test]
    fn moving_an_effect_keeps_its_identity_and_all_other_instances() {
        let mut ids = IdAllocator::default();
        let first = ids.effect();
        let second = ids.effect();
        let third = ids.effect();
        let mut stack = EffectStack::default();
        stack.add(first, built_in(BuiltInEffect::Monochrome));
        stack.add(second, built_in(BuiltInEffect::Tint));
        stack.add(third, built_in(BuiltInEffect::Vignette));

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
    }
}
