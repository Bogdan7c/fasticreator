//! Эффект вместе с положением его ручек.
use crate::{
    Count, Effect, MachineStep, Pass,
    effect::{MIX, PACE},
};
use property::{Id, Knob, KnobKind, KnobValue, Visibility};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Значения ручек по их постоянным именам.
pub type KnobValues = BTreeMap<Id, KnobValue>;

/// Эффект с текущими значениями ручек. Копия дешёвая: описание общее.
#[derive(Debug, Clone)]
pub struct Settings {
    effect: Arc<Effect>,
    /// По значению на каждую ручку и всё, что осталось от ручек, которых в этой версии эффекта
    /// нет: вернётся прежняя версия — вернутся и они.
    values: KnobValues,
}

essence::essence! {
    struct Settings { effect, values }
}

impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        let same_effect = Arc::ptr_eq(&self.effect, &other.effect) || self.effect == other.effect;
        same_effect && self.values == other.values
    }
}

impl Settings {
    /// Эффект с заводскими значениями.
    pub fn new(effect: Arc<Effect>) -> Self {
        Self::restored(effect, KnobValues::new())
    }

    /// Значения из файла. Ручка без значения или со значением не своего вида получает заводское.
    pub fn restored(effect: Arc<Effect>, saved: KnobValues) -> Self {
        let mut values = saved;
        for knob in effect.knobs() {
            let value = values
                .get(&knob.id())
                .and_then(|value| knob.accepted(value));
            values.insert(knob.id(), value.unwrap_or_else(|| knob.default()));
        }
        Self { effect, values }
    }

    pub const fn effect(&self) -> &Arc<Effect> {
        &self.effect
    }

    /// Все хранимые значения, в том числе оставшиеся от исчезнувших ручек.
    pub const fn values(&self) -> &KnobValues {
        &self.values
    }

    /// `None` — такой ручки у эффекта нет.
    pub fn value(&self, id: Id) -> Option<&KnobValue> {
        self.effect.knob(id)?;
        self.values.get(&id)
    }

    /// Рисуется ли проход при нынешних значениях.
    pub fn runs(&self, pass: &Pass) -> bool {
        self.holds(&pass.runs_when)
    }

    /// Работает ли шаг расчёта при нынешних значениях.
    pub fn steps(&self, step: &MachineStep) -> bool {
        self.holds(step.runs_when())
    }

    /// Сколько это при нынешних значениях. Нелепое значение ручки прижимается к пределам описания.
    pub fn count(&self, count: Count) -> u32 {
        match count {
            Count::Fixed(count) => count,
            Count::Knob { knob, most } => {
                let value = self.value(knob).and_then(KnobValue::number);
                // Дробь за пределами `u32` приводится к его краю.
                (value.unwrap_or(1.0).round() as u32).clamp(1, most)
            }
        }
    }

    fn holds(&self, conditions: &[Visibility]) -> bool {
        let value_of = |knob: &Knob| {
            let value = self.values.get(&knob.id()).cloned();
            value.unwrap_or_else(|| knob.default())
        };
        self.effect.holds(conditions, &value_of)
    }

    /// Где переход находится, когда прошла доля `passed` его времени: у него есть свой темп.
    pub fn progress(&self, passed: f32) -> f32 {
        let mut knobs = self.effect.knobs().iter();
        let pace = knobs.find(|knob| knob.id().as_str() == PACE);
        match pace.and_then(|knob| self.value(knob.id())) {
            Some(KnobValue::Curve(curve)) => curve.value_at(passed),
            _ => passed,
        }
    }

    /// Те же ручки на доле пути `progress`: одни держатся, другие нарастают к середине перехода.
    #[must_use]
    pub fn on_the_way(&self, progress: f32) -> Self {
        let mut now = self.clone();
        for knob in self.effect.knobs() {
            let KnobKind::Number(number) = knob.kind() else {
                continue;
            };
            if let Some(KnobValue::Number(value)) = now.values.get_mut(&knob.id()) {
                *value *= number.course().share(progress);
            }
        }
        now
    }

    /// Какая доля эффекта видна поверх картинки до него: от 0 до 1.
    pub fn mix(&self) -> f32 {
        let mut knobs = self.effect.knobs().iter();
        let knob = knobs.find(|knob| knob.id().as_str() == MIX);
        let percent = knob.and_then(|knob| self.value(knob.id())?.number());
        percent.map_or(1.0, |percent| percent / 100.0)
    }

    /// Копия с одной изменённой ручкой. `None` — ручки нет или значение ей не подходит.
    #[must_use]
    pub fn with_value(&self, id: Id, value: &KnobValue) -> Option<Self> {
        let value = self.effect.knob(id)?.accepted(value)?;
        let mut changed = self.clone();
        changed.values.insert(id, value);
        Some(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::built_in;

    fn id(name: &str) -> Id {
        Id::new(name).unwrap()
    }

    fn compressor() -> Arc<Effect> {
        Arc::clone(built_in::effect(id("compressor")).unwrap())
    }

    #[test]
    fn values_stay_within_limits_and_survive_partial_files() {
        let (threshold, ratio) = (id("threshold"), id("ratio"));
        let factory = Settings::new(compressor());
        assert_eq!(factory.value(ratio), Some(&4.0.into()));
        let loud = factory.with_value(ratio, &900.0.into()).unwrap();
        assert_eq!(loud.value(ratio), Some(&20.0.into()));
        assert_ne!(loud, factory);
        assert_eq!(factory.with_value(ratio, &KnobValue::Flag(true)), None);
        assert_eq!(factory.with_value(id("magic"), &1.0.into()), None);

        let saved =
            KnobValues::from([(threshold, (-500.0).into()), (ratio, KnobValue::Flag(true))]);
        let restored = Settings::restored(compressor(), saved);
        assert_eq!(restored.value(threshold), Some(&(-60.0).into()));
        assert_eq!(
            restored.value(ratio),
            Some(&4.0.into()),
            "чужой вид значения"
        );
    }

    /// Проект побывал в версии эффекта без этой ручки: значение дожидается её возвращения.
    #[test]
    fn a_value_of_a_vanished_knob_is_kept_aside() {
        let magic = id("magic");
        let saved = KnobValues::from([(magic, 7.0.into())]);
        let settings = Settings::restored(compressor(), saved);
        assert_eq!(settings.value(magic), None);
        let changed = settings.with_value(id("ratio"), &2.0.into()).unwrap();
        assert_eq!(changed.values().get(&magic), Some(&7.0.into()));
    }
}
