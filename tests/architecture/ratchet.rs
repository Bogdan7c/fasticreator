//! Храповик: нынешние нарушения перечислены в `exceptions.txt` с числом, шагом и причиной.
//! Новое нарушение и строка, которой уже нечему соответствовать, одинаково роняют проверку.

use super::Problem;
use anyhow::{Context, Result};
use std::{collections::BTreeMap, fs, path::Path};

pub const EXCEPTIONS: &str = "tests/architecture/exceptions.txt";

/// Одно нарушение в одном месте кода.
pub struct Finding {
    pub rule: &'static str,
    /// Файл от корня репозитория или имя крейта.
    pub file: String,
    pub target: String,
    /// Ноль, если строки нет (зависимость крейта).
    pub line: u32,
}

/// Правило, файл, цель.
type Key = (String, String, String);

struct Entry {
    count: usize,
    line: usize,
}

pub fn compare(root: &Path, findings: &[Finding], problems: &mut Vec<Problem>) -> Result<()> {
    let path = root.join(EXCEPTIONS);
    let text = fs::read_to_string(&path).with_context(|| format!("не читается {EXCEPTIONS}"))?;
    let mut allowed = parse(&text, problems);
    let mut found: BTreeMap<Key, Vec<u32>> = BTreeMap::new();
    for finding in findings {
        let key = (
            finding.rule.to_owned(),
            finding.file.clone(),
            finding.target.clone(),
        );
        found.entry(key).or_default().push(finding.line);
    }
    for (key, lines) in found {
        let (rule, file, target) = &key;
        let count = lines.len();
        let place = format!("{rule} | {file} | {target}");
        let message = match allowed.remove(&key) {
            None => format!(
                "новое нарушение: {place} (строки {}). Уберите его; исключение — только решением \
                 архитектора, строкой в {EXCEPTIONS}",
                list(&lines)
            ),
            Some(entry) if count > entry.count => format!(
                "новое нарушение: {place} — стало {count} вместо {} (строки {})",
                entry.count,
                list(&lines)
            ),
            Some(entry) if count < entry.count => format!(
                "список устарел: {place} — осталось {count}, в строке {} файла {EXCEPTIONS} \
                 записано {}. Уменьшите число",
                entry.line, entry.count
            ),
            Some(_) => continue,
        };
        problems.push(Problem {
            rule: "ratchet",
            message,
        });
    }
    for ((rule, file, target), entry) in allowed {
        problems.push(problem(format!(
            "список устарел: нарушения {rule} | {file} | {target} больше нет — удалите строку {} \
             файла {EXCEPTIONS}",
            entry.line
        )));
    }
    Ok(())
}

fn parse(text: &str, problems: &mut Vec<Problem>) -> BTreeMap<Key, Entry> {
    let mut entries = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        let [rule, file, target, count, step, reason] = fields.as_slice() else {
            problems.push(problem(format!(
                "строка {number} файла {EXCEPTIONS}: нужно шесть полей через `|`"
            )));
            continue;
        };
        let Some(count) = count.parse().ok().filter(|count| *count > 0) else {
            problems.push(problem(format!(
                "строка {number} файла {EXCEPTIONS}: число нарушений — целое больше нуля"
            )));
            continue;
        };
        if !step.starts_with("CORE-") || reason.is_empty() {
            problems.push(problem(format!(
                "строка {number} файла {EXCEPTIONS}: нужны шаг `CORE-…`, который уберёт нарушение, и причина"
            )));
        }
        let key = ((*rule).to_owned(), (*file).to_owned(), (*target).to_owned());
        let entry = Entry {
            count,
            line: number,
        };
        if entries.insert(key, entry).is_some() {
            problems.push(problem(format!(
                "строка {number} файла {EXCEPTIONS} повторяет уже записанную"
            )));
        }
    }
    entries
}

fn problem(message: String) -> Problem {
    Problem {
        rule: "exceptions",
        message,
    }
}

fn list(lines: &[u32]) -> String {
    let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
    lines.join(", ")
}
