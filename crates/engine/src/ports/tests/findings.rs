//! Что в проекте не в порядке и что слышат движения: ответ собран из документа, видеокарта для него не нужна.
use super::*;
use crate::{
    music_tests::{after, clip_named, opened, wire},
    project_file::{decode, encode},
};

const TO_READ: [Right; 2] = [Right::ReadProject, Right::ReadContent];

fn read(project: Project, query: &str, input: Value) -> Result<Value, Refusal> {
    let bench = Bench::without_card(project);
    let program = bench.program("reader", &TO_READ);
    program.read(query, input, None).map(|page| page.items)
}

fn problems(project: &Project) -> Vec<Value> {
    let told = read(project.clone(), "project.problems", json!({})).unwrap();
    told.as_array().unwrap().clone()
}

/// Диаграмма по таблице, где одна ячейка — не число, титр шрифтом, которого нет, и связь со звуком, которого нет.
fn troubled() -> Project {
    opened(json!([
        {"op": "table.add", "as": "sales", "input": {"table": {"name": "Продажи", "sheet": {
            "columns": ["Месяц", "Продажи"],
            "rows": [["Май", "9"], ["Июнь", "много"], ["Июль", "12"]]}}}},
        {"op": "chart.add", "input": {"name": "Продажи", "length": "5s", "chart": {
            "gap": 20.0, "height": 600.0, "width": 1200.0, "thickness": 80.0, "text_size": 40.0,
            "kind": "columns", "most": 10, "names": "Месяц", "values": "Продажи",
            "table": {"$created": "sales"},
            "ink": {"axis": "#ffffff", "series": ["#3388ff"]}}}},
        {"op": "clip.connect", "as": "title", "input": {"new": {
            "name": "Титр", "content": {"text": {"text": "Привет"}},
            "timeline": {"start": "0s", "end": "3s"}}}},
        {"op": "title.set_font", "input": {
            "clip": {"$created": "title"}, "change": {"family": "No Such Face"}}},
        {"op": "knob.lead", "input": {
            "clip": {"$created": "title"}, "knob": "rotation", "lead": {"from": {"sound": {
                "hears": "beats", "low": 20, "high": 150, "quiet": 10, "fade": "0.2s"}}}}}
    ]))
}

#[test]
fn a_whole_project_has_no_problems() {
    assert_eq!(problems(&drawn_film()), Vec::<Value>::new());
}

#[test]
fn every_problem_names_its_object_and_its_reason() {
    let project = troubled();
    let title = wire(clip_named(&project, "Титр"));
    let graphic = format!("compound:{}", project.compounds()[0].id().value());
    let found = problems(&project);
    assert_eq!(
        found,
        [
            json!({ "about": "project", "problem": "font_missing", "family": "No Such Face" }),
            json!({ "about": graphic, "problem": "chart_rows_skipped", "rows": [1], "because": "not_numbers" }),
            json!({ "about": title, "problem": "nothing_heard", "knob": "rotation", "because": "nothing_sounds" }),
        ]
    );
    // Таблицу убрали: диаграмма живёт на последних числах, и сказано уже об этом.
    let table = format!(
        "table:{}",
        project.tables().iter().next().unwrap().id().value()
    );
    let without = after(
        &project,
        json!([{"op": "table.remove", "input": {"table": table}}]),
    );
    let found = problems(&without);
    let of_chart: Vec<_> = found.iter().filter(|own| own["about"] == graphic).collect();
    assert_eq!(
        of_chart,
        [&json!({ "about": graphic, "problem": "chart_table_gone" })]
    );
}

/// Проект, каким его открыли бы из файла, где `was` записано как `became`.
fn from_a_file_with(project: &Project, (was, became): (&str, &str)) -> Project {
    let file = String::from_utf8(encode(project).unwrap()).unwrap();
    assert!(file.contains(was), "{was} в файле нет");
    decode(file.replace(was, became).as_bytes()).unwrap()
}

fn blurred() -> Project {
    opened(json!([
        {"op": "clip.connect", "as": "star", "input": {"new": {
            "name": "Звезда", "content": {"shape": {"kind": "star"}},
            "timeline": {"start": "0s", "end": "3s"}}}},
        {"op": "effect.add", "input": {
            "clip": {"$created": "star"}, "kind": {"named": {"name": "gaussian_blur"}}}},
        {"op": "knob.lead", "input": {"clip": {"$created": "star"}, "knob": "rotation",
            "lead": {"from": {"formula": {"text": "sin(time * 2) * 30"}}}}}
    ]))
}

