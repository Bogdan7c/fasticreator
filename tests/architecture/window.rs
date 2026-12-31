//! Состояние окна и чужие программы: что в окне выбрано, открыто и играет, программа видит и может попросить поменять, а чего
//! просить нельзя, у того названа причина.
//!
//! Стережётся инвентарь (`docs/core/coverage/*.jsonl`), а не код: новую возможность окна туда вписывают руками, и здесь спрашивают,
//! подумали ли о программах. Строка вида `session` обязана назвать просьбы в `wishes` или причину в `notes`. Обходов `session`,
//! `playback` и `rule` больше не бывает. Мелочи самого окна (`window.jsonl`) сюда не входят: ядро их не обязано знать.

use super::Problem;
use anyhow::{Context, Result};
use serde_json::Value;
use std::{fs, path::Path};

const RULE: &str = "window";
const INVENTORY: &str = "docs/core/coverage";
/// Наведение, прокрутка, сворачивание: состояние одного окна, о котором спрашивать незачем.
const OWN_AFFAIRS: &str = "window.jsonl";
/// Обходы, которых не осталось.
const CLOSED: [&str; 3] = ["session", "playback", "rule"];
/// Где действия описывают себя: имя просьбы обязано там стоять.
const DESCRIBED: [&str; 4] = [
    "src/session/window/described.rs",
    "src/session/project/mod.rs",
    "crates/engine/src/ports/exports/mod.rs",
    "crates/kernel/src/session/variants/mod.rs",
];

pub fn check(root: &Path, problems: &mut Vec<Problem>) -> Result<()> {
    let actions = known_actions(root)?;
    let folder = root.join(INVENTORY);
    let mut files: Vec<_> = fs::read_dir(&folder)
        .with_context(|| format!("не прочиталась папка {INVENTORY}"))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    files.retain(|file| file.extension().is_some_and(|end| end == "jsonl"));
    files.sort();
    for file in files {
        let is_own = file.file_name().is_some_and(|name| name == OWN_AFFAIRS);
        let text = fs::read_to_string(&file)?;
        for line in text.lines() {
            let row: Value = serde_json::from_str(line)
                .with_context(|| format!("{}: строка не читается", file.display()))?;
            problems.extend(judge(&row, is_own, &actions).map(|message| Problem {
                rule: RULE,
                message,
            }));
        }
    }
    Ok(())
}

/// Что не так со строкой инвентаря. `is_own` — она о мелочах самого окна.
fn judge(row: &Value, is_own: bool, actions: &str) -> Option<String> {
    let id = row["id"].as_str().unwrap_or("(без id)");
    let bypass = row["bypass"]["class"].as_str();
    if let Some(class) = bypass.filter(|class| CLOSED.contains(class)) {
        return Some(format!(
            "{id}: обход `{class}`. Дайте окну просьбу (src/session/window) или назовите причину в notes и уберите обход"
        ));
    }
    let wishes = row["wishes"].as_array().map_or(&[][..], Vec::as_slice);
    let is_open = row["adapters"]["client"] == Value::Bool(true);
    let unknown = wishes.iter().find(|wish| {
        let name = wish.as_str().unwrap_or_default();
        name.is_empty() || !actions.contains(&format!("\"{name}\""))
    });
    if let Some(wish) = unknown {
        return Some(format!("{id}: действия {wish} у программы нет"));
    }
    if !wishes.is_empty() && !is_open {
        return Some(format!("{id}: просьба названа, а adapters.client не true"));
    }
    if is_own || row["kind"] != "session" {
        return None;
    }
    if wishes.is_empty() && is_open {
        return Some(format!("{id}: программе открыто, а просьбы в wishes нет"));
    }
    let has_reason = row["notes"]
        .as_str()
        .is_some_and(|notes| !notes.trim().is_empty());
    (wishes.is_empty() && !has_reason).then(|| {
        format!(
            "{id}: состояние окна без просьбы и без причины. Назовите действие в wishes (и adapters.client) или объясните в \
             notes, почему программам оно не нужно"
        )
    })
}

fn known_actions(root: &Path) -> Result<String> {
    let mut text = String::new();
    for path in DESCRIBED {
        let own = fs::read_to_string(root.join(path));
        text += &own.with_context(|| format!("{path}: здесь описаны действия"))?;
    }
    Ok(text)
}

/// Правило ловит то, ради чего его завели.
#[cfg(test)]
mod tests {
    use super::judge;
    use serde_json::{Value, json};

    const ACTIONS: &str = r#"const POINT: &str = "window.point_at";"#;

    fn row(change: Value) -> Value {
        let mut row = json!({
            "id": "timeline.thing.select", "kind": "session", "bypass": null,
            "adapters": { "window": true, "js": false, "cli": false },
        });
        for (name, value) in change.as_object().unwrap() {
            row[name] = value.clone();
        }
        row
    }

    #[test]
    fn a_new_state_of_the_window_needs_a_wish_or_a_reason() {
        let client = json!({ "window": true, "js": false, "cli": false, "client": true });
        let good = [
            json!({ "wishes": ["window.point_at"], "adapters": client }),
            json!({ "notes": "Просьбы нет: это способ руки." }),
            json!({ "kind": "query" }),
        ];
        for change in good {
            assert_eq!(
                judge(&row(change.clone()), false, ACTIONS),
                None,
                "{change}"
            );
        }
        let bad = [
            json!({}),
            json!({ "notes": "  " }),
            json!({ "wishes": [] }),
            json!({ "wishes": ["window.point_at"] }),
            json!({ "wishes": ["window.dance"], "adapters": client }),
            json!({ "adapters": client, "notes": "Программе открыто." }),
            json!({ "bypass": { "class": "session" }, "notes": "Потом." }),
            json!({ "bypass": { "class": "playback" }, "kind": "command" }),
        ];
        for change in bad {
            assert!(
                judge(&row(change.clone()), false, ACTIONS).is_some(),
                "{change}"
            );
        }
        // Мелочи самого окна причины не требуют, а обходов этого вида нет и у них.
        assert_eq!(judge(&row(json!({})), true, ACTIONS), None);
        let bypass = json!({ "bypass": { "class": "session" } });
        assert!(judge(&row(bypass), true, ACTIONS).is_some());
    }
}
