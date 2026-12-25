//! Ячейки с именами колонок.

/// Больше таблица не бывает: каждая ячейка живёт в памяти и в файле проекта. Не настройка, а предохранитель от
/// случайно брошенной выгрузки на гигабайт.
pub const MOST_CELLS: usize = 200_000;
/// Колонки перебирают на экране, поэтому предел у них свой.
pub const MOST_COLUMNS: usize = 256;

/// Длиннее ячейка не бывает: титр в тысячи букв не прочесть, а набирать его пришлось бы каждый кадр.
pub const MOST_LETTERS: usize = 2_000;

/// Сколько строк помещается в таблицу такой ширины.
pub(crate) fn most_rows(width: usize) -> usize {
    MOST_CELLS / width.clamp(1, MOST_COLUMNS)
}

pub(crate) fn is_too_long(cell: &str) -> bool {
    // Букв не больше, чем байтов: короткую ячейку считать не нужно.
    cell.len() > MOST_LETTERS && cell.chars().nth(MOST_LETTERS).is_some()
}

/// Ячейка, какой её можно показать: без невидимых управляющих знаков и не длиннее предела.
fn clean(cell: String) -> String {
    let is_plain = |sign: char| !sign.is_control() || sign == '\n';
    if cell.chars().all(is_plain) && !is_too_long(&cell) {
        return cell;
    }
    let signs = cell
        .chars()
        .map(|sign| if sign == '\t' { ' ' } else { sign });
    signs
        .filter(|sign| is_plain(*sign))
        .take(MOST_LETTERS)
        .collect()
}

