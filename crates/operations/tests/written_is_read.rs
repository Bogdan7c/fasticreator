//! Записанное командой видно чтением: каждая ручка, каждое поле и каждое изменённое свойство.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, run, run_at};
use document::model::{
    knowledge::Knowledge,
    project::{self as place, Project, compared_fields},
};
use operations::{Operation, Performed, Shelf, answer, field_path, place_of};
use protocol::{Change, Command, ObjectId, Page, Place, Sequence, Touched};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Чтение объекта из места, где он изменился. До или после правки этого места могло ещё или уже не быть: вид или
/// формат завели, убрали, клипы сложили в графику. Тогда объект стоит там, откуда ушёл.
fn read(project: &Project, object: &ObjectId, place: &Place) -> Option<Value> {
    let shared = Place {
        look: None,
        format: None,
        ..place.clone()
    };
    let main = Place {
        sequence: Sequence::Root,
        ..shared.clone()
    };
    let mut places = [place.clone(), shared, main].into_iter();
    places.find_map(|place| {
        let shelf = Shelf {
            document: project,
            knowledge: &Knowledge::default(),
            place: place_of(&place).unwrap(),
        };
        let read = answer(shelf, "object.get", &json!({ "object": object }), None);
        read.ok().map(|answer| answer.items)
    })
}

/// Значение по пути «look.opacity». Имена ручек точек не содержат.
fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut steps = path.split('.');
    steps.try_fold(value, |value, step| value.get(step))
}

/// Свойство, которое в отчёте названо, а в чтении осталось прежним.
fn unseen(before: &Project, after: &Project, touched: &Touched) -> Vec<String> {
    let [was, now] = [before, after].map(|project| read(project, &touched.object, &touched.place));
    let name = &touched.object;
    match touched.change {
        Change::Created if now.is_none() => vec![format!("{name}: создан, но не читается")],
        Change::Removed if now.is_some() => vec![format!("{name}: убран, но читается")],
        Change::Created | Change::Removed => Vec::new(),
        Change::Changed => {
            let (Some(was), Some(now)) = (was, now) else {
                return vec![format!("{name}: изменён, но не читается")];
            };
            // Монтаж, в который клип перешёл, — это место самой перемены: в чтении клипа его нет.
            let in_reading = touched.properties.iter().filter(|path| *path != "montage");
            let same = in_reading.filter(|path| {
                // Своё место в формате могло стать своим, не сдвинувшись: тогда меняется список частей.
                let is_own_now = at(&was, "format.parts") != at(&now, "format.parts");
                at(&was, path) == at(&now, path) && !is_own_now
            });
            same.map(|path| format!("{name}: «{path}» изменено, а в чтении то же"))
                .collect()
        }
    }
}

/// Одна правка: что было до неё и что она сделала.
struct Edit {
    about: String,
    before: Project,
    done: Performed,
}

/// Правка, которой в примерах языка не видно: ей нужна подготовка или место внутри графики.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wider {
    about: String,
    #[serde(default)]
    inside: Option<String>,
    #[serde(default)]
    prepare: Vec<Command>,
    commands: Vec<Command>,
}

/// Правки по примеру каждой операции и те, что меняют остальные поля документа.
fn edits() -> Vec<Edit> {
    let demo = Demo::new();
    let examples = Operation::all().map(|operation| Edit {
        about: operation.name.to_owned(),
        before: demo.project.clone(),
        done: run(&demo.project, &[demo.example(operation)]).unwrap(),
    });
    let wider: Vec<Wider> = serde_json::from_str(include_str!("common/wider.json")).unwrap();
    let wider = wider.into_iter().map(|wider| {
        let place = wider.inside.as_ref();
        let place = place.map_or(place::Place::MAIN, |graphic| demo.inside(graphic));
        let cast = |commands: &[Command]| -> Vec<_> {
            commands
                .iter()
                .map(|command| demo.casted(command))
                .collect()
        };
        let run = |project: &Project, commands: Vec<Command>| {
            let done = run_at(project, place, &commands);
            done.unwrap_or_else(|refusal| panic!("{}: {refusal:?}", wider.about))
        };
        let before = match cast(&wider.prepare) {
            none if none.is_empty() => demo.project.clone(),
            prepare => run(&demo.project, prepare).document,
        };
        let done = run(&before, cast(&wider.commands));
        Edit {
            about: wider.about.clone(),
            before,
            done,
        }
    });
    examples.chain(wider).collect()
}

