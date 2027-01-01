//! Описание настройки рядом с самим полем: что она значит, каким бывает значение, где её ручка и кому она видна.
//!
//! Раздел настроек пишут внутри [`described!`](crate::preferences::described!): поле без `#[setting(…)]` не собирается, поэтому новая
//! настройка не появится ни без слов, ни без решения, кому она видна. Слова берут из комментария к полю, вид значения — из его
//! типа ([`Kind`]), пределы — из тех же постоянных, которыми раздел прижимает нелепые числа.
use super::{
    SettingsPage,
    kind::{Kind, fits},
    tree::{at, put, settings_of, shortest, tree_of},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::ops::RangeInclusive;

/// Кому настройка видна. Пятого не дано, а сомнение решают в пользу более закрытого.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Выбор человека. Чужая программа читает его с правом `read_settings`, меняет — с правом `change_settings`.
    Choice,
    /// То же, но в значении путь к файлу или папке. Без права на это место не показывают и не меняют.
    Place(PlaceUse),
    /// Только владелец, в своём окне. Наружу не отдают ни значения, ни изменения.
    OwnerOnly(Why),
    /// Память окна: каким его оставили. Наружу о ней не говорят вовсе.
    Window,
}

/// Что программа делает с местом, на которое указывает настройка: такое же право нужно и тому, кто его меняет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceUse {
    Reads,
    Writes,
}

/// Почему настройка закрыта ото всех, кроме владельца.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Пускает чужие программы или даёт им больше.
    OpensAccess,
    /// Решает, что программа сама запишет на диск или сотрёт с него.
    WritesToDisk,
    /// Записывает, что человек делал.
    KeepsWatch,
    /// Рядом с выбором человек обязан прочитать предупреждение: с этой моделью на результате нельзя зарабатывать.
    NeedsWarning,
}

/// Когда новое значение начинает действовать.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Applies {
    #[default]
    AtOnce,
    AfterRestart,
}

/// Пределы числа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub least: f64,
    pub most: f64,
}

macro_rules! limits_of {
    ($($number:ty),*) => {$(
        impl From<RangeInclusive<$number>> for Limits {
            fn from(range: RangeInclusive<$number>) -> Self {
                Self { least: *range.start() as f64, most: *range.end() as f64 }
            }
        }
    )*};
}
limits_of!(u8, u32, u64, usize);

/// Предел 0.1 — это 0.1, а не ближайшее к нему число одинарной точности: иначе самой границы, названной человеком, не приняли бы.
impl From<RangeInclusive<f32>> for Limits {
    fn from(range: RangeInclusive<f32>) -> Self {
        let declared = |edge: f32| shortest(edge.into()).unwrap_or_else(|| edge.into());
        Self {
            least: declared(*range.start()),
            most: declared(*range.end()),
        }
    }
}

impl Limits {
    pub fn hold(self, number: f64) -> f64 {
        number.clamp(self.least, self.most)
    }

    pub fn contain(self, number: f64) -> bool {
        (self.least..=self.most).contains(&number)
    }
}

/// Всё, что о поле говорит `#[setting(…)]`.
#[derive(Debug, Clone)]
pub struct How {
    pub audience: Audience,
    pub limits: Option<Limits>,
    pub applies: Applies,
    /// Меняет то, как и сколько программа считает (скорость, память, запас), но не то, что получится в готовом ролике. Чужой
    /// программе мало права менять настройки: нужно ещё инженерное. У раздела это слово о всех его настройках.
    pub is_engineering: bool,
    /// На какой странице ручка. `None` — своей ручки нет: правят в файле.
    pub page: Option<SettingsPage>,
    /// Как настройку зовут снаружи, если не по месту в файле.
    pub outer_name: Option<&'static str>,
    /// Слова, из которых выбирают, когда тип их сам не называет.
    pub words: Option<Vec<&'static str>>,
    /// Описание раздела: само поле — таблица в файле.
    pub inside: Option<Vec<Field>>,
}

