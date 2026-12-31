//! Строка отчёта: что измеряли, что вышло, откуда это известно и где предел. Считать здесь нечего, печатать — тоже.
use crate::spread::Spread;
use serde::Serialize;
use std::collections::BTreeMap;

/// Откуда число.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    /// Показал счётчик или часы.
    Measured,
    /// Посчитано из измеренного: между ними есть рассуждение, и оно названо в пояснении.
    Derived,
    /// Отсюда не узнать, и выдавать это за ноль нельзя.
    Unknown,
}

impl Known {
    pub const fn told(self) -> &'static str {
        match self {
            Self::Measured => "измерено",
            Self::Derived => "выведено",
            Self::Unknown => "неизвестно",
        }
    }
}

/// Предел, за которым строка красная, и почему он такой.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Limit {
    pub words: String,
    pub why: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Fine,
    Red,
    /// Предела нет или число неизвестно: судить не о чем.
    NotJudged,
}

impl Verdict {
    pub const fn told(self) -> &'static str {
        match self {
            Self::Fine => "в пределе",
            Self::Red => "**КРАСНАЯ**",
            Self::NotJudged => "—",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// Короткое имя для того, кто читает JSON: оно не меняется вместе со словами.
    pub key: &'static str,
    pub what: String,
    /// Главное число строки. `None` — неизвестно.
    pub value: Option<f64>,
    pub unit: &'static str,
    /// То, что показывают человеку: чисел в строке бывает несколько.
    pub words: String,
    /// Остальные числа строки по именам: программе слова разбирать незачем.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub numbers: BTreeMap<&'static str, f64>,
    pub known: Known,
    pub limit: Option<Limit>,
    pub verdict: Verdict,
    pub note: String,
}

impl Row {
    pub fn measured(
        key: &'static str,
        what: impl Into<String>,
        value: f64,
        unit: &'static str,
    ) -> Self {
        Self {
            key,
            what: what.into(),
            value: Some(value),
            unit,
            words: String::new(),
            numbers: BTreeMap::new(),
            known: Known::Measured,
            limit: None,
            verdict: Verdict::NotJudged,
            note: String::new(),
        }
    }

    pub fn derived(
        key: &'static str,
        what: impl Into<String>,
        value: f64,
        unit: &'static str,
    ) -> Self {
        Self {
            known: Known::Derived,
            ..Self::measured(key, what, value, unit)
        }
    }

    pub fn unknown(key: &'static str, what: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            value: None,
            known: Known::Unknown,
            note: why.into(),
            ..Self::measured(key, what, 0.0, "")
        }
    }

    #[must_use]
    pub fn told(mut self, words: impl Into<String>) -> Self {
        self.words = words.into();
        self
    }

    /// Показывает весь ряд, а не одно главное число.
    #[must_use]
    pub fn spread(mut self, spread: &Spread) -> Self {
        self.numbers.extend(spread.numbers());
        self.told(spread.told())
    }

    #[must_use]
    pub fn noted(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// Больше `most` нельзя.
    #[must_use]
    pub fn at_most(self, most: f64, why: &'static str) -> Self {
        let words = format!("≤ {}", number(most));
        self.judged(words, why, |value| value <= most)
    }

    /// Меньше `least` нельзя.
    #[must_use]
    pub fn at_least(self, least: f64, why: &'static str) -> Self {
        let words = format!("≥ {}", number(least));
        self.judged(words, why, |value| value >= least)
    }

    #[must_use]
    pub fn above_zero(self, why: &'static str) -> Self {
        self.judged("> 0".to_owned(), why, |value| value > 0.0)
    }

    #[must_use]
    pub fn exactly(self, wanted: f64, why: &'static str) -> Self {
        self.judged(number(wanted), why, |value| (value - wanted).abs() < 1e-9)
    }

    fn judged(mut self, words: String, why: &'static str, is_fine: impl Fn(f64) -> bool) -> Self {
        // Чего не знают, того не хвалят и не ругают.
        self.verdict = match self.value {
            Some(value) if is_fine(value) => Verdict::Fine,
            Some(_) => Verdict::Red,
            None => Verdict::NotJudged,
        };
        self.limit = Some(Limit { words, why });
        self
    }

    pub fn is_red(&self) -> bool {
        self.verdict == Verdict::Red
    }

    /// Число с единицей, если других слов не нашлось.
    pub fn shown(&self) -> String {
        match self.value {
            _ if !self.words.is_empty() => self.words.clone(),
            Some(value) => format!("{} {}", number(value), self.unit)
                .trim_end()
                .to_owned(),
            None => "?".to_owned(),
        }
    }
}

/// Три знака после запятой, без лишних нулей.
pub fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    // Крошечное отрицательное число округляется в «-0».
    if short == "-0" { "0" } else { short }.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_paints_only_what_is_known() {
        let row = |value| Row::measured("late", "опоздало", value, "блоков");
        assert_eq!(row(0.0).at_most(0.0, "").verdict, Verdict::Fine);
        assert_eq!(row(1.0).at_most(0.0, "").verdict, Verdict::Red);
        assert_eq!(row(1.0).at_least(2.0, "").verdict, Verdict::Red);
        assert_eq!(row(2.0).exactly(2.0, "").verdict, Verdict::Fine);
        assert_eq!(row(3.0).exactly(2.0, "").verdict, Verdict::Red);
        assert_eq!(row(f64::NAN).at_most(1.0, "").verdict, Verdict::Red);
        let unknown = Row::unknown("server", "буферы сервера звука", "их не видно");
        assert_eq!(unknown.at_most(0.0, "").verdict, Verdict::NotJudged);
    }

    #[test]
    fn numbers_are_short() {
        let shown: Vec<_> = [2.0, 0.125, 1.0 / 3.0, -0.0001].map(number).into();
        assert_eq!(shown, ["2", "0.125", "0.333", "0"]);
    }
}