#[test]
fn every_change_is_visible_in_reading() {
    let mut lost = Vec::new();
    for edit in edits() {
        assert!(
            !edit.done.report.touched.is_empty(),
            "{}: отчёт пуст",
            edit.about
        );
        for touched in &edit.done.report.touched {
            for problem in unseen(&edit.before, &edit.done.document, touched) {
                lost.push(format!("{}: {problem}", edit.about));
            }
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
}

/// Другое значение того же вида, какое эта ручка примет.
fn another(knob: &Value) -> Option<Value> {
    let now = &knob["constant"];
    let shape = knob["shape"].as_object().map_or_else(
        || knob["shape"].as_str().unwrap().to_owned(),
        |shape| shape.keys().next().unwrap().clone(),
    );
    let inside = &knob["shape"][&shape];
    let nudged = |number: f64, limits: &Value, is_whole: bool| {
        let (least, most) = (limits["least"].as_f64()?, limits["most"].as_f64()?);
        let step = if is_whole {
            1.0
        } else {
            (most - least).min(8.0) / 4.0
        };
        let moved = if number + step <= most {
            number + step
        } else {
            number - step
        };
        (moved >= least && moved != number).then_some(moved)
    };
    Some(match shape.as_str() {
        "flag" => json!(!now.as_bool()?),
        "number" => {
            let is_whole = inside["is_whole"].as_bool()?;
            json!(nudged(now.as_f64()?, &inside["limits"], is_whole)?)
        }
        "choice" | "form" => {
            let named = now.as_str().or_else(|| now["form"]["named"].as_str());
            let mut options = inside["options"].as_array()?.iter();
            let other = options.find(|option| option["name"].as_str() != named)?;
            match shape.as_str() {
                "choice" => other["name"].clone(),
                _ => json!({ "form": { "named": other["name"] } }),
            }
        }
        "color" => json!({ "color": [0.25, 0.5, 0.75, 1.0] }),
        "vector" => {
            let numbers = now["vector"].as_array()?.iter();
            let moved = numbers.map(|own| nudged(own.as_f64()?, &inside["limits"], false));
            json!({ "vector": moved.collect::<Option<Vec<_>>>()? })
        }
        "gradient" => json!({ "gradient": [
            { "at": 0.0, "color": [1.0, 0.0, 0.0, 1.0] }, { "at": 1.0, "color": [0.0, 0.0, 1.0, 1.0] }
        ] }),
        "drawn_form" => json!({ "form": { "drawn": [
            { "at": [0.0, 0.0] }, { "at": [30.0, 0.0] }, { "at": [30.0, 40.0] }
        ] } }),
        other => panic!("ручку вида «{other}» испытывать не умеем"),
    })
}

fn knobs(project: &Project, clip: &str, at: &str) -> Vec<Value> {
    let shelf = Shelf {
        document: project,
        knowledge: &Knowledge::default(),
        place: place::Place::MAIN,
    };
    let page = Page {
        most: 1000,
        after: None,
    };
    let input = json!({ "clip": clip, "at": at });
    let read = answer(shelf, "clip.knobs", &input, Some(&page)).unwrap();
    assert_eq!(read.next, None);
    read.items.as_array().unwrap().clone()
}

/// Команда, которая ставит ручке постоянное значение: у каждой части клипа она своя.
/// `playing` — инструмент, которым клип звучит.
fn constant(clip: &str, name: &Value, value: &Value, playing: &Value) -> Command {
    let values = |knob: &str| json!({ knob: value });
    if let Some(effect) = name.get("effect") {
        let input = json!({ "clip": clip, "effect": effect, "values": values(name["knob"].as_str().unwrap()) });
        return command("effect.set", input);
    }
    if let Some(mask) = name.get("mask") {
        let input =
            json!({ "clip": clip, "mask": mask, "values": values(name["knob"].as_str().unwrap()) });
        return command("mask.set", input);
    }
    let name = name.as_str().unwrap();
    let Some((part, knob)) = name.split_once('.') else {
        let look = match name {
            "position" => {
                json!({ "position_x": value["vector"][0], "position_y": value["vector"][1] })
            }
            knob => values(knob),
        };
        return command("clip.set_look", json!({ "clip": clip, "look": look }));
    };
    let operation = match part {
        "text" => "title.set",
        "shape" => "shape.set",
        "pins" => "pin.set",
        "copies" => "copies.set",
        "particles" => "particles.set",
        "physics" => "physics.set",
        "paint" => {
            let input = json!({ "clip": clip, "colors": values(knob) });
            return command("graphic.repaint", input);
        }
        // Постоянное значение — у самого инструмента, одно на все его клипы.
        "instrument" => {
            let input = json!({ "instrument": playing, "values": values(knob) });
            return command("instrument.set", input);
        }
        "outside" => {
            let input = json!({ "clip": clip, "values": { knob: { "knob": value } } });
            return command("outside.set", input);
        }
        other => panic!("ручку части «{other}» ставить нечем"),
    };
    let mut values = values(knob);
    // Концы линии считают от её середины: чтобы она осталась в нуле, второй конец ставят напротив.
    if let ("shape", "from" | "to") = (part, knob) {
        let ends = value["vector"].as_array().unwrap().iter();
        let ends: Vec<_> = ends.map(|number| -number.as_f64().unwrap()).collect();
        values[if knob == "from" { "to" } else { "from" }] = json!({ "vector": ends });
    }
    command(operation, json!({ "clip": clip, "values": values }))
}

fn knob<'a>(knobs: &'a [Value], name: &Value) -> &'a Value {
    let found = knobs.iter().find(|knob| knob["knob"] == *name);
    found.unwrap_or_else(|| panic!("ручка {name} пропала"))
}

