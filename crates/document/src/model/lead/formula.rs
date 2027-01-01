//! Формула как ведущая: текст, ссылки на ручки и то, что из них собрано.
use super::{KnobAddress, TiedKnob};
use crate::model::weight::weighs;
use crate::model::{
    keyframe::{KeyframeTrack, PathPoint},
    time::{TICKS_PER_SECOND, Time},
};
use formula::{Formula, Input, Kind, Mistake, Reference, Repeats, Surroundings, Version, Words};
use property::KnobValue;
use std::sync::Arc;

/// Ручка, на которую формула ссылается по имени.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaLink {
    /// Имя в тексте формулы. Клип и ручку можно переименовать: связь держится за адрес.
    pub name: String,
    pub kind: Kind,
    /// Куски ведущей ручки: клип с ней могли разрезать. Пусто — её удалили.
    pub pieces: Vec<KnobAddress>,
}

essence::essence! {
    struct FormulaLink { name, kind, pieces }
}

/// Движение ручки, каким оно было до запекания формулы.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptMotion {
    pub own: KnobValue,
    pub keys: KeptKeys,
}

essence::essence! {
    struct KeptMotion { own, keys }
}

#[derive(Debug, Clone, PartialEq)]
pub enum KeptKeys {
    Knob(KeyframeTrack<KnobValue>),
    /// У места клипа ключи свои: в них есть изгиб пути.
    Path(KeyframeTrack<PathPoint>),
}

essence::essence! {
    enum KeptKeys { Knob(part), Path(part) }
}

/// Одно из чисел, которые спрашивает формула копии.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CopyLane {
    Index,
    Count,
    /// Одинаковое у всех копий.
    Same(f32),
}

/// Движение чужой ручки, записанное через равные промежутки: по нему формула узнаёт её значение в другой
/// момент, не спрашивая процессор.
#[derive(Debug, Clone, PartialEq)]
pub struct KnobCourse {
    /// Секунда первой записи от начала клипа и сколько секунд между соседними.
    pub from: f32,
    pub step: f32,
    pub samples: Arc<[f32]>,
}

/// Формула, у которой каждая копия клипа получает свой ответ, со всеми числами на один момент.
#[derive(Debug, Clone, PartialEq)]
pub struct PerCopy {
    pub formula: Arc<Formula>,
    /// По порядку [`Formula::inputs`].
    pub lanes: Vec<CopyLane>,
    /// По порядку [`Formula::other_moments`].
    pub courses: Vec<KnobCourse>,
}

#[derive(Debug, Clone)]
pub struct LeadFormula {
    text: String,
    /// Номер версии языка из документа. Бывает и такой, какого эта программа ещё не знает.
    version: u32,
    /// Число, от которого зависит случайное. Лежит в документе, поэтому не меняется никогда.
    seed: u32,
    /// Что нужно самой ручке.
    gives: Kind,
    /// Свой ли ответ у каждой копии клипа.
    repeats: Repeats,
    links: Vec<FormulaLink>,
    /// Формулу превратили в ключи, а это — то, что под ней было. `None` — не превращали.
    before: Option<Arc<KeptMotion>>,
    /// Собирается из остального и в документ не входит.
    made: Result<Arc<Formula>, Mistake>,
}

essence::essence! {
    struct LeadFormula { text, version, seed, gives, repeats, links, before }
    apart {
        made: "следует из текста и версии",
    }
}

impl PartialEq for LeadFormula {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.version == other.version
            && self.seed == other.seed
            && self.gives == other.gives
            && self.repeats == other.repeats
            && self.links == other.links
            && self.before == other.before
    }
}

impl LeadFormula {
    /// Новая формула. Ошибка в тексте не мешает её создать: спросите [`Self::mistake`].
    pub fn new(text: String, seed: u32, gives: Kind, links: Vec<FormulaLink>) -> Self {
        Self::restored(text, Version::CURRENT.number(), seed, gives, links)
    }

    /// Формула из документа.
    pub fn restored(
        text: String,
        version: u32,
        seed: u32,
        gives: Kind,
        links: Vec<FormulaLink>,
    ) -> Self {
        let made = make(&text, version, (gives, Repeats::Once), &links);
        Self {
            text,
            version,
            seed,
            gives,
            repeats: Repeats::Once,
            links,
            before: None,
            made,
        }
    }

    /// Та же формула у ручки, где каждая копия клипа получает своё значение, или у обычной.
    #[must_use]
    pub fn standing(mut self, repeats: Repeats) -> Self {
        self.repeats = repeats;
        self.make_again();
        self
    }

    fn make_again(&mut self) {
        let answers = (self.gives, self.repeats);
        self.made = make(&self.text, self.version, answers, &self.links);
    }

