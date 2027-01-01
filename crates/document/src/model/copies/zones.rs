//! Зоны: круги и прямоугольники на картинке, внутри которых копии стоят иначе.
use super::Copies;
use crate::model::{mask::MaskVector, time::Time};
use property::{Id, Knob, KnobValue, description, holds};
use std::sync::LazyLock;

/// Больше зон видеокарта за раз не считает: каждая копия спрашивает каждую. Это предел работы, а не вкуса.
pub const MOST_ZONES: usize = 16;

/// Начало имени ручки в файле проекта. Менять нельзя: старые ключи потеряли бы свою зону.
const PREFIX: &str = "zone-";

/// Номер зоны: по нему её зовут ключи и команды. Человек видит подпись ([`Copies::zone_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ZoneNumber(u64);

essence::essence! { struct ZoneNumber(own) }

impl ZoneNumber {
    /// `None` — номеров с нуля не бывает.
    pub fn new(number: u64) -> Option<Self> {
        (number > 0).then_some(Self(number))
    }

    /// Номер от счётчика проекта: нуля он не выдаёт.
    pub(in crate::model) const fn issued(number: u64) -> Self {
        Self(number)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Чем управляет ручка зоны. Порядок тот же, что в `zones.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneKnob {
    Shape,
    Place,
    Radius,
    Sides,
    Soft,
    Outside,
    Size,
    Turn,
    Shift,
    Opacity,
    Recolor,
    Color,
}

#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("zones.toml"))
        .unwrap_or_else(|error| panic!("описание зон не читается: {error}"))
});

impl ZoneKnob {
    pub const ALL: [Self; 12] = [
        Self::Shape,
        Self::Place,
        Self::Radius,
        Self::Sides,
        Self::Soft,
        Self::Outside,
        Self::Size,
        Self::Turn,
        Self::Shift,
        Self::Opacity,
        Self::Recolor,
        Self::Color,
    ];

    pub fn knob(self) -> &'static Knob {
        &KNOBS[self as usize]
    }

    /// Имя ручки у зоны с таким номером.
    #[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
    pub fn id(self, zone: ZoneNumber) -> Id {
        let name = format!("{PREFIX}{}-{}", zone.0, self.knob().id().as_str());
        Id::new(&name).unwrap_or_else(|| panic!("имя ручки зоны «{name}» не годится"))
    }

    /// `None` — это ручка не зоны.
    pub fn from_id(id: Id) -> Option<(ZoneNumber, Self)> {
        let (number, part) = id.as_str().strip_prefix(PREFIX)?.split_once('-')?;
        let zone = ZoneNumber::new(number.parse().ok()?)?;
        let mut knobs = Self::ALL.into_iter();
        let knob = knobs.find(|knob| knob.knob().id().as_str() == part)?;
        // `zone-03-size` — чужая запись того же номера: двух имён у ручки быть не должно.
        (knob.id(zone) == id).then_some((zone, knob))
    }
}

/// Очертания зоны.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoneShape {
    Circle { radius: f32 },
    Box { sides: MaskVector },
}

/// Зона в какой-то момент, в точках клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub number: ZoneNumber,
    pub shape: ZoneShape,
    pub place: MaskVector,
    /// Доля зоны, которая затухает к краю.
    pub soft: f32,
    pub is_outside: bool,
    /// Доля прежнего размера.
    pub size: f32,
    pub turn_degrees: f32,
    pub shift: MaskVector,
    pub opacity: f32,
    pub color: Option<[f32; 4]>,
}

impl Zone {
    /// Половины сторон: у круга обе равны радиусу.
    pub fn reach(&self) -> MaskVector {
        match self.shape {
            ZoneShape::Circle { radius } => MaskVector::new(radius, radius),
            ZoneShape::Box { sides } => sides.times(0.5),
        }
    }
}

impl Copies {
    pub fn zones(&self) -> impl Iterator<Item = ZoneNumber> {
        self.zones.numbers()
    }

    /// Число, под которым зону видит человек.
    pub fn zone_label(&self, zone: ZoneNumber) -> u64 {
        self.zones.label_of(zone).unwrap_or(zone.value())
    }

    pub fn zone_name(&self, zone: ZoneNumber) -> String {
        format!("Zone {}", self.zone_label(zone))
    }

    /// Зоны вместе с подписями: так они лежат в файле.
    pub fn labelled_zones(&self) -> impl Iterator<Item = (ZoneNumber, u64)> {
        self.zones.labelled()
    }

    /// Зоны в момент `at` от начала клипа.
    pub fn zones_at(&self, at: Time) -> Vec<Zone> {
        self.zones().map(|zone| self.zone_at(zone, at)).collect()
    }

    fn zone_at(&self, zone: ZoneNumber, at: Time) -> Zone {
        let value = |knob: ZoneKnob| {
            let value = self.value_at(knob.id(zone), at);
            value.unwrap_or_else(|| knob.knob().default())
        };
        let number = |knob| value(knob).number().unwrap_or_default();
        let vector = |knob| match value(knob).vector() {
            Some(&[x, y]) => MaskVector::new(x, y),
            _ => MaskVector::ZERO,
        };
        let is_on = |knob| value(knob) == KnobValue::Flag(true);
        let is_box =
            matches!(value(ZoneKnob::Shape), KnobValue::Choice(id) if id.as_str() == "box");
        Zone {
            number: zone,
            shape: if is_box {
                ZoneShape::Box {
                    sides: vector(ZoneKnob::Sides),
                }
            } else {
                ZoneShape::Circle {
                    radius: number(ZoneKnob::Radius),
                }
            },
            place: vector(ZoneKnob::Place),
            soft: number(ZoneKnob::Soft) / 100.0,
            is_outside: is_on(ZoneKnob::Outside),
            size: number(ZoneKnob::Size) / 100.0,
            turn_degrees: number(ZoneKnob::Turn),
            shift: vector(ZoneKnob::Shift),
            opacity: number(ZoneKnob::Opacity) / 100.0,
            color: match value(ZoneKnob::Color) {
                KnobValue::Color(color) if is_on(ZoneKnob::Recolor) => Some(color),
                _ => None,
            },
        }
    }

    /// Ручки зоны, которые сейчас на что-то влияют, под её собственными именами.
    pub fn zone_knobs(&self, zone: ZoneNumber, at: Time) -> Vec<Knob> {
        let value_of = |knob: &Knob| {
            let mut knobs = ZoneKnob::ALL.into_iter();
            let own = knobs.find(|known| known.knob().id() == knob.id());
            let value = own.and_then(|own| self.value_at(own.id(zone), at));
            value.unwrap_or_else(|| knob.default())
        };
        let shown = ZoneKnob::ALL.into_iter();
        shown
            .filter(|knob| holds(&KNOBS, knob.knob().shown_when(), &value_of))
            .map(|knob| {
                knob.knob()
                    .clone()
                    .called(knob.id(zone), knob.knob().name())
            })
            .collect()
    }

    /// Новая зона с серединой в `place`. `None` — зон уже слишком много.
    pub(crate) fn add_zone(
        &mut self,
        zone: ZoneNumber,
        place: MaskVector,
        radius: f32,
    ) -> Option<ZoneNumber> {
        let is_sound = place.is_finite() && radius.is_finite();
        if self.zones.len() >= MOST_ZONES || !is_sound {
            return None;
        }
        self.zones.add(zone);
        let radius = radius.round();
        for (knob, value) in [
            (
                ZoneKnob::Place,
                KnobValue::Vector2([place.x.round(), place.y.round()]),
            ),
            (ZoneKnob::Radius, KnobValue::Number(radius)),
            (ZoneKnob::Sides, KnobValue::Vector2([radius * 2.0; 2])),
        ] {
            self.set_constant(knob.id(zone), &value);
        }
        Some(zone)
    }

    /// Убирает зону вместе с её ключами.
    pub(crate) fn remove_zone(&mut self, zone: ZoneNumber) -> bool {
        let is_own = |key: Id| ZoneKnob::from_id(key).is_some_and(|(known, _)| known == zone);
        self.values.retain(|key, _| !is_own(*key));
        self.keyframes.retain(|key| !is_own(key));
        self.zones.remove(zone)
    }

    /// Переносит зоны вслед за клипом, который поменял свои точки. Ключей не трогает.
    pub(crate) fn move_zones(&mut self, place_of: impl Fn(MaskVector) -> MaskVector) {
        for zone in self.zones().collect::<Vec<_>>() {
            let place = place_of(self.zone_at(zone, Time::ZERO).place);
            if place.is_finite() {
                let place = KnobValue::Vector2([place.x, place.y]);
                self.set_constant(ZoneKnob::Place.id(zone), &place);
            }
        }
    }
}
