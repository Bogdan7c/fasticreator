//! Отчёт: одна и та же таблица словами для документа и JSON для программы.
use crate::rows::Row;
use serde::Serialize;
use std::fmt::Write as _;

/// Версия записи JSON: кто читает старые замеры, сверяется с ней.
const FORMAT: u32 = 1;

#[derive(Debug, Serialize)]
pub struct Report {
    pub format: u32,
    /// На чём мерили.
    pub machine: Vec<(&'static str, String)>,
    pub sections: Vec<Section>,
}

#[derive(Debug, Serialize)]
pub struct Section {
    pub name: String,
    /// Почему сцена не доиграна или не начата. Пусто — всё в порядке.
    pub trouble: Option<String>,
    pub rows: Vec<Row>,
}

impl Report {
    pub fn new(machine: Vec<(&'static str, String)>) -> Self {
        Self {
            format: FORMAT,
            machine,
            sections: Vec::new(),
        }
    }

    /// Добавляет часть и отдаёт её: печатают сразу, не дожидаясь остальных.
    pub fn add(&mut self, name: impl Into<String>, rows: Result<Vec<Row>, String>) -> &Section {
        let (rows, trouble) = match rows {
            Ok(rows) => (rows, None),
            Err(trouble) => (Vec::new(), Some(trouble)),
        };
        self.sections.push(Section {
            name: name.into(),
            trouble,
            rows,
        });
        &self.sections[self.sections.len() - 1]
    }

    pub fn red(&self) -> usize {
        let rows = self.sections.iter().flat_map(|section| &section.rows);
        rows.filter(|row| row.is_red()).count()
    }

    /// Сцены, которых не было: молчать о них нельзя.
    pub fn troubles(&self) -> usize {
        let sections = self.sections.iter();
        sections.filter(|section| section.trouble.is_some()).count()
    }

    pub fn json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|error| error.to_string())
    }

    /// На чём мерили.
    pub fn heading(&self) -> String {
        let mut text = String::new();
        for (what, value) in &self.machine {
            line(&mut text, format_args!("- {what}: {value}"));
        }
        text
    }
}

impl Section {
    pub fn markdown(&self) -> String {
        let mut text = String::new();
        line(&mut text, format_args!("#### {}\n", self.name));
        if let Some(trouble) = &self.trouble {
            line(&mut text, format_args!("Не измерено: {trouble}."));
            return text;
        }
        line(
            &mut text,
            format_args!("| Что | Сколько | Откуда | Предел | Итог | Пояснение |"),
        );
        line(
            &mut text,
            format_args!("| --- | --- | --- | --- | --- | --- |"),
        );
        for row in &self.rows {
            line(&mut text, format_args!("{}", in_table(row)));
        }
        text
    }
}

fn line(text: &mut String, words: std::fmt::Arguments<'_>) {
    // В строку в памяти запись не срывается.
    let _always_fits = writeln!(text, "{words}");
}

fn in_table(row: &Row) -> String {
    let (limit, why) = match &row.limit {
        Some(limit) => (limit.words.as_str(), limit.why),
        None => ("—", ""),
    };
    let notes: Vec<&str> = [why, &row.note]
        .into_iter()
        .filter(|note| !note.is_empty())
        .collect();
    let cells = [
        row.what.as_str(),
        &row.shown(),
        row.known.told(),
        limit,
        row.verdict.told(),
        &notes.join("; "),
    ];
    let cells = cells.map(|cell| cell.replace('|', "\\|").replace('\n', " "));
    format!("| {} |", cells.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_and_the_json_tell_the_same() {
        let mut report = Report::new(vec![("видеокарта", "проверочная".into())]);
        report.add(
            "сцена",
            Ok(vec![
                Row::measured("late", "опоздало", 2.0, "блоков").at_most(0.0, "их не бывает"),
                Row::unknown("server", "сервер | звука", "не видно"),
            ]),
        );
        report.add("другая", Err("не хватило времени".into()));
        assert_eq!((report.red(), report.troubles()), (1, 1));
        let table: String = report.sections.iter().map(Section::markdown).collect();
        assert_eq!(report.heading(), "- видеокарта: проверочная\n");
        assert!(
            table.contains("| опоздало | 2 блоков | измерено | ≤ 0 | **КРАСНАЯ** | их не бывает |"),
            "{table}"
        );
        assert!(
            table.contains("| сервер \\| звука | ? | неизвестно | — | — | не видно |"),
            "{table}"
        );
        assert!(
            table.contains("Не измерено: не хватило времени."),
            "{table}"
        );
        let json: serde_json::Value = serde_json::from_str(&report.json().unwrap()).unwrap();
        let rows = &json["sections"][0]["rows"];
        assert_eq!(
            (&rows[0]["key"], &rows[0]["value"], &rows[0]["verdict"]),
            (&"late".into(), &2.0.into(), &"red".into())
        );
        assert_eq!(
            (&rows[1]["known"], &rows[1]["value"]),
            (&"unknown".into(), &serde_json::Value::Null)
        );
        assert_eq!(json["sections"][1]["trouble"], "не хватило времени");
    }
}