impl How {
    fn open_to(audience: Audience) -> Self {
        Self {
            audience,
            limits: None,
            applies: Applies::default(),
            is_engineering: false,
            page: None,
            outer_name: None,
            words: None,
            inside: None,
        }
    }

    pub fn within(self, limits: impl Into<Limits>) -> Self {
        Self {
            limits: Some(limits.into()),
            ..self
        }
    }

    pub fn after_restart(self) -> Self {
        Self {
            applies: Applies::AfterRestart,
            ..self
        }
    }

    /// Настройка хода вычислений: см. [`is_engineering`](Self::is_engineering).
    pub fn engineering(self) -> Self {
        Self {
            is_engineering: true,
            ..self
        }
    }

    pub fn on(self, page: SettingsPage) -> Self {
        Self {
            page: Some(page),
            ..self
        }
    }

    pub fn named(self, name: &'static str) -> Self {
        Self {
            outer_name: Some(name),
            ..self
        }
    }

    /// Пределы раздела знает не он сам, а тот, кому числа достанутся: `rein` прижимает к ним любые. Самые большие и самые малые
    /// числа, пропущенные через `rein`, пределами и становятся.
    pub fn reined_by<T: Described>(mut self, rein: fn(T) -> T) -> Self {
        let edge = |extreme: fn(&Kind) -> Option<Value>| {
            let mut tree = tree_of(&T::default());
            for field in T::fields() {
                if let Some(number) = extreme(&field.kind()) {
                    put(&mut tree, &[field.name], number);
                }
            }
            settings_of(&tree).map(|settings| tree_of(&rein(settings)))
        };
        let (Some(least), Some(most)) = (edge(least_of), edge(most_of)) else {
            return self;
        };
        for field in self.inside.iter_mut().flatten() {
            let number = |edge| at(edge, &[field.name]).and_then(Value::as_f64);
            if let (Some(least), Some(most)) = (number(&least), number(&most)) {
                field.how.limits = Some(Limits { least, most });
            }
        }
        self
    }

    pub fn one_of(self, words: impl IntoIterator<Item = &'static str>) -> Self {
        Self {
            words: Some(words.into_iter().collect()),
            ..self
        }
    }
}

/// Заведомо меньше любого предела.
fn least_of(kind: &Kind) -> Option<Value> {
    match kind {
        Kind::Whole { .. } => Some(0.into()),
        Kind::Number => Some((-1e9).into()),
        _ => None,
    }
}

/// Заведомо больше любого предела.
fn most_of(kind: &Kind) -> Option<Value> {
    match kind {
        Kind::Whole { .. } => Some(u32::MAX.into()),
        Kind::Number => Some(1e9.into()),
        _ => None,
    }
}

/// Выбор человека.
pub fn choice() -> How {
    How::open_to(Audience::Choice)
}

/// Путь к файлу или папке.
pub fn place(used: PlaceUse) -> How {
    How::open_to(Audience::Place(used))
}

/// Закрыто ото всех, кроме владельца. Полю-разделу описывать свои поля после этого незачем: закрыт он целиком.
pub fn owner_only(why: Why) -> How {
    How::open_to(Audience::OwnerOnly(why))
}

/// Память окна.
pub fn window() -> How {
    How::open_to(Audience::Window)
}

/// Раздел со своим описанием. Видно ли поле и где его ручка, говорит оно само.
pub fn section<T: Described>() -> How {
    How {
        inside: Some(T::fields()),
        ..How::open_to(Audience::Choice)
    }
}

/// Одно поле раздела.
#[derive(Debug, Clone)]
pub struct Field {
    /// Имя ключа в файле.
    pub name: &'static str,
    /// Что это значит: комментарий к полю одной строкой.
    pub told: String,
    pub how: How,
    kind: fn() -> Kind,
    fits: fn(&Value) -> bool,
}