/// Проверка идёт по всем ручкам всех клипов демо, а не по выборке: каждой ставят другое постоянное значение и ключ.
#[test]
fn every_knob_of_every_clip_reads_back_what_was_written() {
    let demo = Demo::new();
    let clips = demo.project.tracks().iter().flat_map(|track| track.clips());
    let clips: Vec<_> = clips
        .map(|clip| (ObjectId::Clip(clip.id().value()).to_string(), clip.start()))
        .collect();
    let (mut lost, mut tried) = (Vec::new(), 0);
    for (clip, start) in clips {
        let moment = format!("{}s", start.as_secs_f64());
        let whole = common::read(&demo.project, "object.get", &json!({ "object": clip }));
        let playing = whole["content"]["instrument"]["instrument"].clone();
        for before in knobs(&demo.project, &clip, &moment) {
            let name = &before["knob"];
            let Some(value) = another(&before) else {
                panic!("у ручки {name} другого значения не нашлось: {before}");
            };
            tried += 1;
            // Сначала снимают ведущего и ключи: пока они есть, постоянное значение видно не везде.
            let free = match before["source"].as_str().unwrap() {
                "knob" | "sound" | "formula" => {
                    let input = json!({ "clip": clip, "knob": name, "lead": null });
                    vec![command("knob.lead", input)]
                }
                "keys" => {
                    let input = json!({ "clip": clip, "knob": name, "value": before["constant"] });
                    vec![command("knob.stop", input)]
                }
                _ => Vec::new(),
            };
            let mut writes = vec![("постоянное", constant(&clip, name, &value, &playing))];
            if before["is_animatable"].as_bool().unwrap() {
                let input = json!({ "clip": clip, "knob": name, "at": "0s", "value": value });
                writes.push(("ключ", command("key.set", input)));
            }
            for (way, write) in writes {
                let package: Vec<_> = free.iter().cloned().chain([write]).collect();
                let done = match run(&demo.project, &package) {
                    Ok(done) => done,
                    Err(refusal) => {
                        lost.push(format!("{clip} {name}, {way} {value}: {refusal:?}"));
                        continue;
                    }
                };
                let after = knobs(&done.document, &clip, &moment);
                let after = knob(&after, name);
                let is_seen = match way {
                    "ключ" => after["source"] == "keys",
                    _ => is_written(&after["constant"], name, &value),
                };
                if !is_seen || !is_written(&after["now"], name, &value) {
                    lost.push(format!("{clip} {name}, {way} {value}, читаем {after}"));
                }
            }
        }
    }
    assert!(
        lost.is_empty(),
        "{} из {tried}\n{}",
        lost.len(),
        lost.join("\n")
    );
    assert!(tried > 700, "ручек испытано всего {tried}");
}

