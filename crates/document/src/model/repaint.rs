//! Перекраска графики снаружи: у каждого её цвета есть ручка на клипе, а содержимое остаётся каким
//! было. Поэтому две копии одного логотипа бывают разных цветов.
//!
//! Ручка зовётся по самому цвету: перекрасить можно только то, что внутри есть, и одинаковые цвета
//! меняются вместе.
use super::{
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit},
    text::TextColor,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick_each};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue, description};
use std::sync::LazyLock;

/// Цвет без непрозрачности: деталь потемнее и попрозрачнее всё равно покрашена тем же.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shade(pub [u8; 3]);

/// Начало имени ручки в файле проекта. Менять нельзя: старые перекраски потеряли бы свой цвет.
const PREFIX: &str = "paint-";

impl Shade {
    pub fn of([red, green, blue, _]: [f32; 4]) -> Self {
        Self([red, green, blue].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8))
    }

    pub fn color(self) -> [f32; 4] {
        let [red, green, blue] = self.0.map(|part| f32::from(part) / 255.0);
        [red, green, blue, 1.0]
    }

    /// Цвет, каким его пишут люди: `#ff7a3d`.
    pub fn label(self) -> String {
        let [red, green, blue] = self.0;
        format!("#{red:02x}{green:02x}{blue:02x}")
    }

    /// Имя ручки этого цвета.
    pub fn id(self) -> Option<Id> {
        Id::new(&self.label().replace('#', PREFIX))
    }

    /// `None` — это ручка не цвета.
    pub fn from_id(id: Id) -> Option<Self> {
        Self::from_digits(id.as_str().strip_prefix(PREFIX)?)
    }

    /// Цвет, написанный как `#ff7a3d`.
    pub fn from_label(text: &str) -> Option<Self> {
        Self::from_digits(text.trim().strip_prefix('#')?)
    }

    fn from_digits(digits: &str) -> Option<Self> {
        // `from_str_radix` принял бы и знак: «+12345».
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let whole = u32::from_str_radix(digits, 16).ok();
        let [_, parts @ ..] = whole.filter(|_| digits.len() == 6)?.to_be_bytes();
        Some(Self(parts))
    }

    /// Ручка этого цвета под именем `name` с подсказкой `about`. Заводской у неё сам цвет.
    pub fn knob(self, name: &str, about: &str) -> Option<Knob> {
        let id = self.id()?;
        // Имена даёт сам редактор, кавычек в них не бывает.
        let text = format!(
            "[[knob]]\nid = \"{id}\"\nname = \"{name}\"\nabout = \"{about}\"\ntype = \"color\"\nspace = \"screen\"\n\
             opacity = true\ndefault = \"{color}\"\n",
            id = id.as_str(),
            color = self.label(),
        );
        let read = description::read_list(&text);
        read.ok()?.into_iter().next()
    }
}

impl From<TextColor> for Shade {
    fn from(color: TextColor) -> Self {
        Self([color.red(), color.green(), color.blue()])
    }
}

/// Ручка цвета вообще: пределы и ход между ключами у всех одни.
#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static ANY: LazyLock<Knob> = LazyLock::new(|| {
    let knob = Shade([255; 3]).knob("Color", "A color of the graphic");
    knob.unwrap_or_else(|| panic!("описание ручки цвета не читается"))
});

/// Новые цвета одного клипа вместе с их ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Repaint {
    values: KnobValues,
    keyframes: KnobKeyframes,
}

essence::essence! {
    struct Repaint { values, keyframes }
}

impl Inherit for Repaint {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        Self {
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
        }
    }
}

impl Repaint {
    /// Перекраска из файла. Чужие имена и значения не остаются.
    pub fn restored(saved: KnobValues, mut keyframes: KnobKeyframes) -> Self {
        let mut fresh = Self::default();
        for (key, value) in &saved {
            fresh.set_constant(*key, value);
        }
        keyframes.retain(|key| Shade::from_id(key).is_some());
        fresh.keyframes = keyframes;
        fresh
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.keyframes == KnobKeyframes::default()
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

    /// Описание ручки: пределы и ход. `None` — это ручка не цвета.
    pub fn knob(key: Id) -> Option<&'static Knob> {
        Shade::from_id(key).map(|_| &*ANY)
    }

    pub fn constant(&self, key: Id) -> Option<KnobValue> {
        let shade = Shade::from_id(key)?;
        let own = self.values.get(&key).cloned();
        Some(own.unwrap_or_else(|| KnobValue::Color(shade.color())))
    }

    /// Цвет на экране в момент `at` от начала клипа. Нетронутый остаётся каким был.
    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let own = self.constant(key)?;
        Some(self.keyframes.settle(key, &ANY, &own, at))
    }

    /// Все замены в момент `at`: какой цвет и на что.
    pub fn changes_at(&self, at: Time) -> Vec<(Shade, [f32; 4])> {
        let moving = self.keyframes.moving();
        let mut keys: Vec<Id> = self.values.keys().copied().chain(moving).collect();
        keys.sort_unstable();
        keys.dedup();
        let changes = keys.into_iter().filter_map(|key| {
            let KnobValue::Color(color) = self.value_at(key, at)? else {
                return None;
            };
            Some((Shade::from_id(key)?, color))
        });
        changes.collect()
    }

    pub(crate) fn set_constant(&mut self, key: Id, value: &KnobValue) {
        let Some(shade) = Shade::from_id(key) else {
            return;
        };
        let Some(value) = ANY.accepted(value) else {
            return;
        };
        // Прежний цвет — это отсутствие перекраски, а не ещё одна.
        if value == KnobValue::Color(shade.color()) {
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
        let shade = Shade::from_id(key).ok_or(KeyframeError::ParameterNotAnimated)?;
        let knob = shade
            .knob(ANY.name(), ANY.about())
            .ok_or(KeyframeError::ParameterNotAnimated)?;
        self.keyframes.upsert_knob(&knob, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        self.keyframes.change_knob(key, Self::knob(key), edit)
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
    }
}

weighs!(Repaint {
    heap: [values, keyframes],
    lists: [],
    plain: [],
    shared: [],
});

#[cfg(test)]
mod tests {
    use super::*;

    const ORANGE: Shade = Shade([255, 122, 61]);

    #[test]
    fn a_shade_and_its_name_are_one_thing() {
        let id = ORANGE.id().unwrap();
        assert_eq!(id.as_str(), "paint-ff7a3d");
        assert_eq!(Shade::from_id(id), Some(ORANGE));
        assert_eq!(Shade::of(ORANGE.color()), ORANGE);
        for wrong in ["paint-ff7a3", "paint-zz0000", "fill"] {
            assert_eq!(Shade::from_id(Id::new(wrong).unwrap()), None, "{wrong}");
        }
    }

    /// Вернули прежний цвет — перекраски больше нет, и в файл писать нечего.
    #[test]
    fn the_original_color_is_no_repaint() {
        let (mut repaint, key) = (Repaint::default(), ORANGE.id().unwrap());
        let blue = KnobValue::Color([0.0, 0.0, 1.0, 1.0]);
        repaint.set_constant(key, &blue);
        assert_eq!(
            repaint.changes_at(Time::ZERO),
            [(ORANGE, [0.0, 0.0, 1.0, 1.0])]
        );
        repaint.set_constant(key, &KnobValue::Color(ORANGE.color()));
        assert!(repaint.is_empty() && repaint.changes_at(Time::ZERO).is_empty());
        repaint.set_constant(key, &KnobValue::Number(3.0));
        assert!(repaint.is_empty(), "число цветом не станет");
    }
}
