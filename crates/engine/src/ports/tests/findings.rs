//! Что в проекте не в порядке и что слышат движения: ответ собран из документа, видеокарта для него не нужна.
use super::{sounds::tone_of, *};
use crate::{
    ears::hear_for_motions,
    model::{ids::ClipId, knowledge::Knowledge, tracking::scene::Scene},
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
fn with_an_unknown_effect() -> Project {
    let mut file: Value = serde_json::from_slice(&encode(&blurred()).unwrap()).unwrap();
    let description = &mut file["project"]["effects"][0]["description"];
    assert!(description.is_string());
    *description = json!("is not a description");
    decode(file.to_string().as_bytes()).unwrap()
}

#[test]
fn an_unknown_effect_is_named_with_its_clip() {
    assert_eq!(problems(&blurred()), Vec::<Value>::new());
    let project = with_an_unknown_effect();
    let clip = wire(clip_named(&project, "Звезда"));
    let found = problems(&project);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (&found[0]["about"], &found[0]["problem"]),
        (&json!(clip), &json!("effect_unknown"))
    );
    assert_eq!(found[0]["kind"], "gaussian_blur");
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

/// Шрифт, колонка, текст формулы и имя чужого эффекта — слова человека: без права на содержимое беда названа, а слова нет.
#[test]
fn words_of_the_person_need_their_own_right() {
    let first_of = |project: Project| {
        let bench = Bench::without_card(project);
        let program = bench.program("reader", &[Right::ReadProject]);
        let told = program.read("project.problems", json!({}), None).unwrap();
        told.items[0].clone()
    };
    let font = json!({ "about": "project", "problem": "font_missing", "family": null });
    assert_eq!(first_of(troubled()), font);
    // Имя вида у чужого эффекта придумал тот, кто его написал.
    let effect = first_of(with_an_unknown_effect());
    assert_eq!(effect["problem"], "effect_unknown");
    assert_eq!(effect["kind"], Value::Null);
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
            "knob": "rotation", "is_on": true, "trouble": "nothing_sounds",
            "levels": [0.0, 0.0, 0.0, 0.0],
        }] })
    );
    let gone = read(project, "motion.heard", json!({ "clip": "clip:999" }));
    assert_eq!(gone.unwrap_err().code, RefusalCode::NotFound);
}

/// Движение идёт под настоящий тон, и отклик приходит числами. Пока файл не прослушали, так и сказано.
#[test]
fn a_motion_under_sound_tells_what_it_really_hears() {
    let project = after(
        &tone_of(2),
        json!([
            {"op": "clip.connect", "as": "star", "input": {"new": {
                "name": "Звезда", "content": {"shape": {"kind": "star"}},
                "timeline": {"start": "0s", "end": "2s"}}}},
            {"op": "motion.add", "input": {"clip": {"$created": "star"}, "motion": {"cycle": {
                "kind": "pulse", "period": "1s", "strength": 50.0, "unit": "whole",
                "ear": {"hears": "loudness", "low": 300, "high": 600, "quiet": 10, "fade": "0.2s"}}}}}
        ]),
    );
    let star = wire(clip_named(&project, "Звезда"));
    let nothing = Knowledge::default();
    let heard = hear_for_motions(project.clone(), &nothing, &Default::default());
    let (_, heard) = heard.unwrap();
    let bench = Bench::without_card(project);
    let told = |knowledge: &Knowledge, query: &str, input: Value| {
        let turn = bench.host.project_turn();
        let mut frozen = bench.host.frozen(turn, VariantId(1)).unwrap();
        frozen.knowledge = knowledge.clone();
        let asked = ReadingAsked {
            client: ClientId(1),
            query,
            content: operations::Content::Shown,
            input: &input,
            page: None,
            frozen,
        };
        Findings::default().read(&asked).unwrap().items
    };
    let asked = json!({ "clip": star, "parts": 4 });
    let ear = told(&heard, "motion.heard", asked.clone())["ears"][0].clone();
    let motion = ear["motion"].as_str().unwrap();
    assert!(motion.starts_with("motion:"), "{ear}");
    assert_eq!(
        (&ear["trouble"], &ear["is_on"]),
        (&Value::Null, &json!(true))
    );
    let levels = ear["levels"].as_array().unwrap();
    let middle = levels[1..].iter();
    assert!(
        middle.clone().all(|level| level.as_f64() > Some(0.1)),
        "{ear}"
    );
    assert_eq!(told(&heard, "project.problems", json!({})), json!([]));

    let ear = told(&nothing, "motion.heard", asked)["ears"][0].clone();
    assert_eq!(ear["trouble"], "still_listening");
    assert_eq!(
        told(&nothing, "project.problems", json!({})),
        json!([{ "about": star, "problem": "nothing_heard", "motion": motion,
            "because": "still_listening" }])
    );
}

