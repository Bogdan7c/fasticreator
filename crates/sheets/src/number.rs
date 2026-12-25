//! Числа, записанные людьми: «2 950 000», «1,234.5», «$12», «(300)», «45 %».
use crate::oddity::is_error;
use crate::write::{Decimals, Grouping, NumberFormat};
use std::ops::Range;

/// Каким знаком отделена дробная часть.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DecimalMark {
    #[default]
    Dot,
    Comma,
}

impl DecimalMark {
    pub const fn sign(self) -> char {
        match self {
            Self::Dot => '.',
            Self::Comma => ',',
        }
    }

    const fn of(sign: char) -> Option<Self> {
        match sign {
            '.' => Some(Self::Dot),
            ',' => Some(Self::Comma),
            _ => None,
        }
    }
}

/// Число, найденное в тексте, и то, как оно записано: в таком же виде его показывает счётчик.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundNumber {
    pub value: f64,
    /// Где оно в тексте, в байтах.
    pub range: Range<usize>,
    pub format: NumberFormat,
}

/// Что написано в ячейке.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// Это не число, или чисел несколько: «12 March 2026».
    Nothing,
    Number(f64),
    /// «1,234» — это и тысяча с лишним, и единица с дробью. Угадывать нельзя: выбирает человек.
    TwoWays {
        with_dot: f64,
        with_comma: f64,
    },
}

/// Читает числа одной колонки. Одинокая «1,234» двусмысленна, но рядом «7,5» — и ясно, что запятая дробная.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NumberReader {
    /// `None` — колонка не объясняет, что в ней запятая и точка, и каждое число отвечает за себя.
    mark: Option<DecimalMark>,
}

impl NumberReader {
    pub const fn with_mark(mark: DecimalMark) -> Self {
        Self { mark: Some(mark) }
    }

    /// Смотрит, что в этих ячейках запятая и точка. Ячейки, которые спорят друг с другом, ничего не объясняют.
    pub fn of<'a>(cells: impl Iterator<Item = &'a str>) -> Self {
        let mut marks = cells.filter_map(|cell| {
            // Дата или адрес похожи на число, но о записи чисел не говорят.
            let run = longest_run(cell).filter(|_| Self::default().read(cell).is_some())?;
            sure_mark(&cell[run])
        });
        let first = marks.next();
        let agrees = marks.all(|mark| Some(mark) == first);
        Self {
            mark: first.filter(|_| agrees),
        }
    }

    /// Что значит запятая там, где этого не видно ни по числу, ни по его соседям: так ответил человек.
    #[must_use]
    pub fn or_mark(self, mark: Option<DecimalMark>) -> Self {
        Self {
            mark: self.mark.or(mark),
        }
    }

    /// Число ячейки. `None` — его там нет или понять его можно двояко.
    pub fn read(self, cell: &str) -> Option<f64> {
        match self.look(cell) {
            Reading::Number(value) => Some(value),
            Reading::Nothing | Reading::TwoWays { .. } => None,
        }
    }

    pub fn look(self, cell: &str) -> Reading {
        let digits = longest_run(cell.trim()).map(|run| &cell.trim()[run]);
        let is_clear = digits.is_none_or(|digits| {
            let has_mark = digits.contains(|sign| DecimalMark::of(sign).is_some());
            !has_mark || sure_mark(digits).is_some()
        });
        // Ясное число отвечает за себя: в одной таблице бывают и «12,5», и «2,950».
        let mark = if is_clear { None } else { self.mark };
        if is_clear || mark.is_some() {
            return number_in(cell, mark).map_or(Reading::Nothing, Reading::Number);
        }
        let ways = [DecimalMark::Dot, DecimalMark::Comma].map(|mark| number_in(cell, Some(mark)));
        match ways {
            [Some(with_dot), Some(with_comma)] => Reading::TwoWays {
                with_dot,
                with_comma,
            },
            [Some(only), None] | [None, Some(only)] => Reading::Number(only),
            [None, None] => Reading::Nothing,
        }
    }
}

