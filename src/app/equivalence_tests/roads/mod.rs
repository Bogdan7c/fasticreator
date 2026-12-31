//! Каждое имя языка по трём дорогам, и все без окна: прямой вызов ядра, служба за своим каналом и настоящий отдельный процесс. Вход у всех один — образец из
//! таблицы, и вышло у всех обязано одно и то же: ответ или отказ целиком, события, запись истории, файл проекта байт в байт и то же после отмены.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `road` | Сами дороги: чем просят и что видят |
//! | `beside` | Дороги рядом: один шаг по всем и чем они разошлись |
//! | `samples` | Образцы действий и работ. Образцы операций — их примеры в самом языке |
mod beside;
mod road;
mod samples;

use super::speaker::Speaker;
use beside::Beside;
use operations::{Operation, demo::Demo};
use protocol::{HistoryEffect, JobId, Refusal, VariantId};
use road::{ROUTES, Road, Route, Traces};
use samples::{Act, Apart, Ends, Film, Scene};
use serde_json::{Value, json};

/// Право читать файлы отдельной программе человек даёт только на папки, а эта операция просит его, не называя ни одного файла: в шаблоне их может быть много. Пока права не
/// спрашивают о каждом, из отдельного процесса она не проходит, и сверяют её на двух дорогах.
const CLOSED_BY_FOLDERS: &str = "template.accept";

/// Пример операции — часть языка: его же читает программа, которая видит редактор впервые. После каждого — одна отмена, и проект прежний.
#[test]
fn every_command_ends_the_same_on_three_roads() {
    let demo = Demo::new();
    let mut roads = Beside::open(&demo.project, &ROUTES);
    let mut wrong = Vec::new();
    for operation in Operation::all().filter(|own| own.name != CLOSED_BY_FOLDERS) {
        let sample = [(operation.name, demo.example(operation).input)];
        let before = roads.file();
        let done = roads.step(operation.name, |speaker, _| {
            let receipt = speaker.package(VariantId::MAIN, &sample)?;
            Ok(serde_json::to_value(receipt).unwrap())
        });
        if let Some(why) = done.refused() {
            wrong.push(format!("{}: пример не исполняется: {why}", operation.name));
            continue;
        }
        if roads.file() == before {
            wrong.push(format!("{}: пример ничего не изменил", operation.name));
        }
        wrong.extend(taken_back(&mut roads, operation.name, &before));
    }
    wrong.extend(roads.differences());
    assert_nothing(&wrong);
}

/// Держит названное исключение честным: права научатся спрашивать о каждом файле — проверка упадёт, и исключение уберут.
#[test]
fn a_folder_does_not_open_a_template_yet() {
    let demo = Demo::new();
    let operation = Operation::all().find(|own| own.name == CLOSED_BY_FOLDERS);
    let sample = [(CLOSED_BY_FOLDERS, demo.example(operation.unwrap()).input)];
    let accept = |speaker: &mut dyn Speaker, _: &std::path::Path| {
        let receipt = speaker.package(VariantId::MAIN, &sample)?;
        Ok(serde_json::to_value(receipt).unwrap())
    };
    let mut roads = Beside::open(&demo.project, &[Route::Kernel, Route::Service]);
    let before = roads.file();
    let mut wrong: Vec<String> = Vec::from_iter(why_not(&roads.step(CLOSED_BY_FOLDERS, accept)));
    wrong.extend(taken_back(&mut roads, CLOSED_BY_FOLDERS, &before));
    wrong.extend(roads.differences());
    assert_nothing(&wrong);
    let mut process = Beside::open(&demo.project, &[Route::Process]);
    let refused = why_not(&process.step(CLOSED_BY_FOLDERS, accept));
    assert_eq!(refused.as_deref(), Some("right.place_not_named"));
}

/// Одна отмена возвращает проект, каким он был до просьбы.
fn taken_back(roads: &mut Beside, name: &str, before: &str) -> Option<String> {
    roads.step(&format!("отмена {name}"), |speaker, _| {
        let receipt = speaker.take_back(VariantId::MAIN)?;
        Ok(serde_json::to_value(receipt).unwrap())
    });
    roads.not_returned(name, before)
}