/// Чтобы нарисовать кадр, файл прослушали. Услышанное знают теперь все, кто спрашивает о той же версии, и второй раз его не слушают.
#[test]
fn what_was_heard_for_a_frame_is_known_to_everyone() {
    let project = after(
        &tone_of(2),
        json!([
            {"op": "clip.connect", "as": "star", "input": {"new": {
                "name": "Звезда", "content": {"shape": {"kind": "star"}},
                "timeline": {"start": "0s", "end": "2s"}}}},
            {"op": "motion.add", "input": {"clip": {"$created": "star"}, "motion": {"cycle": {
                "kind": "pulse", "period": "1s", "strength": 50.0, "unit": "whole",
                "ear": {"hears": "loudness", "low": 300, "high": 600, "quiet": 10, "fade": "0.2s"}}}}}
        ]),
    );
    let star = wire(clip_named(&project, "Звезда"));
    let bench = Bench::new(project);
    let artist = bench.program("artist", &[Right::ReadProject, Right::ReadFrames]);
    let reader = bench.program("reader", &TO_READ);
    let ear = || {
        let input = json!({ "clip": star, "parts": 4 });
        reader.read("motion.heard", input, None).unwrap().items["ears"][0].clone()
    };
    assert_eq!(ear()["trouble"], "still_listening");
    let before = bench.host.revision();
    artist
        .lease("project.frame", json!({ "at": "1s" }))
        .unwrap();
    let told = ear();
    assert_eq!(told["trouble"], Value::Null, "{told}");
    assert!(told["levels"][2].as_f64() > Some(0.1), "{told}");
    assert_eq!(bench.host.revision(), before);
}

/// Свой эффект не прошёл пробу: в кадре его нет, и об этом говорят вместе с причиной. Пока его пробуют и когда он прошёл, говорить не о чем.
#[test]
fn an_effect_that_failed_its_trial_is_a_problem() {
    use crate::{
        effect_trial::{KnownEffects, Outcome, Refusal as Trouble},
        test_support::{DirectEdits as _, sample_effect},
    };
    let mut film = drawn_film();
    let clip = film.clips_everywhere().next().unwrap().id();
    let worn = sample_effect();
    let own = Arc::clone(worn.settings().unwrap().effect());
    film.add_clip_effect(clip, worn).unwrap();
    let known = KnownEffects::default();
    let bench = Bench::without_card(film);
    let told = |content| {
        let turn = bench.host.project_turn();
        let asked = ReadingAsked {
            client: ClientId(1),
            query: "project.problems",
            content,
            input: &json!({}),
            page: None,
            frozen: bench.host.frozen(turn, VariantId(1)).unwrap(),
        };
        let findings = Findings::beside(known.clone());
        findings.read(&asked).unwrap().items
    };
    assert_eq!(told(operations::Content::Shown), json!([]));
    known.settle(&own, Outcome::Refused(Trouble::Interrupted));
    let found = told(operations::Content::Shown);
    assert_eq!(found[0]["problem"], "effect_failed", "{found}");
    assert_eq!(found[0]["about"], format!("clip:{}", clip.value()));
    assert_eq!(
        (&found[0]["kind"], &found[0]["because"]),
        (&json!(own.id().as_str()), &json!("interrupted"))
    );
    assert_eq!(told(operations::Content::Hidden)[0]["kind"], Value::Null);
}

