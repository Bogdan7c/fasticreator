//! Файл или вставленный текст → ячейки. Кодировку и разделитель человек не выбирает: их видно по самому тексту.
use crate::sheet::Sheet;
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
}

impl fmt::Display for ReadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Empty => "there are no cells in it",
            Self::NotText => "it is not a text table. In Excel choose Save as → CSV",
        })
    }
}

impl std::error::Error for ReadError {}

/// Читает файл CSV. Первая строка — имена колонок.
pub fn read_file(bytes: &[u8]) -> Result<Sheet, ReadError> {
    read_cells(&decoded(bytes)?)
}

/// Ячейки вставленного текста как есть, без имён колонок: их кладут внутрь готовой таблицы.
pub fn read_grid(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    rows_of(text, delimiter_of(text), usize::MAX)
}

/// Читает текст, скопированный из Excel, Google Sheets или файла.
pub fn read_cells(text: &str) -> Result<Sheet, ReadError> {
    let text = text.trim_start_matches('\u{feff}');
    // Excel иногда сам называет разделитель первой строкой.
    let (named, text) = named_delimiter(text);
    let delimiter = named.unwrap_or_else(|| delimiter_of(text));
    let rows = rows_of(text, delimiter, usize::MAX);
    if rows.is_empty() {
        return Err(ReadError::Empty);
    }
    Ok(Sheet::with_names_from_first_row(rows))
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
        let rows = rows_of(text, delimiter, LOOKED_ROWS);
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

/// Непустые строки таблицы.
fn rows_of(text: &str, delimiter: u8, most: usize) -> Vec<Vec<String>> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let records = reader.records().map_while(Result::ok);
    let rows = records.map(|record| record.iter().map(str::to_owned).collect::<Vec<_>>());
    rows.filter(|row| row.iter().any(|cell| !cell.is_empty()))
        .take(most)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(sheet: &Sheet) -> String {
        let rows = std::iter::once(sheet.columns()).chain(sheet.rows().iter().map(Vec::as_slice));
        rows.map(|row| row.join("|")).collect::<Vec<_>>().join("/")
    }

    #[test]
    fn the_delimiter_is_seen_in_the_text() {
        for text in [
            "City,People\nKyiv,2950000\n",
            "City;People\r\nKyiv;2950000\r\n",
            "City\tPeople\nKyiv\t2950000",
            "sep=;\nCity;People\nKyiv;2950000",
            "\u{feff}City,People\n\n,\nKyiv, 2950000 \n",
        ] {
            assert_eq!(
                told(&read_cells(text).unwrap()),
                "City|People/Kyiv|2950000",
                "{text:?}"
            );
        }
    }

    /// Запятые в дробях и в тексте разделителем не становятся.
    #[test]
    fn commas_inside_cells_stay_inside() {
        let sheet = read_cells("Name;Share\nTea, black;12,5\nCoffee;7,25").unwrap();
        assert_eq!(told(&sheet), "Name|Share/Tea, black|12,5/Coffee|7,25");
        let sheet = read_cells("Name,Note\nTea,\"hot, \"\"fresh\"\"\nnew line\"").unwrap();
        assert_eq!(sheet.cell(0, 1), "hot, \"fresh\"\nnew line");
    }

    #[test]
    fn a_file_is_read_in_its_own_encoding() {
        let text = "Город;Люди\nКиев;2950000\nОдесса;1010000\n";
        let (old, _, _) = encoding_rs::WINDOWS_1251.encode(text);
        let wide: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        for bytes in [text.as_bytes(), old.as_ref(), wide.as_slice()] {
            let sheet = read_file(bytes).unwrap();
            assert_eq!(told(&sheet), "Город|Люди/Киев|2950000/Одесса|1010000");
        }
    }

    #[test]
    fn what_is_not_a_table_is_refused() {
        assert_eq!(read_file(b"PK\x03\x04\x00\x00"), Err(ReadError::NotText));
        assert_eq!(read_file(b""), Err(ReadError::Empty));
        assert_eq!(read_cells("\n \n"), Err(ReadError::Empty));
        // Одна колонка — тоже таблица.
        assert_eq!(
            told(&read_cells("Name\nAnna\nOleg").unwrap()),
            "Name/Anna/Oleg"
        );
    }
}
