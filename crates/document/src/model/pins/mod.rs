//! Булавки: точки, приколотые к картинке клипа. Уведи одну — картинка согнётся между остальными.
//!
//! Булавка помнит своё место на несогнутой картинке, а ручка хранит, насколько её от него увели.
//! Поэтому сброс ручки возвращает картинку, какой она была, а ключи не зависят от того, куда приколото.
use super::{
    difference::{Detail, DocumentObject, Property, changed_knobs},
    ids::ClipId,
    keyframe::{KeyframeError, KnobKeyframes, TrackEdit},
    mask::MaskVector,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick_each};
use crate::model::marks::{merge_labelled, next_label, part_labels};
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;
use property::{Id, Knob, KnobValue, description};
use std::{collections::BTreeMap, fmt, sync::LazyLock};

/// Больше булавок движок разом не считает: предел шейдера, а не вкуса.
pub const MOST_PINS: usize = 32;

/// Начало имени ручки в файле проекта. Менять нельзя: старые ключи потеряли бы свою булавку.
const PREFIX: &str = "pin-";

/// Номер булавки: по нему её зовут ключи и команды. Человек видит подпись ([`Pins::pin_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PinNumber(u64);

essence::essence! { struct PinNumber(own) }

impl PinNumber {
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

/// Чем управляет ручка булавок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKnob {
    Shift(PinNumber),
    Turn(PinNumber),
    Size(PinNumber),
    Stiffness,
    Mesh,
}

/// Описания в том же порядке, что в `knobs.toml`.
#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("knobs.toml"))
        .unwrap_or_else(|error| panic!("описание булавок не читается: {error}"))
});

impl PinKnob {
    pub const COMMON: [Self; 2] = [Self::Stiffness, Self::Mesh];

    pub fn of(pin: PinNumber) -> [Self; 3] {
        [Self::Shift(pin), Self::Turn(pin), Self::Size(pin)]
    }

    #[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
    pub fn id(self) -> Id {
        let name = match self {
            Self::Shift(pin) => format!("{PREFIX}{}", pin.0),
            Self::Turn(pin) => format!("{PREFIX}{}-turn", pin.0),
            Self::Size(pin) => format!("{PREFIX}{}-size", pin.0),
            Self::Stiffness => "stiffness".to_owned(),
            Self::Mesh => "mesh".to_owned(),
        };
        Id::new(&name).unwrap_or_else(|| panic!("имя ручки булавки «{name}» не годится"))
    }

    /// `None` — это ручка не булавок.
    pub fn from_id(id: Id) -> Option<Self> {
        let name = id.as_str();
        if let Some(common) = Self::COMMON.into_iter().find(|knob| knob.id() == id) {
            return Some(common);
        }
        let rest = name.strip_prefix(PREFIX)?;
        let (number, part) = rest.split_once('-').unwrap_or((rest, ""));
        let pin = PinNumber::new(number.parse().ok()?)?;
        let knob = match part {
            "" => Self::Shift(pin),
            "turn" => Self::Turn(pin),
            "size" => Self::Size(pin),
            _ => return None,
        };
        // `pin-03` — чужая запись того же номера: двух имён у ручки быть не должно.
        (knob.id() == id).then_some(knob)
    }

    pub const fn pin(self) -> Option<PinNumber> {
        match self {
            Self::Shift(pin) | Self::Turn(pin) | Self::Size(pin) => Some(pin),
            Self::Stiffness | Self::Mesh => None,
        }
    }

    pub fn knob(self) -> &'static Knob {
        let place = match self {
            Self::Shift(_) => 0,
            Self::Turn(_) => 1,
            Self::Size(_) => 2,
            Self::Stiffness => 3,
            Self::Mesh => 4,
        };
        &KNOBS[place]
    }
}

/// Одна булавка в какой-то момент, в точках клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinPlace {
    pub number: PinNumber,
    /// Место на несогнутой картинке.
    pub rest: MaskVector,
    /// Где это место сейчас.
    pub place: MaskVector,
    pub turn_degrees: f32,
    /// Доля прежнего размера.
    pub size: f32,
}

/// Место булавки на несогнутой картинке и её подпись.
#[derive(Clone, Copy, PartialEq)]
struct PinHome {
    rest: MaskVector,
    label: u64,
}

