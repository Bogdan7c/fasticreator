//! Что в таблице не так. Чинить молча нельзя: человек увидел бы не те числа и не узнал бы об этом.
use crate::number::NumberReader;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

/// Поимённо называют столько строк, остальные считают.
const NAMED_ROWS: usize = 5;

/// Странность, с которой таблицу всё же прочитали. Строки нумеруются с нуля.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Oddity {
    /// Кавычку открыли и не закрыли: она проглотила бы весь остаток файла.
    UnclosedQuote,
    /// В этих строках не столько ячеек, сколько в остальных: лишняя запятая сдвигает числа в чужую колонку.
    UnevenRows(Vec<usize>),
    /// Первая строка похожа на данные, поэтому именами она не стала.
    NoNames,
    /// Таблица больше предела, и конец не поместился.
    RowsCut {
        kept: usize,
        all: usize,
    },
    ColumnsCut {
        kept: usize,
        all: usize,
    },
    /// Слишком длинные ячейки обрезаны.
    CellsCut(usize),
    /// В этих строках вместо значения ошибка электронной таблицы: `#REF!`, `#N/A`.
    Errors(Vec<usize>),
    /// Часть букв не прочиталась: файл повреждён или в странной кодировке.
    LostLetters,
}

impl fmt::Display for Oddity {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnclosedQuote => out.write_str(
                "A quote is opened and never closed, so all quotes were read as plain letters",
            ),
            Self::UnevenRows(rows) => write!(
                out,
                "{}: not as many cells as in the others, check the commas",
                named_rows(rows)
            ),
            Self::NoNames => {
                out.write_str("The first row looks like data, so the columns were named for you")
            }
            Self::RowsCut { kept, all } => {
                write!(
                    out,
                    "The table is too large: {kept} rows of {all} were read"
                )
            }
            Self::ColumnsCut { kept, all } => {
                write!(
                    out,
                    "The table is too wide: {kept} columns of {all} were read"
                )
            }
            Self::CellsCut(1) => out.write_str("1 cell is too long and was cut"),
            Self::CellsCut(count) => write!(out, "{count} cells are too long and were cut"),
            Self::Errors(rows) => write!(
                out,
                "{}: an error of the spreadsheet instead of a value",
                named_rows(rows)
            ),
            Self::LostLetters => out.write_str(
                "Some letters could not be read. Save the file as CSV UTF-8 and try again",
            ),
        }
    }
}

/// «Row 3», «Rows 3, 7 and 12 more». Номера на входе — с нуля, как в [`crate::Sheet`].
pub fn named_rows(rows: &[usize]) -> String {
    let numbers = rows.iter().take(NAMED_ROWS);
    let numbers: Vec<_> = numbers.map(|row| (row + 1).to_string()).collect();
    let word = if rows.len() == 1 { "Row" } else { "Rows" };
    let rest = match rows.len().saturating_sub(NAMED_ROWS) {
        0 => String::new(),
        rest => format!(" and {rest} more"),
    };
    format!("{word} {}{rest}", numbers.join(", "))
}

/// Ошибка, которую электронная таблица пишет вместо значения. Решётки подряд — число, не влезшее в колонку.
pub fn is_error(cell: &str) -> bool {
    const ERRORS: [&str; 11] = [
        "REF!",
        "N/A",
        "VALUE!",
        "DIV/0!",
        "NAME?",
        "NUM!",
        "NULL!",
        "ERROR!",
        "SPILL!",
        "CALC!",
        "GETTING_DATA",
    ];
    let Some(error) = cell.trim().strip_prefix('#') else {
        return false;
    };
    let is_hidden_number = error.len() >= 2 && error.bytes().all(|sign| sign == b'#');
    is_hidden_number || ERRORS.contains(&error.to_uppercase().as_str())
}

/// Строки, в которых ячеек не столько, сколько в большинстве. Первая строка — имена, она не в счёт.
pub(crate) fn uneven(rows: &[Vec<String>]) -> Vec<usize> {
    let mut widths = BTreeMap::<usize, usize>::new();
    for row in rows {
        *widths.entry(row.len()).or_default() += 1;
    }
    // При равном счёте прав тот, кто шире: имена колонок чаще всего полные.
    let usual = widths
        .into_iter()
        .max_by_key(|(width, count)| (*count, *width));
    let usual = usual.map_or(0, |(width, _)| width);
    let data = rows.iter().skip(1).enumerate();
    data.filter(|(_, row)| row.len() != usual)
        .map(|(row, _)| row)
        .collect()
}

/// Похожа ли первая строка на данные: над колонками чисел в ней стоят числа. Годы и номера по порядку — это
/// всё-таки имена.
pub(crate) fn lacks_names(rows: &[Vec<String>]) -> bool {
    let Some((first, data)) = rows.split_first().filter(|(_, data)| !data.is_empty()) else {
        return false;
    };
    let column = |column: usize| {
        let cells = data.iter().filter_map(move |row| row.get(column));
        cells.map(String::as_str).filter(|cell| !cell.is_empty())
    };
    let mut names = Vec::new();
    for (index, name) in first.iter().enumerate() {
        let reader = NumberReader::of(column(index));
        let numbers = column(index)
            .filter(|cell| reader.read(cell).is_some())
            .count();
        if numbers > 0 && numbers * 2 >= column(index).count() {
            match reader.read(name) {
                Some(value) => names.push(value),
                None => return false,
            }
        }
    }
    let is_year = |value: &f64| value.fract() == 0.0 && (1900.0..=2100.0).contains(value);
    let step = names.get(1).map(|second| second - names[0]);
    let goes_evenly = step
        .is_some_and(|step| step != 0.0 && names.windows(2).all(|pair| pair[1] - pair[0] == step));
    !names.is_empty() && !goes_evenly && !names.iter().all(is_year)
}
