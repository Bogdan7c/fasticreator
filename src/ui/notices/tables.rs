//! Слова о таблицах.
use std::path::Path;

pub(crate) const NO_TABLES: &str = "Tables cannot be read right now. Restart the editor.";
pub(crate) const PASTE_IS_NOT_CELLS: &str = "There are no cells to paste.";
pub(crate) const TABLE_IS_ODD: &str =
    "The table was read, but some of it looks wrong. See the list above the cells.";
pub(crate) const NUMBERS_TWO_WAYS: &str =
    "The numbers of this table can be read two ways. Choose which one is right.";
pub(crate) const CHART_HAS_SAMPLE: &str =
    "The chart shows a sample table. Open it in the inspector to type your own numbers.";
pub(crate) const TABLE_IS_READY: &str = "The table is in the Media library.";
pub(crate) const TABLE_IS_OPEN: &str =
    "The table is in the Media library. Click a cell to edit it.";
pub(crate) const TABLE_FOLLOWS_FILE: &str =
    "The table is in the Media library and follows its file. Turn that off to edit it here.";

pub(crate) fn unreadable_table(path: &Path, problem: &str) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{} was not imported: {problem}.", name.to_string_lossy())
}

/// Пока файл читали, открыли другую ветку.
pub(crate) fn landed_in_variant(path: &Path, variant: &str) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    format!("{name} went to “{variant}”, where you asked for it.")
}

/// Книгу Excel, OpenDocument или Numbers.
pub(crate) fn workbook(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    format!("{name}: save it as CSV and import that file, or paste its cells into a table.")
}

pub(crate) fn table_updated(name: &str, rows: usize) -> String {
    let rows = if rows == 1 {
        "1 row".to_owned()
    } else {
        format!("{rows} rows")
    };
    format!("{name} was updated from its file: {rows}.")
}

pub(crate) const ROWS_NEED_THE_TIMELINE: &str =
    "Separate videos are made of the whole timeline. Close the graphic first.";

/// Сколько клипов встало и сколько строк пропущено.
pub(crate) fn rows_placed(count: usize, skipped: usize) -> String {
    let clips = if count == 1 { "clip" } else { "clips" };
    match skipped {
        0 => format!("{count} {clips} made, one per row."),
        1 => format!("{count} {clips} made, one per row. 1 row was skipped."),
        _ => format!("{count} {clips} made, one per row. {skipped} rows were skipped."),
    }
}

/// Строк больше, чем разрешено делать за раз.
pub(crate) fn too_many_rows(count: usize, limit: usize) -> String {
    format!(
        "This table would make {count} copies, and the limit is {limit}. Shorten the table or raise most_copies in the settings file."
    )
}