essence::essence! {
    struct PinHome { rest }
    apart {
        label: "подпись человека",
    }
}

/// Без подписи: в сообщении об ошибке она только мешает.
impl fmt::Debug for PinHome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.rest.fmt(formatter)
    }
}

/// Булавка, какой она лежит в файле.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinRecord {
    pub number: PinNumber,
    /// Место на несогнутой картинке.
    pub rest: MaskVector,
    /// Число, под которым её видит человек.
    pub label: u64,
}

/// Все булавки клипа вместе с их ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pins {
    rests: BTreeMap<PinNumber, PinHome>,
    values: KnobValues,
    keyframes: KnobKeyframes,
}

essence::essence! {
    struct Pins { rests, values, keyframes }
}

impl Inherit for Pins {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        let rests = match way {
            Way::Look => pick_each(&self.rests, &then.rests, &now.rests),
            Way::Edits => {
                let labelled = |pins: &Self| -> BTreeMap<PinNumber, (MaskVector, u64)> {
                    let homes = pins.rests.iter();
                    homes
                        .map(|(number, home)| (*number, (home.rest, home.label)))
                        .collect()
                };
                let merged = merge_labelled([self, then, now].map(labelled)).into_iter();
                merged
                    .map(|(number, (rest, label))| (number, PinHome { rest, label }))
                    .collect()
            }
        };
        Self {
            rests,
            values: pick_each(&self.values, &then.values, &now.values),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
        }
    }
}

impl Pins {
    /// Берёт у `now` выбранное у булавок клипа `clip`: их самих, место каждой и ручки.
    pub(in crate::model) fn take(&mut self, now: &Self, clip: ClipId, picked: Picked<'_>) {
        let object = |pin| DocumentObject::Pin { clip, pin };
        for (number, home) in &now.rests {
            let object = object(*number);
            if picked.creates(object) {
                self.rests.insert(*number, *home);
            } else if picked.takes(object, Property::Field("mark"))
                && let Some(own) = self.rests.get_mut(number)
            {
                own.rest = home.rest;
            }
        }
        self.rests
            .retain(|number, _| !picked.removes(object(*number)));
        let owner = |knob| PinKnob::from_id(knob)?.pin().map(object);
        let has = |property| picked.takes_in_part(clip, "pins", property, owner);
        let wanted = Wanted::of(&has);
        wanted.put_values(&mut self.values, &now.values);
        self.keyframes.take(&now.keyframes, |knob| knob, wanted);
    }

    /// Разводит одинаковые подписи; `base` — от кого часть булавок пришла.
    pub(in crate::model) fn part_labels(&mut self, base: Option<&Self>) {
        let homes = self.rests.iter_mut();
        part_labels(
            homes.map(|(number, home)| (*number, &mut home.label)),
            |number| base.is_some_and(|base| base.rests.contains_key(number)),
        );
    }

    /// Какие ручки стали другими: и у самих булавок, и общие.
    pub(in crate::model) fn changed_knobs_since(
        &self,
        before: &Self,
        detail: Detail,
    ) -> Vec<Property> {
        changed_knobs(
            [&before.values, &self.values],
            [&before.keyframes, &self.keyframes],
            detail,
        )
    }

    /// Булавки из файла. Лишние, чужие и бесконечные не остаются.
    pub fn restored(
        pins: impl IntoIterator<Item = PinRecord>,
        saved: KnobValues,
        mut keyframes: KnobKeyframes,
    ) -> Self {
        let sound = pins.into_iter().filter(|pin| is_sound(pin.rest));
        let sound = sound.map(
            |PinRecord {
                 number,
                 rest,
                 label,
             }| (number, PinHome { rest, label }),
        );
        let mut fresh = Self {
            rests: sound.take(MOST_PINS).collect(),
            ..Self::default()
        };
        for (key, value) in &saved {
            fresh.set_constant(*key, value);
        }
        keyframes.retain(|key| fresh.knob(key).is_some());
        fresh.keyframes = keyframes;
        fresh
    }

    pub fn is_empty(&self) -> bool {
        self.rests.is_empty()
    }

    pub fn rests(&self) -> impl Iterator<Item = (PinNumber, MaskVector)> {
        self.records().map(|pin| (pin.number, pin.rest))
    }

