//! Файл или вставленный текст → ячейки. Кодировку и разделитель человек не выбирает: их видно по самому тексту.
use crate::{
    oddity::{Oddity, is_error, lacks_names, uneven},
    sheet::{MOST_COLUMNS, Sheet, is_too_long, most_rows},
    unclosed::has_open_quote,
};
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use std::fmt;

/// Чем бывают разделены ячейки. Excel в странах с запятой в дробях пишет точку с запятой, а копирует табуляцией.
const DELIMITERS: [u8; 4] = *b"\t;,|";
/// Сколько строк хватает, чтобы понять разделитель.
const LOOKED_ROWS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// В файле нет ни одной ячейки.
    Empty,
    /// Это не текст: например, книга Excel.
    NotText,
    /// Вместо таблицы скачалась страница сайта: так бывает, если доступ к ней закрыт.
    WebPage,
}

/// Таблица и всё, что в ней показалось странным.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadSheet {
    pub sheet: Sheet,
    pub oddities: Vec<Oddity>,
}

impl fmt::Display for ReadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Empty => "there are no cells in it",
            Self::NotText => "it is not a text table. In Excel choose Save as → CSV",
            Self::WebPage => {
                "it is a web page, not a table. Check that the link opens for everyone"
            }
        })
    }
}

impl std::error::Error for ReadError {}

/// Читает файл CSV. Первая строка — имена колонок.
pub fn read_file(bytes: &[u8]) -> Result<ReadSheet, ReadError> {
    let text = decoded(bytes)?;
    if is_garbage(&text) {
        return Err(ReadError::NotText);
    }
    let start = text
        .trim_start()
        .get(..15)
        .unwrap_or_default()
        .to_lowercase();
    if start.starts_with("<!doctype html") || start.starts_with("<html") {
        return Err(ReadError::WebPage);
    }
    read_cells(&text)
}

/// Управляющих знаков в тексте почти не бывает, а в чужом формате их полно.
fn is_garbage(text: &str) -> bool {
    let strange = |sign: &char| sign.is_control() && !matches!(sign, '\n' | '\r' | '\t');
    let looked = text.chars().take(4096);
    let count = looked.clone().filter(strange).count();
    count * 50 > looked.count()
}

/// Ячейки вставленного текста как есть, без имён колонок: их кладут внутрь готовой таблицы.
pub fn read_grid(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    rows_of(text, delimiter_of(text), Quotes::Wrap, usize::MAX)
}

/// Читает текст, скопированный из Excel, Google Sheets или файла.
pub fn read_cells(text: &str) -> Result<ReadSheet, ReadError> {
    let text = text.trim_start_matches('\u{feff}');
    // Excel иногда сам называет разделитель первой строкой.
    let (named, text) = named_delimiter(text);
    let delimiter = named.unwrap_or_else(|| delimiter_of(text));
    let mut oddities = Vec::new();
    let quotes = if has_open_quote(text, delimiter) {
        oddities.push(Oddity::UnclosedQuote);
        Quotes::AreLetters
    } else {
        Quotes::Wrap
    };
    let rows = rows_of(text, delimiter, quotes, usize::MAX);
    if rows.is_empty() {
        return Err(ReadError::Empty);
    }
    if text.contains(char::REPLACEMENT_CHARACTER) {
        oddities.push(Oddity::LostLetters);
    }
    let odd_rows = uneven(&rows);
    let long = rows
        .iter()
        .flatten()
        .filter(|cell| is_too_long(cell))
        .count();
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let has_names = !lacks_names(&rows);
    // Без имён первая строка тоже данные, и номера остальных сдвигаются на неё.
    let shift = usize::from(!has_names);
    let all = rows.len() - 1 + shift;
    let sheet = if has_names {
        Sheet::with_names_from_first_row(rows)
    } else {
        oddities.push(Oddity::NoNames);
        Sheet::new(Vec::new(), rows)
    };
    if !odd_rows.is_empty() {
        let rows = odd_rows.into_iter().map(|row| row + shift);
        oddities.push(Oddity::UnevenRows(rows.collect()));
    }
    let broken = sheet.rows().iter().enumerate();
    let broken = broken.filter(|(_, row)| row.iter().any(|cell| is_error(cell)));
    let broken: Vec<_> = broken.map(|(row, _)| row).collect();
    if !broken.is_empty() {
        oddities.push(Oddity::Errors(broken));
    }
    if long > 0 {
        oddities.push(Oddity::CellsCut(long));
    }
    if width > MOST_COLUMNS {
        let kept = MOST_COLUMNS;
        oddities.push(Oddity::ColumnsCut { kept, all: width });
    }
    if all > most_rows(width) {
        let kept = sheet.rows().len();
        oddities.push(Oddity::RowsCut { kept, all });
    }
    Ok(ReadSheet { sheet, oddities })
}

fn decoded(bytes: &[u8]) -> Result<String, ReadError> {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return Ok(encoding.decode(bytes).0.into_owned());
    }
    // Нулевых байтов в тексте без метки не бывает.
    if bytes.contains(&0) {
        return Err(ReadError::NotText);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.to_owned());
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let encoding = detector.guess(None, Utf8Detection::Deny);
    Ok(encoding.decode_without_bom_handling(bytes).0.into_owned())
}

/// Строка `sep=;` в начале файла.
fn named_delimiter(text: &str) -> (Option<u8>, &str) {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let named = first.trim_end_matches('\r').strip_prefix("sep=");
    match named.map(str::as_bytes) {
        Some([delimiter]) => (Some(*delimiter), rest),
        _ => (None, text),
    }
}

/// Верный разделитель делит строки на одинаковое число ячеек, и ячеек этих больше одной.
fn delimiter_of(text: &str) -> u8 {
    let score = |delimiter: u8| {
        let rows = rows_of(text, delimiter, Quotes::Wrap, LOOKED_ROWS);
        let width = rows.first().map_or(0, Vec::len);
        let alike = rows.iter().filter(|row| row.len() == width).count();
        // Доля одинаковых строк важнее числа колонок: запятая внутри слов делит их как попало.
        let share = alike * 100 / rows.len().max(1);
        (width > 1).then_some((share, width))
    };
    let known = DELIMITERS
        .into_iter()
        .filter_map(|delimiter| Some((score(delimiter)?, delimiter)));
    // При равном счёте выигрывает тот, что раньше в списке.
    let best = known.reduce(|best, next| if next.0 > best.0 { next } else { best });
    best.map_or(b',', |(_, delimiter)| delimiter)
}

/// Что значат кавычки в тексте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quotes {
    /// Обнимают ячейку, в которой есть разделитель или перенос строки.
    Wrap,
    AreLetters,
}

/// Непустые строки таблицы.
fn rows_of(text: &str, delimiter: u8, quotes: Quotes, most: usize) -> Vec<Vec<String>> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .quoting(quotes == Quotes::Wrap)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let records = reader.records().map_while(Result::ok);
    let rows = records.map(|record| record.iter().map(str::to_owned).collect::<Vec<_>>());
    rows.filter(|row| row.iter().any(|cell| !cell.is_empty()))
        .take(most)
        .collect()
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
