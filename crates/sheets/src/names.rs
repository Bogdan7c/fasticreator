//! Какие файлы становятся таблицами, судя по имени. Диска здесь нет.
use std::path::Path;

/// Расширения файлов, которые читаются.
pub const EXTENSIONS: [&str; 2] = ["csv", "tsv"];
/// Книги электронных таблиц. Не настройка: это названия чужих форматов.
const WORKBOOKS: [&str; 5] = ["xlsx", "xlsm", "xls", "ods", "numbers"];

/// Таблица ли это. Книги Excel и других программ тоже сюда: их не читаем, зато знаем, что посоветовать.
pub fn is_table(path: &Path) -> bool {
    has_extension(path, &EXTENSIONS) || is_workbook(path)
}

pub fn is_workbook(path: &Path) -> bool {
    has_extension(path, &WORKBOOKS)
}

fn has_extension(path: &Path, known: &[&str]) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|own| known.iter().any(|known| own.eq_ignore_ascii_case(known)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_known_by_its_name() {
        for name in ["a.csv", "a.TSV", "Book.XLSX", "a.numbers"] {
            assert!(is_table(Path::new(name)), "{name}");
        }
        assert!(is_workbook(Path::new("Book.XLSX")) && !is_workbook(Path::new("a.csv")));
        for name in ["a.svg", "csv", "a"] {
            assert!(!is_table(Path::new(name)), "{name}");
        }
    }
}
