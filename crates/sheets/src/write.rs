//! Как записать число: тройки, дробная часть, «1.2M», слова до и после.
use crate::number::DecimalMark;

/// Чем разделены тысячи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Nothing,
    /// Знак между тройками: пробел любой ширины, запятая, точка, апостроф.
    By(char),
}

impl Grouping {
    /// Неразрывный пробел: число не переносится посередине.
    pub const SPACE: Self = Self::By('\u{a0}');

    pub(crate) fn of(sign: char) -> Option<Self> {
        let is_grouping = matches!(
            sign,
            ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}' | '.' | ',' | '\'' | '’'
        );
        is_grouping.then_some(Self::By(sign))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Decimals {
    /// Сколько есть у числа, но не больше двух.
    #[default]
    AsNeeded,
    Exactly(u8),
}

/// Как коротко зовут тысячи, миллионы и миллиарды.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortNames(pub [String; 3]);

impl ShortNames {
    pub fn latin() -> Self {
        Self(["K", "M", "B"].map(str::to_owned))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NumberFormat {
    pub grouping: Grouping,
    pub mark: DecimalMark,
    pub decimals: Decimals,
    /// «1.2M» вместо «1 200 000».
    pub short: Option<ShortNames>,
    pub before: String,
    pub after: String,
}

impl Default for NumberFormat {
    fn default() -> Self {
        Self {
            grouping: Grouping::SPACE,
            mark: DecimalMark::Dot,
            decimals: Decimals::AsNeeded,
            short: None,
            before: String::new(),
            after: String::new(),
        }
    }
}

/// Точнее `f64` десятичных знаков не хранит, а длинный хвост нулей ничего не говорит.
const MOST_DECIMALS: u8 = 9;

impl NumberFormat {
    pub fn show(&self, value: f64) -> String {
        let value = if value.is_finite() { value } else { 0.0 };
        let (value, name) = self.shortened(value);
        let mut digits = match self.decimals {
            Decimals::Exactly(count) => {
                let count = usize::from(count.min(MOST_DECIMALS));
                format!("{:.count$}", value.abs())
            }
            Decimals::AsNeeded => {
                // Десятые у короткой записи, сотые у полной: дальше глаз не читает.
                let count = if name.is_empty() { 2 } else { 1 };
                let digits = format!("{:.count$}", value.abs());
                digits
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            }
        };
        let fraction = digits.find('.').map(|dot| digits.split_off(dot + 1));
        let whole = digits.trim_end_matches('.');
        // «-0» — это просто ноль.
        let is_zero = |digits: &str| digits.bytes().all(|digit| digit == b'0');
        let is_nothing = is_zero(whole) && fraction.as_deref().is_none_or(is_zero);
        let mut shown = self.before.clone();
        if value < 0.0 && !is_nothing {
            shown.push('-');
        }
        self.push_grouped(whole, &mut shown);
        if let Some(fraction) = fraction {
            shown.push(self.mark.sign());
            shown.push_str(&fraction);
        }
        shown.push_str(name);
        shown.push_str(&self.after);
        shown
    }

    fn shortened(&self, value: f64) -> (f64, &str) {
        let Some(ShortNames(names)) = &self.short else {
            return (value, "");
        };
        // 999 950 округлилось бы в «1000K», поэтому порог чуть ниже круглого.
        let sizes = [1e3, 1e6, 1e9].into_iter().zip(names).rev();
        let mut fitting = sizes.filter(|(size, _)| value.abs() >= size * 0.99995);
        fitting
            .next()
            .map_or((value, ""), |(size, name)| (value / size, name.as_str()))
    }

    fn push_grouped(&self, whole: &str, shown: &mut String) {
        let Grouping::By(sign) = self.grouping else {
            shown.push_str(whole);
            return;
        };
        for (index, digit) in whole.chars().enumerate() {
            if index > 0 && (whole.len() - index).is_multiple_of(3) {
                shown.push(sign);
            }
            shown.push(digit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_grouped_as_asked() {
        let show = |grouping, value| {
            let format = NumberFormat {
                grouping,
                ..NumberFormat::default()
            };
            format.show(value)
        };
        assert_eq!(show(Grouping::By(' '), 1_234_567.0), "1 234 567");
        assert_eq!(show(Grouping::By(','), 1_234.5), "1,234.5");
        assert_eq!(show(Grouping::Nothing, 1_234_567.0), "1234567");
        assert_eq!(show(Grouping::By(' '), 999.0), "999");
        assert_eq!(show(Grouping::By(' '), -1_000.0), "-1 000");
        assert_eq!(show(Grouping::SPACE, -0.001), "0", "минус ноль");
        assert_eq!(show(Grouping::SPACE, f64::NAN), "0");
    }

    #[test]
    fn a_short_number_has_a_name_and_words_around() {
        let format = NumberFormat {
            short: Some(ShortNames::latin()),
            before: "$".to_owned(),
            after: " a year".to_owned(),
            ..NumberFormat::default()
        };
        for (value, shown) in [
            (999.0, "$999 a year"),
            (1_250.0, "$1.2K a year"),
            (2_950_000.0, "$3M a year"),
            (999_960.0, "$1M a year"),
            (7.0e9, "$7B a year"),
        ] {
            assert_eq!(format.show(value), shown);
        }
        let exact = NumberFormat {
            decimals: Decimals::Exactly(2),
            mark: DecimalMark::Comma,
            ..format
        };
        assert_eq!(exact.show(2_950_000.0), "$2,95M a year");
    }
}
