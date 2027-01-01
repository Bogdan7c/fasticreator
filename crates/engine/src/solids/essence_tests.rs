//! По чему узнают физику, закреплённую за проектом. Её отпечаток стоит в имени файла рядом с проектом, и смена этого имени значит, что у всех людей посчитанное надо считать заново. Поэтому рядом
//! лежат записанные образцы: монтаж, каким он хранится в файле, и слова его отпечатка.
#![allow(clippy::unwrap_used)]
use super::{
    shelf::{key_of, name_of, short},
    stage_of,
    tests::Stage,
};
use crate::{
    model::{knowledge::Knowledge, project::Project},
    plan::{PlaybackPlan, World},
};
use document::project_file::decode;
use serde_json::{Value, json};
use std::time::Duration;

/// Имя, монтаж и слова его отпечатка.
const SAMPLES: [(&str, &str, &str); 2] = [
    (
        "everything",
        include_str!("essence_samples/everything.fcreator"),
        include_str!("essence_samples/everything.words"),
    ),
    (
        "ropes",
        include_str!("essence_samples/ropes.fcreator"),
        include_str!("essence_samples/ropes.words"),
    ),
];

/// Что делать, когда образец не сошёлся.
const WHAT_TO_DO: &str = "Отпечаток закреплённой физики стал другим: у всех людей «Kept» превратится в «для прежнего вида», и считать придётся заново.\n\
    Не хотели — верните слово, которое сменилось: оно названо выше.\n\
    Хотели — увеличьте `COMPOSITION` в `solids/shelf.rs`, положите новые слова вместо прежних и скажите об этом в сообщении коммита. Новые слова записаны здесь:";

fn world_of(project: &Project) -> World {
    PlaybackPlan::world_of(project, &Knowledge::default()).unwrap()
}

/// Отпечаток и его слова, по слову на строку: в разнице видно, какое сменилось.
fn told(project: &Project) -> String {
    let world = world_of(project);
    let words = laid_out(&essence::text_of(&world));
    format!("{}\n{words}\n", short(&key_of(&world)))
}

fn laid_out(words: &str) -> String {
    let (mut lines, mut depth) = (String::new(), 0);
    let (mut is_quoted, mut is_marked, mut before) = (false, false, ' ');
    let line = |lines: &mut String, depth: usize| {
        lines.push('\n');
        lines.extend(std::iter::repeat_n("  ", depth));
    };
    // Запятая внутри простого списка строку не рвёт: `[1,2,3]` читают вместе.
    let mut lists = Vec::new();
    for letter in words.chars() {
        let is_plain = !is_quoted;
        is_quoted ^= letter == '"' && !is_marked;
        is_marked = letter == '\\' && !is_marked;
        match letter {
            '}' if is_plain => {
                depth -= 1;
                lists.pop();
                if before != '{' {
                    line(&mut lines, depth);
                }
                lines.push('}');
            }
            '{' if is_plain => {
                depth += 1;
                lists.push(false);
                lines.push('{');
            }
            '[' | '(' if is_plain => {
                lists.push(true);
                lines.push(letter);
            }
            ']' | ')' if is_plain => {
                lists.pop();
                lines.push(letter);
            }
            _ => {
                if before == '{' && is_plain {
                    line(&mut lines, depth);
                }
                lines.push(letter);
                if letter == ',' && is_plain && (before == '}' || lists.last() == Some(&false)) {
                    line(&mut lines, depth);
                }
            }
        }
        before = letter;
    }
    lines
}

/// Монтажи открывают из файлов, как у человека после обновления редактора: прежний файл читается новой программой, и отпечаток обязан остаться прежним.
#[test]
fn a_kept_fall_keeps_its_name_in_a_new_version() {
    for (name, file, known) in SAMPLES {
        let now = told(&decode(file.as_bytes()).unwrap());
        if now == known {
            continue;
        }
        let mut apart = known.lines().zip(now.lines());
        let bare = |line: &str| line.trim_end_matches(',').to_owned();
        let told = apart.find(|(was, is)| bare(was) != bare(is) && was.contains(':'));
        let (was, is) = told.unwrap_or(("то же", "но длиннее или короче"));
        let path = std::env::temp_dir().join(format!("{name}.words"));
        std::fs::write(&path, &now).unwrap();
        panic!(
            "{name}: было «{was}», стало «{is}».\n{WHAT_TO_DO} {}",
            path.display()
        );
    }
}

/// Клип переименовали или сделали тише — посчитанное остаётся прежним, а сдвинули или поменяли форму — нет.
#[test]
fn a_label_and_a_sound_keep_the_fall() {
    let file: Value = serde_json::from_str(SAMPLES[1].1).unwrap();
    let key_with = |place: &str, value: Value| {
        let mut file = file.clone();
        *file.pointer_mut(place).unwrap() = value;
        key_of(&world_of(&decode(file.to_string().as_bytes()).unwrap()))
    };
    let clip = |field: &str| format!("/project/tracks/0/clips/0/{field}");
    let name = clip("name");
    let first = key_with(&name, file.pointer(&name).unwrap().clone());
    assert_eq!(key_with(&name, json!("Другое имя")), first);
    assert_eq!(key_with(&clip("style/volume"), json!(20.0)), first);
    assert_ne!(key_with(&clip("style/pos_x"), json!(20.0)), first);
    assert_ne!(key_with(&clip("timeline/end_ticks"), json!(1)), first);
}

/// Вторая половина имени — собранные тела и решатель. Здесь только фигуры: у букв она ещё и от шрифтов компьютера.
#[test]
fn the_second_half_of_the_name_stays_too() {
    let mut stage = Stage::new();
    stage.project = decode(SAMPLES[1].1.as_bytes()).unwrap();
    let bodies = stage.plan().bodies().unwrap();
    let course = stage_of(&bodies).unwrap().course().clone();
    let name = loop {
        let progress = course.progress();
        if let Some(layout) = progress.layout() {
            break name_of(&key_of(&world_of(&stage.project)), layout);
        }
        assert!(!progress.is_over(), "тела не собрались");
        drop(progress);
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(name, ROPES, "{WHAT_TO_DO} сам этот ответ");
}

/// Имя файла, под которым лежала бы физика второго образца.
const ROPES: &str = "4052f42762ac96c5-561f78d6e1774341";