/// Значение ручки в чтении — то, что записали.
fn is_written(knob: &Value, name: &Value, value: &Value) -> bool {
    // Прозрачность красок титра документ хранит долей из 255.
    let is_ink = |name: &str| name.starts_with("text.") && name.ends_with("_opacity");
    let step = match name.as_str().is_some_and(is_ink) {
        true => 100.0 / 255.0 / 2.0,
        false => 0.0,
    };
    is_close(knob, value, step)
}

/// Числа ручек — одинарной точности: сравнивать их запись с двойной надо с этой точностью.
fn is_close(one: &Value, other: &Value, step: f32) -> bool {
    match (one, other) {
        (Value::Number(one), Value::Number(other)) => {
            let [one, other] = [one, other].map(|number| number.as_f64().unwrap() as f32);
            (one - other).abs() <= step.max(one.abs() * 1e-5)
        }
        (Value::Array(one), Value::Array(other)) => {
            let mut pairs = one.iter().zip(other);
            one.len() == other.len() && pairs.all(|(one, other)| is_close(one, other, step))
        }
        (Value::Object(one), Value::Object(other)) => {
            let same = |(name, value): (&String, &Value)| {
                other
                    .get(name)
                    .is_some_and(|other| is_close(value, other, step))
            };
            one.len() == other.len() && one.iter().all(same)
        }
        (one, other) => one == other,
    }
}

/// Поля, которые задают один раз, когда объект заводят: команды, меняющей их, нет.
const GIVEN_AT_BIRTH: &[(&str, &str)] = &[
    ("clip", "stream"),
    ("clip", "content.particles.preset"),
    ("track", "kind"),
    ("mask", "shape"),
    ("media", "name"),
    ("media", "streams"),
    ("media", "duration"),
    ("media", "frame_size"),
    ("media", "frame_rate"),
    ("media", "is_still"),
    ("compound", "frame"),
    ("format", "size"),
    ("tracked_object", "source"),
    ("tracked_object", "drawn_at"),
    ("tracked_object", "outline"),
    // Выход называет тот, кто инструмент ставит: ветвить звук проект ещё не умеет.
    ("instrument", "output"),
];

/// Правки вместе меняют каждое поле, о перемене которого документ умеет сказать: значит, проверка выше прошла по всем,
/// а не по выборке.
#[test]
fn edits_change_every_field_the_document_compares() {
    let mut changed = BTreeSet::new();
    for edit in edits() {
        for touched in edit.done.report.touched {
            let kind = touched.object.kind();
            let paths = touched.properties.into_iter();
            changed.extend(paths.map(|path| (kind.word(), path)));
        }
    }
    let given: BTreeSet<_> = GIVEN_AT_BIRTH
        .iter()
        .map(|(kind, path)| (*kind, (*path).to_owned()))
        .collect();
    let compared: BTreeSet<_> = compared_fields()
        .into_iter()
        .flat_map(|(kind, fields)| fields.iter().map(move |field| (kind, field)))
        .map(|(kind, field)| (kind, field_path(common::sample(kind), field)))
        .collect();
    let missed: Vec<_> = compared.difference(&changed).cloned().collect();
    let missed: Vec<_> = missed.iter().filter(|own| !given.contains(own)).collect();
    assert!(missed.is_empty(), "ни одна правка не меняет: {missed:?}");
    let late: Vec<_> = given.intersection(&changed).collect();
    assert!(late.is_empty(), "меняется и после рождения: {late:?}");
    let unknown: Vec<_> = given.difference(&compared).collect();
    assert!(unknown.is_empty(), "такого поля нет: {unknown:?}");
}