impl Field {
    pub fn new<T: DeserializeOwned>(name: &'static str, told: &str, how: How) -> Self {
        Self {
            name,
            told: told.split_whitespace().collect::<Vec<_>>().join(" "),
            how,
            kind: Kind::of::<T>,
            fits: fits::<T>,
        }
    }

    pub fn kind(&self) -> Kind {
        (self.kind)()
    }

    /// Того ли вида значение. О пределах здесь не спрашивают.
    pub fn accepts(&self, value: &Value) -> bool {
        (self.fits)(value)
    }
}

/// Настройки, которые рассказывают о каждом своём поле.
pub trait Described: Serialize + DeserializeOwned + Default {
    fn fields() -> Vec<Field>;
}

/// Объявляет раздел настроек вместе с описанием каждого поля.
macro_rules! described {
    (
        $(#[$about:meta])*
        $sight:vis struct $name:ident {$(
            $(#[doc = $told:literal])*
            #[setting($($how:tt)+)]
            $(#[$more:meta])*
            $field_sight:vis $field:ident: $kind:ty
        ),* $(,)?}
    ) => {
        $(#[$about])*
        $sight struct $name {$(
            $(#[doc = $told])*
            $(#[$more])*
            $field_sight $field: $kind,
        )*}

        impl $crate::preferences::described::Described for $name {
            fn fields() -> Vec<$crate::preferences::described::Field> {
                #[allow(unused_imports, reason = "разделу нужны не все виды описаний")]
                use $crate::preferences::{
                    SettingsPage,
                    described::{Field, PlaceUse, Why, choice, owner_only, place, section, window},
                };
                vec![$(Field::new::<$kind>(
                    stringify!($field),
                    concat!($($told, " "),*),
                    $($how)+,
                )),*]
            }
        }
    };
}
pub(crate) use described;

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    described! {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        struct Oven {
            /// Сколько градусов.
            /// Больше не выдержит.
            #[setting(choice().within(Self::DEGREES).on(SettingsPage::General))]
            degrees: u32,
            /// Куда складывать пироги.
            #[setting(place(PlaceUse::Writes).after_restart())]
            shelf: Option<std::path::PathBuf>,
            /// Кто может войти на кухню.
            #[setting(owner_only(Why::OpensAccess))]
            guests: Vec<String>,
        }
    }

    impl Oven {
        const DEGREES: RangeInclusive<u32> = 50..=250;
    }

    impl Default for Oven {
        fn default() -> Self {
            Self {
                degrees: 180,
                shelf: None,
                guests: Vec::new(),
            }
        }
    }

    #[test]
    fn a_field_carries_its_words_limits_and_audience() {
        let [degrees, shelf, guests] = &Oven::fields()[..] else {
            panic!("полей три");
        };
        assert_eq!(degrees.told, "Сколько градусов. Больше не выдержит.");
        assert_eq!(degrees.how.limits.unwrap().hold(900.0), 250.0);
        assert_eq!(degrees.how.page, Some(SettingsPage::General));
        assert!(degrees.accepts(&20.into()) && !degrees.accepts(&"hot".into()));
        assert_eq!(shelf.how.audience, Audience::Place(PlaceUse::Writes));
        assert_eq!(shelf.how.applies, Applies::AfterRestart);
        assert_eq!(shelf.how.page, None);
        let closed = Audience::OwnerOnly(Why::OpensAccess);
        assert_eq!(guests.how.audience, closed);
    }

    #[test]
    fn limits_known_to_another_are_learned_from_it() {
        let rein = |oven: Oven| Oven {
            degrees: oven.degrees.clamp(90, 110),
            ..oven
        };
        let learned = section::<Oven>().reined_by(rein).inside.unwrap();
        let limits = |place: usize| learned[place].how.limits;
        assert_eq!(limits(0), Some((90_u32..=110).into()));
        assert_eq!(limits(1), None, "у папки пределов нет");
    }
}
