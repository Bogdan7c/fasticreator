//! Таблицы для диаграмм и роликов «по строке»: чтение файлов и вставленных ячеек, числа и их запись.
//!
//! Крейт не знает ни про монтаж, ни про окно, ни про диск: на входе байты или текст, на выходе — ячейки.
mod number;
mod read;
mod sheet;
mod write;

pub use number::{DecimalMark, FoundNumber, NumberReader, find_number};
pub use read::{ReadError, read_cells, read_file, read_grid};
pub use sheet::{MOST_CELLS, MOST_COLUMNS, Sheet};
pub use write::{Decimals, Grouping, NumberFormat, ShortNames};
