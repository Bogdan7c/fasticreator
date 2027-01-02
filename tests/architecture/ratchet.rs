//! Храповик: всё, что правила нашли, обязано быть записано с числом и причиной, и список при этом свежий: новое место и строка, которой уже нечему
//! соответствовать, одинаково роняют проверку.
//!
//! Списков два. В `exceptions.txt` лежат нарушения: каждое однажды уйдёт, и назван шаг, который его уберёт. В `lawful.txt` — законные места, которые останутся: кто и чем
//! вправе заменить или убрать файл и где закрытие канала замечает кто-то другой.

use super::{Problem, channels, irreversible};
use anyhow::{Context, Result};
use std::{collections::BTreeMap, fs, path::Path};

pub const EXCEPTIONS: &str = "tests/architecture/exceptions.txt";
pub const LAWFUL: &str = "tests/architecture/lawful.txt";

/// Список и чем в нём бывает пятое поле.
struct Ledger {
    path: &'static str,
    /// Здесь ли записывают то, что нашло это правило.
    keeps: fn(rule: &str) -> bool,
    /// Что не так с пятым полем.
    wrong: fn(root: &Path, rule: &str, field: &str) -> Option<String>,
    advice: &'static str,
}

const LEDGERS: &[Ledger] = &[
    Ledger {
        path: EXCEPTIONS,
        keeps: |rule| !is_lawful(rule),
        wrong: |_, _, step| {
            let is_step = step.starts_with("CORE-");
            (!is_step).then(|| "нужен шаг `CORE-…`, который уберёт нарушение".to_owned())
        },
        advice: "Уберите его; исключение — только решением архитектора, строкой в",
    },
    Ledger {
        path: LAWFUL,
        keeps: is_lawful,
        wrong: |root, rule, field| match rule {
            irreversible::RULE => irreversible::wrong_proof(root, field),
            // Долг, который уже взялись чинить, законным не зовут: у него назван шаг.
            _ if field == "—" || field.starts_with("CORE-") => None,
            _ => Some("у этого правила пятое поле — `—` или шаг `CORE-…`".to_owned()),
        },
        advice: "Если это законно, объясните строкой в",
    },
];

fn is_lawful(rule: &str) -> bool {
    [channels::RULE, irreversible::RULE].contains(&rule)
}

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
    for ledger in LEDGERS {
        let own = findings.iter().filter(|own| (ledger.keeps)(own.rule));
        ledger.compare(root, own, problems)?;
    }
    Ok(())
}

impl Ledger {
    fn compare<'a>(
        &self,
        root: &Path,
        findings: impl Iterator<Item = &'a Finding>,
        problems: &mut Vec<Problem>,
    ) -> Result<()> {
        let list = self.path;
        let text =
            fs::read_to_string(root.join(list)).with_context(|| format!("не читается {list}"))?;
        let mut allowed = self.parse(root, &text, problems);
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
                    "новое нарушение: {place} (строки {}). {} {list}",
                    listed(&lines),
                    self.advice
                ),
                Some(entry) if count > entry.count => format!(
                    "новое нарушение: {place} — стало {count} вместо {} (строки {})",
                    entry.count,
                    listed(&lines)
                ),
                Some(entry) if count < entry.count => format!(
                    "список устарел: {place} — осталось {count}, в строке {} файла {list} \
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
                "список устарел: {rule} | {file} | {target} в коде больше нет — удалите строку {} \
                 файла {list}",
                entry.line
            )));
        }
        Ok(())
    }

    fn parse(&self, root: &Path, text: &str, problems: &mut Vec<Problem>) -> BTreeMap<Key, Entry> {
        let list = self.path;
        let mut entries = BTreeMap::new();
        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split('|').map(str::trim).collect();
            let [rule, file, target, count, fifth, reason] = fields.as_slice() else {
                problems.push(problem(format!(
                    "строка {number} файла {list}: нужно шесть полей через `|`"
                )));
                continue;
            };
            let Some(count) = count.parse().ok().filter(|count| *count > 0) else {
                problems.push(problem(format!(
                    "строка {number} файла {list}: число мест — целое больше нуля"
                )));
                continue;
            };
            let no_reason = reason.is_empty().then(|| "нужна причина".to_owned());
            let wrong = (self.wrong)(root, rule, fifth);
            problems.extend(
                no_reason
                    .into_iter()
                    .chain(wrong)
                    .map(|what| problem(format!("строка {number} файла {list}: {what}"))),
            );
            let key = ((*rule).to_owned(), (*file).to_owned(), (*target).to_owned());
            let entry = Entry {
                count,
                line: number,
            };
            if entries.insert(key, entry).is_some() {
                problems.push(problem(format!(
                    "строка {number} файла {list} повторяет уже записанную"
                )));
            }
        }
        entries
    }
}

fn problem(message: String) -> Problem {
    Problem {
        rule: "exceptions",
        message,
    }
}

fn listed(lines: &[u32]) -> String {
    let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
    lines.join(", ")
}