    /// Булавки, какими их кладут в файл.
    pub fn records(&self) -> impl Iterator<Item = PinRecord> {
        self.rests.iter().map(|(number, home)| PinRecord {
            number: *number,
            rest: home.rest,
            label: home.label,
        })
    }

    /// Число, под которым булавку видит человек.
    pub fn pin_label(&self, pin: PinNumber) -> u64 {
        self.rests.get(&pin).map_or(pin.value(), |home| home.label)
    }

    pub fn pin_name(&self, pin: PinNumber) -> String {
        format!("Pin {}", self.pin_label(pin))
    }

    /// Название ручки для списка ключей: там не видно, чья она.
    pub fn knob_label(&self, id: Id) -> Option<String> {
        let knob = PinKnob::from_id(id)?;
        let name = knob.knob().name();
        Some(match knob.pin() {
            Some(pin) => format!("{}: {name}", self.pin_name(pin)),
            None => format!("Pins: {name}"),
        })
    }

    pub fn numbers(&self) -> impl Iterator<Item = PinNumber> {
        self.rests.keys().copied()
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

    /// Описание ручки. `None` — такой у этих булавок нет.
    pub fn knob(&self, key: Id) -> Option<&'static Knob> {
        let knob = PinKnob::from_id(key)?;
        let is_known = |pin| self.rests.contains_key(&pin);
        let exists = knob.pin().map_or(!self.is_empty(), is_known);
        exists.then(|| knob.knob())
    }

    pub fn constant(&self, key: Id) -> Option<KnobValue> {
        let knob = self.knob(key)?;
        let own = self.values.get(&key).cloned();
        Some(own.unwrap_or_else(|| knob.default()))
    }

    pub fn value_at(&self, key: Id, at: Time) -> Option<KnobValue> {
        let (knob, own) = (self.knob(key)?, self.constant(key)?);
        Some(self.keyframes.settle(key, knob, &own, at))
    }

    pub fn number_at(&self, knob: PinKnob, at: Time) -> f32 {
        let value = self.value_at(knob.id(), at);
        let value = value.unwrap_or_else(|| knob.knob().default());
        value.number().unwrap_or_default()
    }

    /// Где булавки в момент `at` от начала клипа.
    pub fn places_at(&self, at: Time) -> Vec<PinPlace> {
        let places = self.rests().map(|(number, rest)| {
            let shift = self.value_at(PinKnob::Shift(number).id(), at);
            let shift = match shift.as_ref().and_then(KnobValue::vector) {
                Some(&[x, y]) => MaskVector::new(x, y),
                _ => MaskVector::ZERO,
            };
            PinPlace {
                number,
                rest,
                place: rest.plus(shift),
                turn_degrees: self.number_at(PinKnob::Turn(number), at),
                size: self.number_at(PinKnob::Size(number), at) / 100.0,
            }
        });
        places.collect()
    }

    /// Прикалывает картинку там, где она сейчас под точкой `place`. Согнутая картинка от новой булавки
    /// не прыгает. `None` — булавок уже слишком много.
    pub(crate) fn add(
        &mut self,
        number: PinNumber,
        place: MaskVector,
        at: Time,
    ) -> Option<PinNumber> {
        if self.rests.len() >= MOST_PINS || !is_sound(place) {
            return None;
        }
        let rest = self.rest_under(place, at);
        // Картинка здесь не согнута: булавка стоит ровно на своём месте, а не в стотысячной доле от него.
        let is_still = rest.minus(place).length() < SAME_PLACE;
        let rest = if is_still { place } else { rest };
        let label = next_label(self.rests.values().map(|home| home.label));
        self.rests.insert(number, PinHome { rest, label });
        let shift = place.minus(rest);
        self.set_constant(PinKnob::Shift(number).id(), &shift.into());
        Some(number)
    }

