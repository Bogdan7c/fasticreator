//! Дороги рядом. Шаг делают все, и сверяют каждую с первой.
use super::super::{compare::apart, speaker::Speaker};
use super::road::{Road, Route, Traces};
use crate::{
    model::{
        identity::{ProjectId, ProjectIdentity},
        project::Project,
    },
    project_file::{AtomicProjectWriter, ProjectRecord, save_document},
    test_support::{DirectEdits as _, TempDir},
};
use protocol::{Capability, Refusal};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

/// Сколько мест разницы называют на один шаг: дальше они повторяют друг друга.
const NAMED: usize = 6;

pub(super) struct Beside {
    roads: Vec<(Route, Road)>,
    found: Vec<String>,
}

impl Beside {
    pub(super) fn open(project: &Project, routes: &[Route]) -> Self {
        let film = film_of(project);
        let roads = routes
            .iter()
            .map(|route| (*route, Road::open(*route, &film)));
        let mut beside = Self {
            roads: roads.collect(),
            found: Vec::new(),
        };
        // Открыть и записать — ничего не изменить.
        beside.step("открыли и записали", |_, _| Ok(Value::Null));
        let film = String::from_utf8(film).unwrap();
        let changed = beside.not_returned("открыли и записали", &film);
        beside.found.extend(changed);
        beside
    }

    /// Просит об одном и том же каждую дорогу. Отдаёт увиденное на прямой, а чем разошлись остальные, помнит до [`differences`](Self::differences).
    pub(super) fn step(
        &mut self,
        name: &str,
        what: impl Fn(&mut dyn Speaker, &Path) -> Result<Value, Refusal>,
    ) -> Traces {
        self.step_awaiting(name, &[], what)
    }

    /// То же, а шаг не кончен, пока все дороги не рассказали и названное.
    pub(super) fn step_awaiting(
        &mut self,
        name: &str,
        awaited: &[&str],
        what: impl Fn(&mut dyn Speaker, &Path) -> Result<Value, Refusal>,
    ) -> Traces {
        let mut seen = self
            .roads
            .iter_mut()
            .map(|(route, road)| (*route, road.step(&what, awaited)));
        let (_, first) = seen.next().unwrap();
        for (route, own) in seen {
            let paths = differing(&first, &own);
            self.found.extend(named(name, route, &paths));
        }
        first
    }

    /// Дальше проект у каждой дороги живёт в этом файле её папки.
    pub(super) fn move_to(&mut self, name: &str) {
        for (_, road) in &mut self.roads {
            road.moves_to(name);
        }
    }

    /// Описание каждой возможности, как его даёт первая дорога.
    pub(super) fn described(&mut self) -> BTreeMap<String, Capability> {
        let offers = self.roads[0].1.offers();
        let list: Vec<Capability> = serde_json::from_value(offers["list"].clone()).unwrap();
        list.into_iter().map(|own| (own.id.clone(), own)).collect()
    }

    /// Файл проекта на первой дороге.
    pub(super) fn file(&self) -> String {
        self.roads[0].1.written()
    }

    /// Чем проект после отмены отличается от прежнего. Выданные номера не выдают заново, и счётчик назад не идёт.
    pub(super) fn not_returned(&self, name: &str, before: &str) -> Option<String> {
        let read = |text: &str| {
            let mut file: Value = serde_json::from_str(text).unwrap();
            file["project"]["next_number"] = Value::Null;
            file
        };
        let left = apart(&read(before), &read(&self.file()), "");
        let left = &left[..left.len().min(NAMED)];
        (!left.is_empty()).then(|| format!("{name}: отмена вернула не всё: {left:?}"))
    }

    /// Чем дороги разошлись за всё время. В конце сверяют и всё, что они написали рядом с проектом.
    pub(super) fn differences(mut self) -> Vec<String> {
        let mut wrote = self
            .roads
            .iter()
            .map(|(route, road)| (*route, json!(road.wrote())));
        let (_, first) = wrote.next().unwrap();
        for (route, own) in wrote {
            let paths = apart(&first, &own, "файлы");
            self.found.extend(named("написанное", route, &paths));
        }
        self.found
    }
}

/// Личность проекта, с которого начинают все.
pub(super) fn first_identity() -> ProjectIdentity {
    ProjectIdentity::new(ProjectId::from_random(1))
}

/// Файл, с которого начинает каждая дорога. Он один на всех и уже с личностью: проект без неё каждый открывший называет по-своему.
pub(super) fn film_of(project: &Project) -> Vec<u8> {
    // Опустевшие дорожки убирают уже при открытии: здесь речь не о них.
    let mut project = project.clone();
    project.remove_all_empty_tracks();
    let folder = TempDir::new("roads-from");
    let file = folder.file("film.fcreator");
    let record = ProjectRecord::of_project(&project, Some(first_identity()));
    save_document(record, &file, &AtomicProjectWriter::new()).unwrap();
    std::fs::read(file).unwrap()
}

/// Одна строка о том, чем дорога разошлась с прямой.
fn named(what: &str, route: Route, paths: &[String]) -> Option<String> {
    let shown = paths[..paths.len().min(NAMED)].join("\n    ");
    (!paths.is_empty()).then(|| format!("{what}, {route:?}:\n    {shown}"))
}

fn differing(one: &Traces, other: &Traces) -> Vec<String> {
    let mut paths = apart(&one.told, &other.told, "ответ");
    let events = |own: &Traces| json!(own.events);
    paths.extend(apart(&events(one), &events(other), "события"));
    paths.extend(apart(&one.history, &other.history, "история"));
    if one.file != other.file {
        let read = |own: &Traces| serde_json::from_str::<Value>(&own.file).unwrap();
        let places = apart(&read(one), &read(other), "файл");
        // Разобранное совпало, а байты нет: разошёлся порядок или запись чисел.
        if places.is_empty() {
            paths.push("файл: те же значения записаны иначе".to_owned());
        }
        paths.extend(places);
    }
    paths
}