fn assert_nothing(wrong: &[String]) {
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Просит об образце и ждёт, чем кончится работа, если просьба её завела. Отказ в ответе и неудача работы — один и тот же конец.
fn carry_out(act: &Act, speaker: &mut dyn Speaker, scene: Scene<'_>) -> Result<Value, Refusal> {
    let input = (act.input)(speaker, scene);
    let told = speaker.does(act.name, input)?;
    let one = told["job"].as_u64().into_iter();
    let many = told["jobs"].as_array().into_iter().flatten();
    let jobs: Vec<u64> = one.chain(many.filter_map(Value::as_u64)).collect();
    let ends: Vec<_> = jobs
        .into_iter()
        .map(|job| speaker.ended(JobId(job)))
        .collect();
    let shown = act
        .shown_by
        .map(|(reading, about)| speaker.read(reading, about(scene)));
    (act.then)(speaker, scene);
    Ok(json!({ "answer": told, "ends": ends, "shown": shown }))
}

/// Чем кончился образец: причина отказа, а нет её — вид отказа. `None` — сделано.
fn why_not(seen: &Traces) -> Option<String> {
    let ends = seen.told["done"]["ends"].as_array().into_iter().flatten();
    let mut failed = ends.filter_map(|end| end.get("refusal"));
    let refusal = seen.refused().or_else(|| failed.next())?;
    let reason = refusal["reason"].as_str().or(refusal["code"].as_str())?;
    Some(reason.to_owned())
}

/// То же обещание для действий и работ. Обещание «одна запись истории» держится отменой, «истории не касается» — проектом, который остался прежним.
#[test]
fn every_action_ends_the_same_on_three_roads() {
    let film = Film::new();
    let samples = samples::all();
    let same = samples
        .iter()
        .filter(|act| matches!(act.apart, Apart::Same));
    assert_nothing(&walk(&film, same, &ROUTES));
}

/// Прошёл по образцам всеми названными дорогами: что вышло не так.
fn walk<'a>(film: &Film, acts: impl Iterator<Item = &'a Act>, routes: &[Route]) -> Vec<String> {
    let mut roads = Beside::open(&film.project, routes);
    let described = roads.described();
    let mut wrong = Vec::new();
    for act in acts {
        let name = act.name;
        roads.step(&format!("перед {name}"), |speaker, folder| {
            (act.first)(speaker, Scene { film, folder });
            Ok(Value::Null)
        });
        let before = roads.file();
        if let Some(file) = act.moves_to {
            roads.move_to(file);
        }
        let seen = roads.step_awaiting(name, act.awaited(), |speaker, folder| {
            carry_out(act, speaker, Scene { film, folder })
        });
        let ended = why_not(&seen);
        let expected = match act.ends {
            Ends::Done => None,
            Ends::Refused(reason) => Some(reason.to_owned()),
        };
        if ended != expected {
            wrong.push(format!(
                "{name}: кончилось {ended:?}, а не {expected:?}: {}",
                seen.told
            ));
            continue;
        }
        if ended.is_some() {
            continue;
        }
        match described[name].history {
            HistoryEffect::OneStep if roads.file() == before => {
                wrong.push(format!("{name}: образец ничего не изменил"));
            }
            HistoryEffect::OneStep => wrong.extend(taken_back(&mut roads, name, &before)),
            HistoryEffect::None if act.changes_the_file() => {}
            HistoryEffect::None => wrong.extend(roads.not_returned(name, &before)),
        }
    }
    wrong.extend(roads.differences());
    wrong
}

/// Чего отдельный процесс без видеокарты, без моделей и без лишних прав сделать не может, в том он отказывает названной причиной, и проект после отказа прежний. А
/// у двух других дорог исполнители одни и те же, и выходит у них одно.
#[test]
fn what_a_separate_process_lacks_is_refused_honestly() {
    let film = Film::new();
    let samples = samples::all();
    let differing = || {
        samples
            .iter()
            .filter(|act| !matches!(act.apart, Apart::Same))
    };
    let mut wrong = walk(&film, differing(), &[Route::Kernel, Route::Service]);
    let mut process = Beside::open(&film.project, &[Route::Process]);
    for act in differing() {
        let reason = match act.apart {
            Apart::Refused(reason) => Some(reason),
            Apart::Done => None,
            Apart::Same => continue,
        };
        let name = act.name;
        process.step(name, |speaker, folder| {
            (act.first)(
                speaker,
                Scene {
                    film: &film,
                    folder,
                },
            );
            Ok(Value::Null)
        });
        let before = process.file();
        let seen = process.step(name, |speaker, folder| {
            carry_out(
                act,
                speaker,
                Scene {
                    film: &film,
                    folder,
                },
            )
        });
        let ended = why_not(&seen);
        if ended.as_deref() != reason {
            wrong.push(format!(
                "{name}: процесс ответил {ended:?}, а не {reason:?}: {}",
                seen.told
            ));
        }
        if process.file() != before {
            wrong.push(format!("{name}: отказ изменил проект"));
        }
    }
    assert_nothing(&wrong);
}

/// Новое имя без образца не пройдёт: образцы операций лежат в языке, а у остального — в таблице, и лишних в ней нет.
#[test]
fn every_name_has_a_sample() {
    let acts = samples::all();
    let mut known: Vec<String> = Operation::all()
        .map(|own| own.name.to_owned())
        .chain(acts.iter().map(|act| act.name.to_owned()))
        .collect();
    known.sort_unstable();
    let all: Vec<String> = super::coverage::doing_names().into_iter().collect();
    assert_eq!(known, all);
}

/// Чего ждать, все дороги рассказывают одинаково: описание каждой возможности и словарь причин.
#[test]
fn three_roads_offer_the_same() {
    let film = Film::new();
    let offers = ROUTES.map(|route| Road::beside(route, &film.project).offers());
    let [kernel, service, process] = offers;
    let wrong: Vec<String> = [(Route::Service, service), (Route::Process, process)]
        .into_iter()
        .flat_map(|(route, own)| {
            let paths = super::compare::apart(&kernel, &own, "");
            paths
                .into_iter()
                .map(move |path| format!("{route:?}: {path}"))
        })
        .collect();
    assert_nothing(&wrong);
}