    /// Какая точка несогнутой картинки стоит под `place`: та же деформация, что у движка, только
    /// наоборот. Щелей в картинке модель не видит, поэтому рядом с ними ответ приблизителен.
    fn rest_under(&self, place: MaskVector, at: Time) -> MaskVector {
        let pins = self.places_at(at);
        let falloff = self.falloff_at(at);
        let way = |one: MaskVector, other: MaskVector| one.minus(other).length().max(NEAREST);
        let mut weights: Vec<f32> = pins
            .iter()
            .map(|pin| way(pin.place, place).powf(-2.0 * falloff))
            .collect();
        for screen in &pins {
            for (pin, weight) in pins.iter().zip(&mut weights) {
                if pin.number != screen.number {
                    let ways = [(screen, place), (pin, screen.place), (pin, place)];
                    let [to_screen, between, whole] = ways.map(|(pin, to)| way(pin.place, to));
                    let detour = to_screen + between - whole;
                    *weight *= shown_past(detour / (2.0 * to_screen.min(between)));
                }
            }
        }
        let whole: f32 = weights.iter().sum();
        if whole <= 0.0 || !whole.is_finite() {
            return place;
        }
        let mean = |of: fn(&PinPlace) -> MaskVector| {
            let parts = pins.iter().zip(&weights);
            let sum = parts.fold(MaskVector::ZERO, |sum, (pin, weight)| {
                sum.plus(of(pin).times(*weight))
            });
            sum.times(1.0 / whole)
        };
        let average = |of: fn(&PinPlace) -> f32| {
            let parts = pins.iter().zip(&weights);
            parts.map(|(pin, weight)| of(pin) * weight).sum::<f32>() / whole
        };
        let (from, to) = (mean(|pin| pin.rest), mean(|pin| pin.place));
        let (mut along, mut across) = (0.0, 0.0);
        for (pin, weight) in pins.iter().zip(&weights) {
            let (before, now) = (pin.rest.minus(from), pin.place.minus(to));
            along += weight * (before.x * now.x + before.y * now.y);
            across += weight * (before.x * now.y - before.y * now.x);
        }
        let turn = across.atan2(along).to_degrees() + average(|pin| pin.turn_degrees);
        let size = average(|pin| pin.size.ln()).exp();
        from.plus(place.minus(to).turned(-turn).times(1.0 / size))
    }

    /// Показатель, с которым влияние булавки слабеет: мягкая картинка — единица, самая твёрдая — тройка.
    pub fn falloff_at(&self, at: Time) -> f32 {
        1.0 + self.number_at(PinKnob::Stiffness, at) / 50.0
    }

    /// Вынимает булавку вместе с её ключами.
    pub(crate) fn remove(&mut self, pin: PinNumber) -> bool {
        let is_removed = self.rests.remove(&pin).is_some();
        let is_own = |key: Id| PinKnob::from_id(key).and_then(PinKnob::pin) == Some(pin);
        self.values.retain(|key, _| !is_own(*key));
        self.keyframes.retain(|key| !is_own(key));
        if self.is_empty() {
            *self = Self::default();
        }
        is_removed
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
        // Описание у всех булавок одно, а ключи у каждой свои: дорожку называет имя ручки.
        let own = knob.clone().called(key, knob.name());
        self.keyframes.upsert_knob(&own, at, value)
    }

    pub(crate) fn change_track(&mut self, key: Id, edit: TrackEdit) -> Result<(), KeyframeError> {
        self.keyframes.change_knob(key, self.knob(key), edit)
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

/// Сдвиг меньше этого, в точках проекта, — погрешность счёта.
const SAME_PLACE: f32 = 0.01;

/// Ближе этого, в точках проекта, влияние больше не растёт: иначе под самой булавкой деление на ноль.
const NEAREST: f32 = 0.5;

/// Что остаётся от влияния булавки, которую заслоняет другая: ноль — та стоит точно на пути, половина — под
/// прямым углом. Числа те же, что `BEHIND` и `ASIDE` в `pins.wgsl`.
fn shown_past(aside: f32) -> f32 {
    let [behind, from, to] = [0.02, 0.12, 0.6];
    let share = ((aside - from) / (to - from)).clamp(0.0, 1.0);
    behind + (1.0 - behind) * share * share * (3.0 - 2.0 * share)
}

fn is_sound(place: MaskVector) -> bool {
    place.x.is_finite() && place.y.is_finite()
}

weighs!(Pins {
    heap: [values, keyframes],
    lists: [rests],
    plain: [],
    shared: [],
});

#[cfg(test)]
mod tests;