    /// Та же формула с другим текстом. Ссылки, которых в новом тексте нет, забыты; версия становится нынешней:
    /// человек правит то, что видит сейчас.
    pub fn rewritten(&self, text: String, links: Vec<FormulaLink>) -> Self {
        let changed = Self::new(text, self.seed, self.gives, links).standing(self.repeats);
        let mut changed = changed.with_before(self.before.clone());
        changed.forget_unused();
        changed
    }

    /// Лишние ссылки держали бы чужие клипы и мешали бы связывать ручки.
    fn forget_unused(&mut self) {
        let Ok(made) = &self.made else { return };
        let used: Vec<usize> = made.references().collect();
        if used.len() == self.links.len() {
            return;
        }
        let links = std::mem::take(&mut self.links);
        let kept = links.into_iter().enumerate();
        let kept = kept.filter(|(place, _)| used.contains(place));
        self.links = kept.map(|(_, link)| link).collect();
        self.make_again();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub const fn version(&self) -> u32 {
        self.version
    }

    pub const fn seed(&self) -> u32 {
        self.seed
    }

    pub const fn gives(&self) -> Kind {
        self.gives
    }

    pub fn differs_per_copy(&self) -> bool {
        let made = self.made.as_ref().ok();
        made.is_some_and(|made| made.differs_per_copy())
    }

    pub const fn repeats(&self) -> Repeats {
        self.repeats
    }

    pub fn links(&self) -> &[FormulaLink] {
        &self.links
    }

    pub(in crate::model) fn links_mut(&mut self) -> &mut [FormulaLink] {
        &mut self.links
    }

    /// Что не так с текстом. Ручка тогда держит своё значение.
    pub fn mistake(&self) -> Option<&Mistake> {
        self.made.as_ref().err()
    }

    pub const fn is_right(&self) -> bool {
        self.made.is_ok()
    }

    pub fn before(&self) -> Option<&Arc<KeptMotion>> {
        self.before.as_ref()
    }

    #[must_use]
    pub fn with_before(mut self, before: Option<Arc<KeptMotion>>) -> Self {
        self.before = before;
        self
    }

    /// Участвует ли своё значение ручки. Если нет, крутить её незачем.
    pub fn uses_own(&self) -> bool {
        let made = self.made.as_ref().ok();
        made.is_some_and(|made| {
            let mut inputs = made.inputs().iter();
            inputs.any(|input| matches!(input, Input::Own { .. }))
        })
    }

    /// Чему равна ручка, если своё её значение — `base`.
    pub(super) fn shown(
        &self,
        base: &KnobValue,
        local: Time,
        tied: &[Arc<TiedKnob>],
    ) -> Option<KnobValue> {
        let made = self.made.as_ref().ok()?;
        if kind_of(base) != Some(self.gives) {
            return None;
        }
        let around = Around {
            base,
            local,
            seed: self.seed,
            tied,
        };
        let answer = made.now(&around);
        with_parts(base, answer.parts())
    }

    /// Всё, что нужно посчитать формулу для любой копии в момент `local`. `None` — у копий ответ один или
    /// текст непонятен.
    ///
    /// `length` — длина клипа: движение чужих ручек запоминается с запасом в такую длину с обеих сторон.
    pub(super) fn per_copy(
        &self,
        base: &KnobValue,
        (local, length): (Time, Time),
        tied: &[Arc<TiedKnob>],
    ) -> Option<PerCopy> {
        let made = self.made.as_ref().ok()?;
        if !made.differs_per_copy() || kind_of(base) != Some(self.gives) {
            return None;
        }
        let around = Around {
            base,
            local,
            seed: self.seed,
            tied,
        };
        let lanes = made.inputs().iter().map(|input| match input {
            Input::Index => CopyLane::Index,
            Input::Count => CopyLane::Count,
            same => CopyLane::Same(around.input(*same)),
        });
        let courses = made.other_moments().into_iter().map(|(link, part)| {
            let course = tied.get(link)?.course(length);
            course.parts.get(part).map(|samples| KnobCourse {
                from: course.from,
                step: course.step,
                samples: Arc::clone(samples),
            })
        });
        Some(PerCopy {
            formula: Arc::clone(made),
            lanes: lanes.collect(),
            courses: courses.collect::<Option<_>>()?,
        })
    }

    /// Каким должно стать своё значение, чтобы на экране получилось `shown`.
    ///
    /// Почти всегда своё входит в формулу слагаемым или множителем. Поэтому хватает двух проб и прямой через
    /// них, а третья проверяет, что вышло именно то, что просили.
    pub(super) fn own_for(
        &self,
        shown: &KnobValue,
        local: Time,
        tied: &[Arc<TiedKnob>],
    ) -> Option<KnobValue> {
        /// Насколько ответ может отойти от просьбы: доля от самого числа, но не мельче сотой.
        const CLOSE: f32 = 1e-3;
        if !self.uses_own() {
            return None;
        }
        let numbers = shown.numbers();
        let answer = |own: &[f32]| self.shown(&with_parts(shown, own)?, local, tied);
        let further: Vec<f32> = numbers.iter().map(|number| number + 1.0).collect();
        let (first, second) = (answer(numbers)?, answer(&further)?);
        let probes = first.numbers().iter().zip(second.numbers());
        let own = numbers.iter().zip(probes).map(|(wanted, (first, second))| {
            let slope = second - first;
            if slope == 0.0 {
                *wanted
            } else {
                wanted + (wanted - first) / slope
            }
        });
        let own: Vec<f32> = own.collect();
        let reached = answer(&own)?;
        let is_close = reached
            .numbers()
            .iter()
            .zip(numbers)
            .all(|(reached, wanted)| (reached - wanted).abs() <= CLOSE * wanted.abs().max(10.0));
        (is_close && !own.is_empty()).then(|| with_parts(shown, &own))?
    }
}

fn make(
    text: &str,
    version: u32,
    (gives, repeats): (Kind, Repeats),
    links: &[FormulaLink],
) -> Result<Arc<Formula>, Mistake> {
    let Some(version) = Version::known(version) else {
        // Чужой счёт угадывать нельзя: картинка молча стала бы другой.
        return Err(Mistake::new(
            0..text.len(),
            "This formula was made in a newer Fasticreator. The control keeps its own value",
        ));
    };
    let references = links.iter().map(|link| Reference {
        name: &link.name,
        kind: link.kind,
    });
    let words = Words {
        own: gives,
        references: &references.collect::<Vec<_>>(),
        repeats,
    };
    Formula::new(text, &words, version).map(Arc::new)
}

/// Как значение ручки видит формула. `None` — кривую, градиент или вариант списка числами не запишешь.
pub fn kind_of(value: &KnobValue) -> Option<Kind> {
    match value {
        KnobValue::Flag(_) => Some(Kind::Flag),
        KnobValue::Number(_) => Some(Kind::Number),
        other => match other.numbers().len() {
            0 => None,
            parts => Some(Kind::Vector(parts as u8)),
        },
    }
}

fn with_parts(sample: &KnobValue, parts: &[f32]) -> Option<KnobValue> {
    match (sample, parts) {
        (KnobValue::Flag(_), [flag]) => Some(KnobValue::Flag(*flag != 0.0)),
        _ => sample.with_numbers(parts),
    }
}

pub(in crate::model) fn part_of(value: &KnobValue, part: usize) -> f32 {
    match value {
        KnobValue::Flag(flag) => f32::from(u8::from(*flag)),
        other => other.numbers().get(part).copied().unwrap_or(0.0),
    }
}

/// Откуда формула берёт числа в нужный момент.
struct Around<'a> {
    base: &'a KnobValue,
    local: Time,
    seed: u32,
    tied: &'a [Arc<TiedKnob>],
}

