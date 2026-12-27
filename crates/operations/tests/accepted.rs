//! Всё, что язык принял, переживает файл: проект записывается и открывается таким же.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    Demo,
    random::{Dice, Words},
    run,
};
use document::{
    model::project::Project,
    project_file::{ProjectRecord, decode, encode},
};
use operations::{Operation, Performed, place_of, touched_between};
use serde_json::json;
use std::{collections::BTreeMap, env, panic, slice, sync::Mutex, thread};

/// Объекты, которые из файла вернулись не такими. Сверяют чтения: усы плавной точки пути после открытия считаются
/// заново и расходятся в последнем знаке, а смысла это не меняет.
fn changed_by_the_file(before: &Project, after: &Project) -> Vec<String> {
    let touched = touched_between(before, after, common::VARIANT);
    let changed = touched.iter().filter(|own| {
        let place = place_of(&own.place).unwrap();
        let input = json!({ "object": own.object });
        let read = |project| common::read_at(project, place, "object.get", &input);
        read(before) != read(after)
    });
    let named = changed.map(|own| format!("{} {:?}", own.object, own.properties));
    named.collect()
}

fn trouble_with(done: &Performed) -> Option<String> {
    let file = match encode(ProjectRecord::excerpt(&done.document)) {
        Ok(file) => file,
        Err(error) => return Some(format!("не записался: {error:?}")),
    };
    let read = match decode(&file) {
        Ok(read) => read,
        Err(error) => return Some(format!("не открылся: {error:?}")),
    };
    let changed = changed_by_the_file(&done.document, &read);
    (!changed.is_empty()).then(|| format!("открылся другим: {changed:?}"))
}

/// Сколько случайных входов достаётся каждой операции. Глубже ищут переменной окружения `ROUNDS`: тысячи находят то, до чего
/// сотня не доходит.
const ROUNDS: u64 = 100;

/// Что пошло не так у самого короткого входа с такой бедой.
#[derive(Default)]
struct Findings {
    accepted: usize,
    troubles: BTreeMap<String, String>,
}

impl Findings {
    fn note(&mut self, trouble: String, input: String) {
        let known = self
            .troubles
            .entry(trouble)
            .or_insert_with(|| input.clone());
        if input.len() < known.len() {
            *known = input;
        }
    }
}

#[test]
fn whatever_is_accepted_opens_from_the_file() {
    let demo = Demo::new();
    let words = Words::new(&demo, common::objects(&demo.project));
    let queue = Mutex::new(Operation::all().enumerate().collect::<Vec<_>>());
    let findings = Mutex::new(Findings::default());
    let rounds = env::var("ROUNDS").ok();
    let rounds = rounds.map_or(ROUNDS, |rounds| rounds.parse().unwrap());
    let probe = |number: usize, operation, round: u64| {
        let mut dice = Dice::new((number as u64) << 32 | round);
        let command = words.command(&demo, operation, &mut dice);
        let done = panic::catch_unwind(|| run(&demo.project, slice::from_ref(&command)));
        let trouble = match done {
            Err(_) => Some("паника".to_owned()),
            Ok(Err(_)) => return,
            Ok(Ok(done)) => {
                findings.lock().unwrap().accepted += 1;
                trouble_with(&done)
            }
        };
        if let Some(trouble) = trouble {
            let trouble = format!("{} {trouble}", operation.name);
            let input = command.input.to_string();
            findings.lock().unwrap().note(trouble, input);
        }
    };
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| {
                loop {
                    let next = queue.lock().unwrap().pop();
                    let Some((number, operation)) = next else {
                        break;
                    };
                    (0..rounds).for_each(|round| probe(number, operation, round));
                }
            });
        }
    });
    let Findings { accepted, troubles } = findings.into_inner().unwrap();
    let list: Vec<_> = troubles
        .iter()
        .map(|(what, input)| format!("{what}\n    {input}"))
        .collect();
    assert!(troubles.is_empty(), "{}", list.join("\n"));
    // Отказ на всё подряд прошёл бы проверку, ничего не проверив.
    let asked = Operation::all().count() * rounds as usize;
    assert!(accepted > asked / 2, "принято {accepted} из {asked}");
}
