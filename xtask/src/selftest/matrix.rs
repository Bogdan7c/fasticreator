//! Поломки инвентаря возможностей: их обязан назвать `tools/coverage_check.py`. Имена строк он сверяет с языком и с обходом управлений окна, поэтому ломают и то и другое.
use super::{Case, Change};
use anyhow::{Context as _, Result};
use std::{path::Path, process::Command};

const TIMELINE: &str = "docs/core/coverage/timeline.jsonl";
const MARKER: &str = "\"names\": [\"marker.add\"]";

pub(super) const CASES: &[Case] = &[
    Case {
        title: "инвентарь без поломок",
        changes: &[],
        expected: &[],
    },
    Case {
        title: "строка инвентаря забыла имя, которым это просит программа",
        changes: &[Change::Rename(TIMELINE, MARKER, "\"names\": []")],
        expected: &[
            "timeline.marker.add: ни имени, ни причины",
            "marker.add: программа это умеет, а ни одна строка инвентаря в names его не называет",
        ],
    },
    Case {
        title: "строка инвентаря ссылается на имя, которого в языке нет",
        changes: &[Change::Rename(
            TIMELINE,
            MARKER,
            "\"names\": [\"marker.add\", \"marker.gone\"]",
        )],
        expected: &["timeline.marker.add: имени marker.gone в языке нет"],
    },
    Case {
        title: "управление в окне есть, а строка говорит, что нет",
        changes: &[Change::Rename(
            "docs/core/coverage/music.jsonl",
            "\"window\": true",
            "\"window\": false",
        )],
        expected: &["adapters.window: false, а управление в окне есть: instrument.place"],
    },
    Case {
        title: "строка без проверки не назвала причины",
        changes: &[Change::Rename(
            TIMELINE,
            "\"untested\":",
            "\"was_untested\":",
        )],
        expected: &["скажите в untested, почему проверки нет"],
    },
];

/// Что сказала об инвентаре в этой копии его проверка. Пусто — она довольна.
pub(super) fn said(copy: &Path) -> Result<Vec<String>> {
    const SCRIPT: &str = "tools/coverage_check.py";
    let done = Command::new("python3")
        .current_dir(copy)
        .args(["-B", SCRIPT])
        .output()
        .with_context(|| format!("не запустился python3 {SCRIPT}"))?;
    let mut said: Vec<String> = String::from_utf8_lossy(&done.stderr)
        .lines()
        .map(str::to_owned)
        .collect();
    // Упавшая молча проверка довольной не считается.
    if said.is_empty() && !done.status.success() {
        said.push(format!("{SCRIPT}: {}", done.status));
    }
    Ok(said)
}