/// Видео подменили другим: программа видит, на каком клипе и чей путь от прежнего, а сказала, что он верен, — и говорить больше не о чем.
#[test]
fn what_was_made_for_the_former_video_is_named_with_its_clip() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| ());
    let media = format!("media:{}", scene.media.value());
    let object = format!("tracked_object:{}", scene.object.value());
    let title = wire(scene.title);
    let film = |number: u64| format!("{number}-{number:032x}");
    let known = after(
        &scene.project,
        json!([{"op": "media.recognize", "input": { "media": media, "content": film(1) }}]),
    );
    let former = |project: &Project| {
        let all = problems(project).into_iter();
        all.filter(|own| own["problem"] == "made_for_former_video")
            .collect::<Vec<_>>()
    };
    assert_eq!(former(&known), Vec::<Value>::new());
    let file = json!({
        "has_video": true, "duration": "20s",
        "frame_size": { "width": 1920, "height": 1080 }, "content": film(2),
    });
    let replaced = after(
        &known,
        json!([{"op": "media.renew", "input": { "media": media, "file": file }}]),
    );
    assert_eq!(
        former(&replaced),
        [json!({
            "about": title, "problem": "made_for_former_video",
            "paths": [object], "cut_outs": [],
        })]
    );
    let listed = read(replaced.clone(), "tracked_object.list", json!({})).unwrap();
    assert_eq!(listed[0]["made_from"], "former_video");
    let accepted = after(
        &replaced,
        json!([{"op": "tracking.looks_right", "input": { "object": object }}]),
    );
    assert_eq!(former(&accepted), Vec::<Value>::new());
    let listed = read(accepted, "tracked_object.list", json!({})).unwrap();
    assert_eq!(listed[0]["made_from"], "current_video");
}

/// Верёвка держится за плашку, а плашка стоит рядом с верёвкой: сказано о каждой, и круг назван целиком. Одной из связей нет — говорить не о чем.
#[test]
fn clips_that_wait_for_each_other_are_named() {
    let shape = |key: &str, kind: &str| {
        json!({"op": "clip.connect", "as": key, "input": {"new": {
            "name": key, "content": {"shape": {"kind": kind}},
            "timeline": {"start": "0s", "end": "3s"}}}})
    };
    let film = |ties: &[&Value]| {
        let mut commands = vec![
            shape("rope", "line"),
            shape("plate", "rectangle"),
            json!({"op": "physics.add", "input": {
                "clip": {"$created": "rope"}, "physics": {"values": {"acts": "rope"}}}}),
        ];
        commands.extend(ties.iter().map(|tie| (*tie).clone()));
        opened(Value::Array(commands))
    };
    let grip = json!({"op": "physics.grip", "input": {
        "clip": {"$created": "rope"}, "end": "start", "seen_at": "0s",
        "held": {"clip": {"$created": "plate"}, "place": {"x": 0.0, "y": 0.0}}}});
    let row = json!({"op": "clip.stand_beside", "input": {
        "clip": {"$created": "plate"}, "at": "0s",
        "beside": {"pieces": [{"$created": "rope"}], "side": "below", "gap": 20.0}}});
    for alone in [&grip, &row] {
        assert_eq!(problems(&film(&[alone])), Vec::<Value>::new());
    }
    let tied = film(&[&grip, &row]);
    let found = problems(&tied);
    let named = ["rope", "plate"].map(|name| wire(clip_named(&tied, name)));
    assert_eq!(found.len(), named.len(), "{found:?}");
    for clip in &named {
        let told = found.iter().find(|told| told["about"] == *clip).unwrap();
        assert_eq!(told["problem"], "waits_in_circle");
        let circle = told["circle"].as_array().unwrap();
        assert_eq!(circle.len(), named.len());
        assert!(
            named.iter().all(|clip| circle.contains(&json!(clip))),
            "{told}"
        );
    }
}

/// Кого отпустили, открывая файл, сказано, пока открыт этот проект, и только о тех, кто ещё на монтаже.
#[test]
fn a_tie_let_go_on_opening_is_told_until_the_project_is_closed() {
    let project = blurred();
    let star = clip_named(&project, "Звезда");
    let bench = Bench::without_card(project.clone());
    let program = bench.program("reader", &TO_READ);
    let told = || {
        program
            .read("project.problems", json!({}), None)
            .unwrap()
            .items
    };
    assert_eq!(told(), json!([]));
    let gone = ClipId::from_value(7_000);
    let untied = vec![gone, star];
    let with_untied = Opened {
        untied,
        ..Opened::new(project.clone())
    };
    bench.host.open(with_untied).unwrap();
    assert_eq!(
        told(),
        json!([{ "about": wire(star), "problem": "tie_let_go" }])
    );
    bench.host.open(Opened::new(project)).unwrap();
    assert_eq!(told(), json!([]), "это было о прежнем проекте");
}