/// Прямоугольная таблица: в каждой строке столько ячеек, сколько имён у колонок. Имена не повторяются и не
/// бывают пустыми: по ним колонку находят, даже если в файле её переставили.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Sheet {
    /// Собирает таблицу из строк разной длины: недостающее пусто, безымянные и повторённые колонки получают имя.
    pub fn new(columns: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        let widest = rows.iter().map(Vec::len).max().unwrap_or(0);
        let width = widest.max(columns.len()).min(MOST_COLUMNS);
        let mut names = columns.into_iter();
        let mut sheet = Self::default();
        for _ in 0..width {
            let wanted = names.next().unwrap_or_default();
            let name = sheet.free_name(&wanted);
            sheet.columns.push(name);
        }
        let rows = rows.into_iter().take(most_rows(width));
        let rows = rows.map(|row| {
            let mut row: Vec<String> = row.into_iter().take(width).map(clean).collect();
            row.resize(width, String::new());
            row
        });
        sheet.rows = rows.collect();
        sheet
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn rows(&self) -> &[Vec<String>] {
        &self.rows
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column == name)
    }

    /// Пусто — такой ячейки нет или в ней ничего не написано.
    pub fn cell(&self, row: usize, column: usize) -> &str {
        let cells = self.rows.get(row).and_then(|row| row.get(column));
        cells.map_or("", String::as_str)
    }

    /// Все ячейки колонки сверху вниз.
    pub fn cells_of(&self, column: usize) -> impl Iterator<Item = &str> {
        (0..self.rows.len()).map(move |row| self.cell(row, column))
    }

    /// `false` — такой ячейки нет.
    pub fn write(&mut self, row: usize, column: usize, text: &str) -> bool {
        let cell = self.rows.get_mut(row).and_then(|row| row.get_mut(column));
        cell.map(|cell| *cell = clean(text.to_owned())).is_some()
    }

    /// Кладёт ячейки, начиная с этого места. Чего не хватает, то добавляется. `false` — поместилось не всё.
    pub fn paste(&mut self, row: usize, column: usize, cells: &[Vec<String>]) -> bool {
        let width = cells.iter().map(Vec::len).max().unwrap_or(0);
        while self.columns.len() < column + width && self.add_column("") {}
        while self.rows.len() < row + cells.len() && self.insert_row(self.rows.len()) {}
        let mut fits = true;
        for (down, line) in cells.iter().enumerate() {
            for (right, text) in line.iter().enumerate() {
                fits &= self.write(row + down, column + right, text);
            }
        }
        fits
    }

    /// Новая пустая строка перед строкой `at`. `false` — таблица полна.
    pub fn insert_row(&mut self, at: usize) -> bool {
        let is_full = (self.rows.len() + 1) * self.columns.len() > MOST_CELLS;
        if !is_full {
            let at = at.min(self.rows.len());
            self.rows
                .insert(at, vec![String::new(); self.columns.len()]);
        }
        !is_full
    }

    /// `false` — такой строки нет.
    pub fn remove_row(&mut self, at: usize) -> bool {
        let exists = at < self.rows.len();
        if exists {
            self.rows.remove(at);
        }
        exists
    }

    /// Новая пустая колонка справа. `false` — таблица полна.
    pub fn add_column(&mut self, name: &str) -> bool {
        let cells = self.rows.len() * (self.columns.len() + 1);
        if self.columns.len() >= MOST_COLUMNS || cells > MOST_CELLS {
            return false;
        }
        let name = self.free_name(name);
        self.columns.push(name);
        self.rows.iter_mut().for_each(|row| row.push(String::new()));
        true
    }

    /// `false` — такой колонки нет.
    pub fn remove_column(&mut self, at: usize) -> bool {
        let exists = at < self.columns.len();
        if exists {
            self.columns.remove(at);
            self.rows.iter_mut().for_each(|row| drop(row.remove(at)));
        }
        exists
    }

    /// Даёт колонке имя, которого у других нет. `None` — такой колонки нет.
    pub fn rename_column(&mut self, at: usize, name: &str) -> Option<&str> {
        let before = self.columns.get_mut(at).map(std::mem::take)?;
        let name = if name.trim().is_empty() {
            &before
        } else {
            name
        };
        let name = self.free_name(name);
        self.columns[at] = name;
        Some(&self.columns[at])
    }

    /// Первая строка становится именами колонок.
    pub fn with_names_from_first_row(rows: Vec<Vec<String>>) -> Self {
        let mut rows = rows.into_iter();
        let names = rows.next().unwrap_or_default();
        Self::new(names, rows.collect())
    }

    fn free_name(&self, wanted: &str) -> String {
        // Перенос строки в имени не уместился бы ни в списке, ни в `{Имя}`.
        let wanted = clean(wanted.to_owned());
        let wanted = wanted.split_whitespace().collect::<Vec<_>>().join(" ");
        let base = if wanted.is_empty() {
            format!("Column {}", self.columns.len() + 1)
        } else {
            wanted
        };
        let is_taken = |name: &String| self.columns.contains(name);
        let numbered = (2..).map(|number| format!("{base} {number}"));
        let mut names = std::iter::once(base.clone()).chain(numbered);
        names.find(|name| !is_taken(name)).unwrap_or(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(rows: &[&[&str]]) -> Vec<Vec<String>> {
        let row = |row: &&[&str]| row.iter().map(|cell| (*cell).to_owned()).collect();
        rows.iter().map(row).collect()
    }

    #[test]
    fn a_ragged_table_becomes_whole() {
        let rows = cells(&[&["City", "", "City"], &["Kyiv"], &["Lviv", "1", "2", "3"]]);
        let sheet = Sheet::with_names_from_first_row(rows);
        assert_eq!(sheet.columns(), ["City", "Column 2", "City 2", "Column 4"]);
        assert_eq!(sheet.rows()[0], ["Kyiv", "", "", ""]);
        assert_eq!(sheet.cell(1, 3), "3");
        assert_eq!((sheet.cell(9, 0), sheet.column("Nope")), ("", None));
    }

    #[test]
    fn rows_and_columns_come_and_go() {
        let mut sheet = Sheet::with_names_from_first_row(cells(&[&["A"], &["1"]]));
        assert!(sheet.insert_row(0) && sheet.add_column("A") && sheet.write(0, 1, "x"));
        assert_eq!(sheet.columns(), ["A", "A 2"]);
        assert_eq!(sheet.rows(), cells(&[&["", "x"], &["1", ""]]));
        assert_eq!(sheet.rename_column(1, "A"), Some("A 2"), "чужое имя занято");
        assert_eq!(
            sheet.rename_column(1, "  "),
            Some("A 2"),
            "стёртое имя — отказ"
        );
        assert_eq!(sheet.rename_column(1, "B"), Some("B"));
        assert!(sheet.remove_column(0) && sheet.remove_row(1));
        assert_eq!(sheet.rows(), cells(&[&["x"]]));
        assert!(!sheet.remove_row(5) && !sheet.remove_column(5) && !sheet.write(5, 0, ""));
    }

    #[test]
    fn pasted_cells_make_room_for_themselves() {
        let mut sheet = Sheet::with_names_from_first_row(cells(&[&["A"], &["1"]]));
        assert!(sheet.paste(1, 1, &cells(&[&["x", "y"], &["z"]])));
        assert_eq!(sheet.columns(), ["A", "Column 2", "Column 3"]);
        assert_eq!(
            sheet.rows(),
            cells(&[&["1", "", ""], &["", "x", "y"], &["", "z", ""]])
        );
    }

    #[test]
    fn a_table_has_a_limit() {
        let rows = vec![vec![String::new(); 2]; MOST_CELLS];
        let mut sheet = Sheet::new(Vec::new(), rows);
        assert_eq!(sheet.rows().len() * 2, MOST_CELLS);
        assert!(!sheet.insert_row(0) && !sheet.add_column("more"));
    }
}