fn number_in(cell: &str, mark: Option<DecimalMark>) -> Option<f64> {
    let cell = cell.trim();
    // «#DIV/0!» — это не ноль.
    if is_error(cell) {
        return None;
    }
    let run = longest_run(cell)?;
    let is_alone = runs(cell).count() == 1;
    let (before, after) = (&cell[..run.start], &cell[run.end..]);
    let value = value_of(&cell[run], mark)? * size_of(after);
    // В бухгалтерии отрицательное пишут в скобках.
    let is_negative = is_minus(before) || before.ends_with('(') && after.starts_with(')');
    // «US$» перед числом — это валюта, а «about» или «Room» — уже слова, и ячейка не число.
    let is_plain = before.chars().filter(|sign| sign.is_alphabetic()).count() <= MOST_LETTERS;
    let is_real = value.abs() <= MOST_VALUE;
    (is_alone && is_plain && is_real).then_some(if is_negative { -value } else { value })
}

/// Дальше считать нечего: это склеившиеся цифры, а не величина, и сумма таких чисел перестала бы быть числом.
const MOST_VALUE: f64 = 1e18;
/// Больше букв перед числом у валюты не бывает: «USD».
const MOST_LETTERS: usize = 3;

/// Во сколько раз число больше написанного: «1.4M» — это 1 400 000, а не 1.4.
fn size_of(after: &str) -> f64 {
    // Одиночная буква через пробел — единица измерения: «300 K» это кельвины.
    let word = |text: &str| -> String {
        text.chars()
            .take_while(|sign| sign.is_alphabetic())
            .collect()
    };
    match word(after).as_str() {
        "k" | "K" => return 1e3,
        "M" => return 1e6,
        "B" => return 1e9,
        "T" => return 1e12,
        _ => {}
    }
    match word(after.trim_start()).to_lowercase().as_str() {
        "thousand" | "thousands" | "тыс" => 1e3,
        "mln" | "mn" | "million" | "millions" | "млн" => 1e6,
        "bn" | "bln" | "billion" | "billions" | "млрд" => 1e9,
        "tn" | "trillion" | "trillions" | "трлн" => 1e12,
        _ => 1.0,
    }
}

/// Самое длинное число текста. Из «Top 5: 12 500 people» это 12 500.
pub fn find_number(text: &str) -> Option<FoundNumber> {
    let run = longest_run(text)?;
    let digits = &text[run.clone()];
    let mark = sure_mark(digits).or_else(|| usual_mark(digits));
    let value = value_of(digits, mark)?;
    let fraction = mark.and_then(|mark| digits.rsplit_once(mark.sign()));
    let decimals = fraction.map_or(0, |(_, fraction)| fraction.len());
    let whole = fraction.map_or(digits, |(whole, _)| whole);
    let grouping = whole.chars().find_map(Grouping::of);
    let before = &text[..run.start];
    let minus = if is_minus(before) {
        before.chars().next_back().map_or(0, char::len_utf8)
    } else {
        0
    };
    Some(FoundNumber {
        value: if minus > 0 { -value } else { value },
        range: run.start - minus..run.end,
        format: NumberFormat {
            grouping: grouping.unwrap_or(Grouping::Nothing),
            mark: mark.unwrap_or_default(),
            decimals: Decimals::Exactly(u8::try_from(decimals).unwrap_or(u8::MAX)),
            ..NumberFormat::default()
        },
    })
}

/// Минус перед числом. Дефис внутри слова или диапазона «2024-2026» минусом не считается.
fn is_minus(before: &str) -> bool {
    let mut signs = before.chars().rev();
    let is_sign = matches!(signs.next(), Some('-' | '−'));
    is_sign && signs.next().is_none_or(|sign| !sign.is_alphanumeric())
}

fn longest_run(text: &str) -> Option<Range<usize>> {
    let digits = |run: &Range<usize>| text[run.clone()].bytes().filter(u8::is_ascii_digit).count();
    // `reduce`, а не `max_by_key`: из равных нужно первое.
    runs(text).reduce(|best, next| {
        if digits(&next) > digits(&best) {
            next
        } else {
            best
        }
    })
}

