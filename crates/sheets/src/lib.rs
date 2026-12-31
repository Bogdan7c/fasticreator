//! Таблицы для диаграмм и роликов «по строке»: чтение файлов и вставленных ячеек, числа и их запись.
//!
//! Крейт не знает ни про монтаж, ни про окно, ни про диск: на входе байты или текст, на выходе — ячейки.
mod names;
mod number;
mod oddity;
mod read;
mod sheet;
mod unclosed;
mod write;

pub use names::{EXTENSIONS, is_table, is_workbook};
pub use number::{DecimalMark, FoundNumber, NumberReader, Reading, find_number};
pub use oddity::{Oddity, is_error, named_rows};
pub use read::{ReadError, ReadSheet, read_cells, read_file, read_grid};
pub use sheet::{MOST_CELLS, MOST_COLUMNS, Sheet};
pub use write::{Decimals, Grouping, NumberFormat, ShortNames};