/// Проект хранит копию кода каждого своего эффекта. Эту копию не прочитать: эффект остался, а рисовать его нечем.
#[test]
fn an_unknown_effect_is_named_with_its_clip() {
    let project = blurred();
    assert_eq!(problems(&project), Vec::<Value>::new());
    let mut file: Value = serde_json::from_slice(&encode(&project).unwrap()).unwrap();
    let description = &mut file["project"]["effects"][0]["description"];
    assert!(description.is_string());
    *description = json!("is not a description");
    let project = decode(file.to_string().as_bytes()).unwrap();
    let clip = wire(clip_named(&project, "Звезда"));
    let found = problems(&project);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (&found[0]["about"], &found[0]["problem"]),
        (&json!(clip), &json!("effect_unknown"))
    );
    assert!(
        found[0]["kind"]
            .as_str()
            .unwrap()
            .ends_with("gaussian_blur")
    );
}

/// Ошибка названа вместе с местом в тексте: его подчёркивает и окно.
#[test]
fn a_broken_formula_is_named_by_its_knob() {
    let project = from_a_file_with(&blurred(), ("sin(time * 2)", "sin(tyme * 2)"));
    let clip = wire(clip_named(&project, "Звезда"));
    let found = problems(&project);
    assert_eq!(found.len(), 1, "{found:?}");
    let found = &found[0];
    assert_eq!(
        (&found["about"], &found["problem"], &found["knob"]),
        (&json!(clip), &json!("formula_broken"), &json!("rotation"))
    );
    assert_eq!((&found["from"], &found["to"]), (&json!(4), &json!(8)));
    assert!(found["mistake"].as_str().unwrap().contains("tyme"));
}

/// Графика велена падать вместе со всеми, но идёт с другой скоростью: внутри своё время, и падает она отдельно.
#[test]
fn a_graphic_kept_apart_says_why() {
    let graphic = opened(json!([
        {"op": "clip.connect", "as": "star", "input": {"new": {
            "name": "Звезда", "content": {"shape": {"kind": "star"}},
            "timeline": {"start": "0s", "end": "3s"}}}},
        {"op": "graphic.fold", "input": {"clips": [{"$created": "star"}]}}
    ]));
    let mut clips = graphic.tracks().iter().flat_map(|own| own.clips());
    let clip = wire(clips.next().unwrap().id());
    let joined = after(
        &graphic,
        json!([{"op": "physics.add", "input": {
            "clip": clip, "physics": {"values": {"acts": "inside"}}}}]),
    );
    assert_eq!(problems(&joined), Vec::<Value>::new());
    let faster = after(
        &joined,
        json!([{"op": "clip.set_speeds", "input": {
            "paces": [{"clip": clip, "speed": {"speed": "2"}}]}}]),
    );
    assert_eq!(
        problems(&faster),
        [json!({ "about": clip, "problem": "inside_kept_apart", "because": "retimed" })]
    );
}

#[test]
fn numbers_that_read_two_ways_are_counted() {
    let project = opened(json!([
        {"op": "table.add", "input": {"table": {"name": "Цены", "sheet": {
            "columns": ["Товар", "Цена"],
            "rows": [["Чай", "1,234"], ["Сахар", "2,500"], ["Соль", "7"]]}}}}
    ]));
    let table = project.tables().iter().next().unwrap().id().value();
    assert_eq!(
        problems(&project),
        [json!({ "about": format!("table:{table}"), "problem": "numbers_unclear", "cells": 2 })]
    );
}

/// Шрифт, колонка и текст формулы — слова человека: без права на содержимое беда названа, а слова нет.
#[test]
fn words_of_the_person_need_their_own_right() {
    let bench = Bench::without_card(troubled());
    let program = bench.program("reader", &[Right::ReadProject]);
    let told = program.read("project.problems", json!({}), None).unwrap();
    let font = json!({ "about": "project", "problem": "font_missing", "family": null });
    assert_eq!(told.items[0], font);
}

#[test]
fn a_missing_file_is_named_without_its_path() {
    let video = MediaStreams::only(MediaKind::Video);
    let lost = film_of(Path::new("/nonexistent/film.mp4"), video, 2.0);
    let media = lost.media_sources()[0].id().value();
    let found = problems(&lost);
    assert_eq!(
        found,
        [json!({ "about": format!("media:{media}"), "problem": "media_missing" })]
    );
}

/// Связь со звуком говорит, что слышит, а если ничего — почему. Чужого клипа не показывают.
#[test]
fn a_link_with_sound_tells_what_it_hears() {
    let project = troubled();
    let title = wire(clip_named(&project, "Титр"));
    let input = json!({ "clip": title, "parts": 4 });
    let told = read(project.clone(), "motion.heard", input).unwrap();
    assert_eq!(
        told,
        json!({ "clip": title, "ears": [{
            "knob": "rotation", "trouble": "nothing_sounds", "levels": [0.0, 0.0, 0.0, 0.0],
        }] })
    );
    let gone = read(project, "motion.heard", json!({ "clip": "clip:999" }));
    assert_eq!(gone.unwrap_err().code, RefusalCode::NotFound);
}
