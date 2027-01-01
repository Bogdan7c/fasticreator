//! Обход всего монтажа: отпечатки каждого куска. На длинном монтаже он занимает заметное время, поэтому в кадре
//! окна его не делают, а посреди дела спрашивают, нужен ли он ещё.
use super::{Absent, Printer, StackGrid, StackPrint, StackShelf, needs_solid_ground};
use crate::{time::MediaRange, timeline::Timeline};
use std::collections::BTreeSet;

/// Кусок монтажа и всё, что надо о нём знать, чтобы решить, считать ли его впрок.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurveyedPart {
    pub number: i64,
    pub range: MediaRange,
    /// Отпечаток для каждой высоты, начиная с пустого холста.
    prints: Vec<StackPrint>,
    /// Высоты, над которыми лежит то, чему нужна закрытая целиком склейка.
    needs_solid: Vec<bool>,
    /// Чего в кадре ещё нет.
    absent: BTreeSet<Absent>,
}

impl SurveyedPart {
    /// Один кусок монтажа: остальные ради него не обходят.
    pub fn alone(timeline: &Timeline, number: i64) -> Self {
        Self::of(&mut Printer::default(), timeline, number)
    }

    pub(crate) fn of(printer: &mut Printer, timeline: &Timeline, number: i64) -> Self {
        let range = StackGrid::of(timeline).range(number, timeline.duration);
        printer.takes_absent();
        let prints = printer.part(timeline, number);
        let heights = 0..prints.len();
        let needs_solid = heights
            .map(|height| needs_solid_ground(timeline, range, height))
            .collect();
        Self {
            number,
            range,
            prints,
            needs_solid,
            absent: printer.takes_absent(),
        }
    }

    /// Не всё, что должно быть в кадре, посчитано: готовить его впрок рано.
    pub fn is_waiting(&self) -> bool {
        !self.absent.is_empty()
    }

    /// Весь кадр целиком. `None` — в куске ничего не нарисовано.
    pub fn whole(&self) -> Option<StackPrint> {
        self.at_height(self.prints.len().saturating_sub(1))
    }

    /// Сколько дорожек монтажа участвует в куске.
    pub fn layers(&self) -> usize {
        self.prints
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .count()
    }

    fn at_height(&self, height: usize) -> Option<StackPrint> {
        let print = *self.prints.get(height)?;
        (print != self.prints[0]).then_some(print)
    }

    /// Самая высокая склейка, которая не изменилась с прошлого раза: всё под тем слоем, который
    /// сейчас правят. `None` — под ним ничего нет или кусок не меняли.
    pub fn below_change(&self, before: &Self) -> Option<StackPrint> {
        if self.whole() == before.whole() {
            return None;
        }
        let pairs = self.prints.iter().zip(&before.prints);
        let same = pairs.take_while(|(now, then)| now == then).count();
        self.at_height(same.checked_sub(1)?)
    }

    pub fn contains(&self, print: StackPrint) -> bool {
        self.prints.contains(&print)
    }

    /// Самая высокая готовая склейка: её отпечаток и высота в дорожках.
    pub(crate) fn tallest_ready(&self, shelf: &StackShelf) -> Option<(StackPrint, usize)> {
        let heights = (1..self.prints.len()).rev();
        heights
            .filter_map(|height| Some((self.at_height(height)?, height)))
            .find(|(print, height)| match shelf.take(*print) {
                Some(stack) => stack.about.is_solid || !self.needs_solid[*height],
                None => false,
            })
    }
}

/// Монтаж, разобранный на куски.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub parts: Vec<SurveyedPart>,
}

impl Survey {
    /// Разбирает монтаж целиком, не сходя с места.
    pub fn of(timeline: &Timeline) -> Self {
        Self::until(timeline, || false).unwrap_or_default()
    }

    /// Разбирает заново куски, в которых не всё было посчитано: остальные от того, что досчитали, другими не стали. `None` — изменений нет.
    pub fn again(&self, timeline: &Timeline) -> Option<Self> {
        let mut printer = Printer::default();
        let mut is_changed = false;
        let parts = self.parts.iter().map(|part| {
            if !part.is_waiting() {
                return part.clone();
            }
            let fresh = SurveyedPart::of(&mut printer, timeline, part.number);
            is_changed |= fresh != *part;
            fresh
        });
        let parts = parts.collect();
        is_changed.then_some(Self { parts })
    }

    /// Чего не хватает хоть одному куску.
    pub fn absent(&self) -> BTreeSet<Absent> {
        let parts = self.parts.iter();
        parts.flat_map(|part| part.absent.iter().copied()).collect()
    }

    /// Отпечатки всех кусков на всех высотах.
    pub fn prints(&self) -> impl Iterator<Item = StackPrint> {
        self.parts
            .iter()
            .flat_map(|part| part.prints.iter().copied())
    }

    /// То же, но между кусками спрашивает, не напрасно ли. `None` — напрасно: просят уже о другом.
    pub fn until(timeline: &Timeline, is_stale: impl Fn() -> bool) -> Option<Self> {
        let mut printer = Printer::default();
        let count = StackGrid::of(timeline).count(timeline.duration);
        let parts = (0..count)
            .map(|number| (!is_stale()).then(|| SurveyedPart::of(&mut printer, timeline, number)));
        Some(Self {
            parts: parts.collect::<Option<_>>()?,
        })
    }
}
