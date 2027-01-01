//! По чему узнают физику, закреплённую за проектом. Её отпечаток стоит в имени файла рядом с проектом, и смена этого имени значит, что у всех людей посчитанное надо считать заново. Поэтому рядом
//! лежат записанные образцы: монтаж, каким он хранится в файле, и слова его отпечатка.
#![allow(clippy::unwrap_used)]
use super::{
    shelf::{key_of, name_of, short},
    stage_of,
    tests::Stage,
};
use crate::{
    model::{
        knowledge::Knowledge,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipContent, Project},
        text::{FontChange, TextEdit},
        time::Time,
    },
    plan::{PlaybackPlan, World},
    test_support::DirectEdits as _,
};
use document::project_file::decode;
use lettering::Fonts;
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

/// Имя файла, под которым лежала бы физика этого монтажа.
fn whole_name(stage: &Stage) -> String {
    let bodies = stage.plan().bodies().unwrap();
    let course = stage_of(&bodies).unwrap().course().clone();
    loop {
        let progress = course.progress();
        if let Some(layout) = progress.layout() {
            return name_of(&key_of(&world_of(&stage.project)), layout);
        }
        assert!(!progress.is_over(), "тела не собрались");
        drop(progress);
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Вторая половина имени — собранные тела и решатель. Здесь только фигуры: у букв она ещё и от шрифтов компьютера.
#[test]
fn the_second_half_of_the_name_stays_too() {
    let mut stage = Stage::new();
    stage.project = decode(SAMPLES[1].1.as_bytes()).unwrap();
    let name = whole_name(&stage);
    assert_eq!(name, ROPES, "{WHAT_TO_DO} сам этот ответ");
}

/// Имя файла, под которым лежала бы физика второго образца.
const ROPES: &str = "bdc82fcd2b78837c-9037e122d19db168";

/// Звук, которого в монтаже нет, и метка человека к падению не относятся, хотя номера следующим вещам документ после них даёт другие.
#[test]
fn what_lies_beside_the_fall_keeps_its_name() {
    let mut project = decode(SAMPLES[0].1.as_bytes()).unwrap();
    let before = key_of(&world_of(&project));
    let world = world_of(&project);
    assert!(
        world.members.iter().any(|member| member.bare.is_some()),
        "силуэт снимать не с чего, и проверка пустая"
    );
    let streams = MediaStreams::only(MediaKind::Audio);
    let sound = MediaSourceSpec::new("birds.wav", streams, Time::from_ticks(1_000_000));
    project.add_source(sound).unwrap();
    project.add_marker(Time::ZERO).unwrap();
    let words = |world: &World| laid_out(&essence::text_of(world));
    let (was, now) = (words(&world), words(&world_of(&project)));
    let apart = was.lines().zip(now.lines()).find(|(was, now)| was != now);
    assert_eq!(apart, None);
    assert_eq!(key_of(&world_of(&project)), before);
}

/// Имя шрифта той же длины, что и настоящее: такого нет ни на одном компьютере.
const ABSENT_FONT: &str = "FastiFall Mono";

/// Шрифт с этим именем, каким его поставили бы на другой компьютер.
fn font_of_another_computer() -> Vec<u8> {
    let mut file = include_bytes!("../../../../src/theme/fonts/JetBrainsMono-Regular.ttf").to_vec();
    let [real, other] = ["JetBrains Mono", ABSENT_FONT].map(|name| {
        let units = name.encode_utf16().flat_map(u16::to_be_bytes);
        units.collect::<Vec<u8>>()
    });
    assert_eq!(real.len(), other.len());
    let mut at = 0;
    while let Some(found) = file[at..].windows(real.len()).position(|own| own == real) {
        at += found;
        file[at..at + real.len()].copy_from_slice(&other);
    }
    assert!(at > 0, "имени в файле нет");
    file
}

/// Набирает все титры открытого монтажа шрифтом, которого на этом компьютере нет.
fn in_absent_font(project: &mut Project) {
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let titles = clips.filter(|clip| matches!(clip.content(), ClipContent::Text { .. }));
    let titles: Vec<_> = titles.map(|clip| clip.id()).collect();
    assert!(!titles.is_empty(), "букв в монтаже нет");
    for title in titles {
        let absent = TextEdit::Font(FontChange::Family(ABSENT_FONT.to_owned()));
        let edited = project.edit_clip_text(title, absent, &Knowledge::default());
        edited.unwrap();
    }
}

/// На одном компьютере шрифт есть, а на другом буквы набраны заменой. Падают они по-разному, и говорит об этом вторая половина имени. А первая — только о документе: по ней видно, что монтаж
/// тот же самый.
#[test]
fn the_fonts_of_a_computer_are_in_the_second_half_of_the_name() {
    let mut letters = Stage::new();
    letters.title("Буквы", [0.0, -300.0]);
    in_absent_font(&mut letters.project);
    let mut everything = decode(SAMPLES[0].1.as_bytes()).unwrap();
    in_absent_font(&mut everything);
    let words = |project: &Project| laid_out(&essence::text_of(&world_of(project)));
    let (was, before) = (words(&everything), whole_name(&letters));
    Fonts::shared().import(font_of_another_computer()).unwrap();
    assert!(Fonts::shared().has_family(ABSENT_FONT));
    let now = words(&everything);
    let apart = was.lines().zip(now.lines()).find(|(was, now)| was != now);
    assert_eq!(apart, None, "размеры букв стоят в первой половине");
    let after = whole_name(&letters);
    let halves = |name: &str| {
        let (first, second) = name.split_once('-').unwrap();
        (first.to_owned(), second.to_owned())
    };
    let ((first, second), (same, other)) = (halves(&before), halves(&after));
    assert_eq!(first, same);
    assert_ne!(second, other, "другие буквы — другие тела");
}