impl Around<'_> {
    fn reference(&self, number: usize, part: usize, at: Time) -> f32 {
        let value = self.tied.get(number).and_then(|tied| tied.value_at(at));
        value.map_or(0.0, |value| part_of(&value, part))
    }
}

impl Surroundings for Around<'_> {
    fn input(&self, input: Input) -> f32 {
        match input {
            Input::Own { part } => part_of(self.base, part),
            Input::Time => self.local.as_secs_f64() as f32,
            Input::Seed => self.seed as f32,
            // Без копий спрашивают о первой и единственной.
            Input::Index => 0.0,
            Input::Count => 1.0,
            Input::Reference { number, part } => self.reference(number, part, self.local),
        }
    }

    fn read(&self, number: usize, part: usize, seconds: f32) -> f32 {
        // До начала клипа ведущая стоит на первом значении, после конца — на последнем.
        let ticks = f64::from(seconds) * TICKS_PER_SECOND as f64;
        self.reference(number, part, Time::from_ticks(ticks as i64))
    }
}

weighs!(KeptMotion {
    heap: [own, keys],
    lists: [],
    plain: [],
    shared: [],
});

impl crate::model::weight::Weight for KeptKeys {
    fn heap(&self) -> usize {
        match self {
            Self::Knob(track) => track.heap(),
            Self::Path(track) => track.heap(),
        }
    }
}
weighs!(LeadFormula {
    heap: [text, links, before],
    lists: [],
    plain: [version, seed, gives, repeats],
    shared: [made],
});
weighs!(FormulaLink {
    heap: [name],
    lists: [pieces],
    plain: [kind],
    shared: [],
});
