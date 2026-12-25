//! Слова о таблицах.
use std::path::Path;

pub(crate) const NO_TABLES: &str = "Tables cannot be read right now. Restart the editor.";
pub(crate) const PASTE_IS_NOT_CELLS: &str = "There are no cells to paste.";
pub(crate) const CHART_HAS_SAMPLE: &str =
    "The chart shows a sample table. Open it in the inspector to type your own numbers.";
pub(crate) const TABLE_IS_OPEN: &str =
    "The table is in the Media library. Click a cell to edit it.";
pub(crate) const TABLE_FOLLOWS_FILE: &str =
    "The table is in the Media library and follows its file. Turn that off to edit it here.";

pub(crate) fn unreadable_table(path: &Path, problem: &str) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{} was not imported: {problem}.", name.to_string_lossy())
}

pub(crate) fn table_updated(name: &str, rows: usize) -> String {
    let rows = if rows == 1 {
        "1 row".to_owned()
    } else {
        format!("{rows} rows")
    };
    format!("{name} was updated from its file: {rows}.")
}
