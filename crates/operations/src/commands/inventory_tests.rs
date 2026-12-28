#![allow(clippy::unwrap_used)]
//! Сверка с независимым инвентарём возможностей: его составляли по окну и документу, не глядя в язык.
use super::table::ROWS;
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

/// Правки инвентаря, у которых нет своей операции, и как они выходят на языке.
const DONE_OTHERWISE: &[(&str, &str)] = &[
    ("clip.transform.rotate_quarter", "clip.set_look с rotation"),
    ("clip.transform.mirror", "clip.set_look с scale"),
    ("clip.crop.begin", "жест окна; сама обрезка — clip.set_look"),
    (
        "clip.crop.finish",
        "жест окна; сама обрезка — clip.set_look",
    ),
    (
        "graphic.center.keep",
        "делает сам документ вслед за правкой",
    ),
    (
        "project.settings.match_first_clip",
        "делает сам документ при вставке первого видео",
    ),
    (
        "timeline.track.cleanup",
        "делает сам документ: последствие track_removed",
    ),
    ("timeline.clip.duplicate", "clip.paste с fragment.copy_of"),
    (
        "timeline.clipboard.cut",
        "clip.fragment записывает кусок, clip.delete убирает, clip.paste возвращает",
    ),
    (
        "project.gesture.commit",
        "жесты ведёт ядро: protocol::EditMode",
    ),
    ("project.history.amend_late_answer", "историю ведёт ядро"),
    (
        "sound.record.autostop",
        "работа записи; дубль кладёт voice.add_take",
    ),
    (
        "table.rows.picture.locate",
        "работа поиска файла; кладёт media.add и graphic.place_rows",
    ),
    (
        "variant.work.accept",
        "ветки ведёт ядро: действие variant.accept",
    ),
    (
        "variant.past.revert",
        "историю ведёт ядро: действие history.revert",
    ),
];

fn inventory() -> Vec<Value> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/core/coverage");
    let files = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path());
    let lists = files.filter(|path| path.extension().is_some_and(|own| own == "jsonl"));
    let lines = lists.flat_map(|path| {
        let text = fs::read_to_string(path).unwrap();
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        lines
            .map(|line| serde_json::from_str(line).unwrap())
            .collect::<Vec<Value>>()
    });
    lines.collect()
}

/// Есть ли у команды инвентаря — «MoveClip» или «MaskEdit::Add» — строка в таблице языка.
fn has_operation(command: &str) -> bool {
    let wanted = match command.split_once("::") {
        Some(_) => command.to_owned(),
        None => format!("Command::{command}"),
    };
    ROWS.iter().any(|(_, _, own)| {
        let own: String = own.split_whitespace().collect();
        let mut found = own.match_indices(&wanted);
        found.any(|(at, _)| {
            let next = own[at + wanted.len()..].chars().next();
            next.is_none_or(|next| !next.is_alphanumeric())
        })
    })
}

#[test]
fn every_edit_of_the_inventory_can_be_said_in_the_language() {
    let otherwise: BTreeSet<_> = DONE_OTHERWISE.iter().map(|(id, _)| *id).collect();
    let mut silent = Vec::new();
    let mut idle = otherwise.clone();
    for capability in inventory() {
        let id = capability["id"].as_str().unwrap();
        let commands = capability["commands"].as_array().into_iter().flatten();
        let mut commands = commands.filter_map(Value::as_str);
        let is_said = commands.any(has_operation);
        let edits = capability["history"] != "none";
        if edits && !is_said && !otherwise.contains(id) {
            silent.push(id.to_owned());
        }
        if edits && !is_said {
            idle.remove(id);
        }
    }
    assert!(silent.is_empty(), "язык этого не умеет: {silent:?}");
    assert!(idle.is_empty(), "оговорка больше не нужна: {idle:?}");
}

/// Вложенные правки — «MaskEdit::Add» — сверяются поимённо: сама команда держит их много.
#[test]
fn every_nested_edit_of_the_inventory_has_an_operation() {
    let nested = inventory().into_iter().flat_map(|capability| {
        let commands = capability["commands"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let commands = commands
            .into_iter()
            .filter_map(|own| own.as_str().map(str::to_owned));
        commands
            .filter(|own| own.contains("::"))
            .collect::<Vec<_>>()
    });
    let nested: BTreeSet<_> = nested.collect();
    let missing: Vec<_> = nested.iter().filter(|own| !has_operation(own)).collect();
    assert!(
        nested.len() > 50 && missing.is_empty(),
        "без операции: {missing:?}"
    );
}