/// Куски текста, похожие на числа: цифры и разделители между ними.
fn runs(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        let start = from + text[from..].find(|sign: char| sign.is_ascii_digit())?;
        let mut end = start;
        while let Some(sign) = text[end..].chars().next() {
            let next = end + sign.len_utf8();
            let digits = digits_at(&text[next..]);
            let goes_on = sign.is_ascii_digit()
                || matches!(sign, '.' | ',') && digits > 0
                // Пробелом отделяют только тройки: в «5 12» это два числа.
                || Grouping::of(sign).is_some() && digits == 3;
            if !goes_on {
                break;
            }
            end = next;
        }
        from = end;
        Some(start..end)
    })
}

/// Сколько цифр подряд стоит в начале.
fn digits_at(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// Дробный знак, если он виден наверняка.
fn sure_mark(run: &str) -> Option<DecimalMark> {
    let (last, sign) = run
        .char_indices()
        .rfind(|(_, sign)| matches!(sign, '.' | ','))?;
    let count = run.matches(sign).count();
    if count > 1 {
        // «1.234.567»: повторённый знак делит тройки, а дробным будет другой.
        return DecimalMark::of(if sign == '.' { ',' } else { '.' });
    }
    let has_other_groups = run[..last].contains(|sign: char| Grouping::of(sign).is_some());
    let is_triple = run.len() - last - 1 == 3;
    // Перед тысячами стоит не больше трёх цифр: в «1234,567» запятая дробная.
    let is_long = last > 3;
    (has_other_groups || !is_triple || is_long || run.starts_with('0'))
        .then(|| DecimalMark::of(sign))?
}

/// Одинокий знак перед тремя цифрами: «1,234» — это тысяча, а «1.234» — дробь.
fn usual_mark(run: &str) -> Option<DecimalMark> {
    run.contains('.').then_some(DecimalMark::Dot)
}

/// Разделены ли тройки как положено. «24.12.2026» и «192.168.1.1» — не числа, хотя состоят из цифр и точек.
fn is_grouped_right(run: &str, mark: Option<DecimalMark>) -> bool {
    let whole = match mark.and_then(|mark| run.split_once(mark.sign())) {
        // После дробного знака других уже не бывает.
        Some((_, fraction)) if !fraction.bytes().all(|sign| sign.is_ascii_digit()) => return false,
        Some((whole, _)) => whole,
        None => run,
    };
    let groups: Vec<usize> = whole
        .split(|sign: char| Grouping::of(sign).is_some())
        .map(str::len)
        .collect();
    match groups.as_slice() {
        [_] => true,
        // В Индии группы по две цифры, но последняя и там тройка: «12,34,567».
        [first, middle @ .., last] => {
            let is_group = |size: &usize| (2..=3).contains(size);
            (1..=3).contains(first) && middle.iter().all(is_group) && *last == 3
        }
        [] => false,
    }
}

fn value_of(run: &str, mark: Option<DecimalMark>) -> Option<f64> {
    let mark = mark.or_else(|| sure_mark(run)).or_else(|| usual_mark(run));
    if !is_grouped_right(run, mark) {
        return None;
    }
    let plain: String = run
        .chars()
        .filter_map(|sign| match sign {
            digit if digit.is_ascii_digit() => Some(digit),
            sign if DecimalMark::of(sign).is_some() && DecimalMark::of(sign) == mark => Some('.'),
            _ => None,
        })
        .collect();
    plain.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_write_numbers_in_many_ways() {
        let reader = NumberReader::default();
        for (cell, value) in [
            ("2 950 000", 2_950_000.0),
            ("2\u{a0}950\u{a0}000", 2_950_000.0),
            ("1,234,567.89", 1_234_567.89),
            ("1.234.567,89", 1_234_567.89),
            ("1.234.567", 1_234_567.0),
            ("1'234'567", 1_234_567.0),
            ("1 234,56", 1_234.56),
            ("1\u{a0}234,56", 1_234.56),
            ("1\u{202f}234,56", 1_234.56),
            ("1\u{2009}234,56", 1_234.56),
            ("1 234.56", 1_234.56),
            ("−1\u{a0}234,56 ₴", -1_234.56),
            ("1234,567", 1_234.567),
            ("12\u{a0}345\u{a0}678,9", 12_345_678.9),
            ("0,125", 0.125),
            ("12,5", 12.5),
            ("$12", 12.0),
            ("45 %", 45.0),
            ("−7", -7.0),
            ("(300)", -300.0),
            ("  8 ", 8.0),
            ("1.4M", 1_400_000.0),
            ("$2.5B", 2_500_000_000.0),
            ("12k", 12_000.0),
            ("−1,5 млн", -1_500_000.0),
            ("3 million people", 3_000_000.0),
            ("5 km", 5.0),
            ("180 m", 180.0),
            ("300 K", 300.0),
            ("USD 40", 40.0),
            ("12,34,567", 1_234_567.0),
        ] {
            assert_eq!(reader.read(cell), Some(value), "{cell}");
        }
        for cell in [
            "",
            "none",
            "12 March 2026",
            "2024-2026",
            "5 12",
            "about 1.4M",
            "Room 5",
            "24.12.2026",
            "24.12.26",
            "192.168.1.1",
            "1,2,3",
            "#DIV/0!",
            "2024 123",
            "99999999999999999999999",
        ] {
            assert_eq!(reader.read(cell), None, "{cell}");
        }
    }

    /// Двоякое число не угадывают: оно остаётся человеку вместе с обоими значениями.
    #[test]
    fn a_number_with_two_meanings_is_not_guessed() {
        let reader = NumberReader::default();
        for (cell, with_dot, with_comma) in [
            ("1,234", 1_234.0, 1.234),
            ("1.234", 1.234, 1_234.0),
            ("$717,000", 717_000.0, 717.0),
            ("-12.500", -12.5, -12_500.0),
        ] {
            let two = Reading::TwoWays {
                with_dot,
                with_comma,
            };
            assert_eq!(reader.look(cell), two, "{cell}");
            assert_eq!(reader.read(cell), None, "{cell}");
        }
        // Выбор человека снимает вопрос.
        let chosen = NumberReader::with_mark(DecimalMark::Comma);
        assert_eq!(chosen.look("1,234"), Reading::Number(1.234));
        // Ответ человека не трогает того, что и так ясно, и не спорит с соседями по колонке.
        let answered = NumberReader::default().or_mark(Some(DecimalMark::Dot));
        assert_eq!(answered.read("2,950"), Some(2_950.0));
        assert_eq!(answered.read("12,5"), Some(12.5));
        let shares =
            NumberReader::of(["7,25", "1,234"].into_iter()).or_mark(Some(DecimalMark::Dot));
        assert_eq!(shares.read("1,234"), Some(1.234));
        // Соседи спорят: сами по себе ясные числа читаются, двоякое — нет.
        let mixed = NumberReader::of(["1.5", "2,5", "1,234"].into_iter());
        assert_eq!(mixed.read("1.5"), Some(1.5));
        assert_eq!(mixed.read("2,5"), Some(2.5));
        assert_eq!(mixed.read("1,234"), None);
        // Дата с точками о дробях не говорит.
        let dated = NumberReader::of(["24.12.2026", "1.234"].into_iter());
        assert_eq!(dated.read("1.234"), None);
    }

    /// Соседние ячейки объясняют двусмысленную.
    #[test]
    fn a_column_tells_what_its_comma_means() {
        let reader = NumberReader::of(["1,234", "7,5"].into_iter());
        assert_eq!(reader.read("1,234"), Some(1.234));
        let reader = NumberReader::of(["1.234", "12.500.000"].into_iter());
        assert_eq!(reader.read("1.234"), Some(1_234.0));
        let reader = NumberReader::with_mark(DecimalMark::Comma);
        assert_eq!(reader.read("1.234"), Some(1_234.0));
    }

    /// Счётчик показывает число так, как его записали.
    #[test]
    fn a_number_in_a_text_keeps_its_look() {
        for text in [
            "12 500",
            "Top 5: 12 500 people",
            "$1,234,567.80",
            "-3.5 °C",
            "Up 45%",
            "1.234.567,8",
            "2\u{a0}950\u{a0}000",
        ] {
            let found = find_number(text).unwrap();
            let shown = found.format.show(found.value);
            assert_eq!(shown, text[found.range.clone()], "{text}");
        }
        assert_eq!(find_number("Top 5: 12 500 people").unwrap().value, 12_500.0);
        assert_eq!(find_number("no digits"), None);
    }
}
