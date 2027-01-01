//! Силы: места на картинке, которые тянут частицы к себе, крутят их или сдувают.
use super::Simulation;
use crate::model::{mask::MaskVector, time::Time};
use property::{Id, Knob, KnobValue, description, holds};
use std::sync::LazyLock;

/// Больше сил видеокарта за раз не складывает: каждая частица спрашивает каждую на каждом шаге. Это предел
/// работы, а не вкуса; что он тот же, что у движка, проверяет перевод на его язык.
pub const MOST_FORCES: usize = 8;

/// Начало имени ручки в файле проекта. Менять нельзя: старые ключи потеряли бы свою силу.
const PREFIX: &str = "force-";

/// Номер силы: по нему её зовут ключи и команды. Человек видит подпись ([`Simulation::force_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ForceNumber(u64);

essence::essence! { struct ForceNumber(own) }

impl ForceNumber {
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

/// Чем управляет ручка силы. Порядок тот же, что в `forces.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceKnob {
    Push,
    Strength,
    Radius,
    Turn,
    Place,
}

#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("forces.toml"))
        .unwrap_or_else(|error| panic!("описание сил не читается: {error}"))
});

impl ForceKnob {
    pub const ALL: [Self; 5] = [
        Self::Push,
        Self::Strength,
        Self::Radius,
        Self::Turn,
        Self::Place,
    ];

    pub fn knob(self) -> &'static Knob {
        &KNOBS[self as usize]
    }

    /// Имя ручки у силы с таким номером.
    #[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
    pub fn id(self, force: ForceNumber) -> Id {
        let name = format!("{PREFIX}{}-{}", force.0, self.knob().id().as_str());
        Id::new(&name).unwrap_or_else(|| panic!("имя ручки силы «{name}» не годится"))
    }

    /// `None` — это ручка не силы.
    pub fn from_id(id: Id) -> Option<(ForceNumber, Self)> {
        let (number, part) = id.as_str().strip_prefix(PREFIX)?.split_once('-')?;
        let force = ForceNumber::new(number.parse().ok()?)?;
        let mut knobs = Self::ALL.into_iter();
        let knob = knobs.find(|knob| knob.knob().id().as_str() == part)?;
        // `force-03-turn` — чужая запись того же номера: двух имён у ручки быть не должно.
        (knob.id(force) == id).then_some((force, knob))
    }
}

/// Что сила делает с частицами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForcePush {
    Attract,
    Vortex,
    Blow,
}

impl ForcePush {
    pub const ALL: [Self; 3] = [Self::Attract, Self::Vortex, Self::Blow];

    /// Имя значения ручки.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Attract => "attract",
            Self::Vortex => "vortex",
            Self::Blow => "blow",
        }
    }

    fn named(id: Id) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|push| push.key() == id.as_str())
            .unwrap_or(Self::Attract)
    }
}

/// Сила в какой-то момент, в точках клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Force {
    pub number: ForceNumber,
    pub push: ForcePush,
    pub place: MaskVector,
    pub radius: f32,
    /// Доля обычной силы: единица — это сто процентов.
    pub strength: f32,
    pub turn_degrees: f32,
}

impl Simulation {
    pub fn forces(&self) -> impl Iterator<Item = ForceNumber> {
        self.forces.numbers()
    }

    /// Число, под которым силу видит человек.
    pub fn force_label(&self, force: ForceNumber) -> u64 {
        self.forces.label_of(force).unwrap_or(force.value())
    }

    pub fn force_name(&self, force: ForceNumber) -> String {
        format!("Force {}", self.force_label(force))
    }

    /// Силы вместе с подписями: так они лежат в файле.
    pub fn labelled_forces(&self) -> impl Iterator<Item = (ForceNumber, u64)> {
        self.forces.labelled()
    }

    /// Силы в момент `at` от начала клипа.
    pub fn forces_at(&self, at: Time) -> Vec<Force> {
        self.forces()
            .map(|force| self.force_at(force, at))
            .collect()
    }

    fn force_at(&self, force: ForceNumber, at: Time) -> Force {
        let value = |knob: ForceKnob| {
            let value = self.value_at(knob.id(force), at);
            value.unwrap_or_else(|| knob.knob().default())
        };
        let number = |knob| value(knob).number().unwrap_or_default();
        Force {
            number: force,
            push: match value(ForceKnob::Push) {
                KnobValue::Choice(id) => ForcePush::named(id),
                _ => ForcePush::Attract,
            },
            place: match value(ForceKnob::Place).vector() {
                Some(&[x, y]) => MaskVector::new(x, y),
                _ => MaskVector::ZERO,
            },
            radius: number(ForceKnob::Radius),
            strength: number(ForceKnob::Strength) / 100.0,
            turn_degrees: number(ForceKnob::Turn),
        }
    }

    /// Ручки силы, которые сейчас на что-то влияют, под её собственными именами.
    pub fn force_knobs(&self, force: ForceNumber, at: Time) -> Vec<Knob> {
        let value_of = |knob: &Knob| {
            let mut knobs = ForceKnob::ALL.into_iter();
            let own = knobs.find(|known| known.knob().id() == knob.id());
            let value = own.and_then(|own| self.value_at(own.id(force), at));
            value.unwrap_or_else(|| knob.default())
        };
        let shown = ForceKnob::ALL.into_iter();
        shown
            .filter(|knob| holds(&KNOBS, knob.knob().shown_when(), &value_of))
            .map(|knob| {
                let own = knob.knob();
                own.clone().called(knob.id(force), own.name())
            })
            .collect()
    }

    /// Новая сила с серединой в `place`. `None` — сил уже слишком много.
    pub(crate) fn add_force(
        &mut self,
        force: ForceNumber,
        push: ForcePush,
        place: MaskVector,
        radius: f32,
    ) -> Option<ForceNumber> {
        let is_sound = place.is_finite() && radius.is_finite();
        if self.forces.len() >= MOST_FORCES || !is_sound {
            return None;
        }
        let push = Id::new(push.key()).map(KnobValue::Choice)?;
        self.forces.add(force);
        for (knob, value) in [
            (ForceKnob::Push, push),
            (
                ForceKnob::Place,
                KnobValue::Vector2([place.x.round(), place.y.round()]),
            ),
            (ForceKnob::Radius, KnobValue::Number(radius.round())),
        ] {
            self.set_constant(knob.id(force), &value);
        }
        Some(force)
    }

    /// Убирает силу вместе с её ключами.
    pub(crate) fn remove_force(&mut self, force: ForceNumber) -> bool {
        let is_own = |key: Id| ForceKnob::from_id(key).is_some_and(|(known, _)| known == force);
        self.values.retain(|key, _| !is_own(*key));
        self.keyframes.retain(|key| !is_own(key));
        self.forces.remove(force)
    }
}
