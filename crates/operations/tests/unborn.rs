//! Созданное пробой зовётся именами, которые никому больше не достанутся.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, VARIANT, command, run};
use document::model::{
    knowledge::Knowledge,
    project::{Place, SequenceId},
};
use operations::{Operation, Shelf, Unborn, answer, place_name};
use protocol::{Command, ObjectId, Sequence};
use serde_json::{Value, json};

fn is_numbered(value: &Value, first: u64) -> Vec<String> {
    let text = value.to_string();
    let words = text.split('"').filter(|word| word.contains(':'));
    let objects = words.filter_map(|word| Some((word, word.parse::<ObjectId>().ok()?)));
    let unborn = objects.filter(|(word, object)| {
        let number = word.split_once(':').unwrap().1.split('/').next().unwrap();
        let number = number.parse::<u64>().ok();
        !matches!(object, ObjectId::New { .. }) && number.is_some_and(|own| own >= first)
    });
    unborn.map(|(word, _)| word.to_owned()).collect()
}

/// Каждая операция языка, выполненная пробой: в отчёте и в чтении созданного нет ни одного номера, который достанется
/// другому, а по имени из отчёта читается ровно созданное.
#[test]
fn a_probe_never_names_a_number() {
    let demo = Demo::new();
    let first = demo.project.free_number();
    let mut read = 0;
    for operation in Operation::all() {
        let command = Command {
            created_as: Some("it".to_owned()),
            ..demo.example(operation)
        };
        let done = run(&demo.project, &[command]).unwrap();
        let unborn = Unborn::between(&demo.project, &done.document);
        let report = unborn.report(done.report.clone());
        let told = json!({
            "created": report.created, "touched": report.touched, "consequences": report.consequences,
        });
        assert_eq!(is_numbered(&told, first), [""; 0], "{}", operation.name);
        for (created, own) in report.created.iter().zip(&done.report.created) {
            assert_eq!(unborn.real(&created.object).as_ref(), Some(&own.object));
            let ObjectId::New { .. } = created.object else {
                continue;
            };
            let mut input = json!({ "object": created.object });
            unborn.input("object.get", &mut input);
            assert_eq!(input, json!({ "object": own.object }));
            let shelf = Shelf {
                document: &done.document,
                knowledge: &Knowledge::default(),
                place: Place::MAIN,
            };
            let Ok(mut answer) = answer(shelf, "object.get", &input, None) else {
                continue;
            };
            unborn.answer("object.get", &mut answer.items);
            assert_eq!(
                is_numbered(&answer.items, first),
                [""; 0],
                "{}",
                operation.name
            );
            read += 1;
        }
    }
    assert!(read > 20, "{read}");
}

/// Монтаж новой графики зовётся её именем из пробы и находится по нему. Чужой счёт остаётся неизвестным.
#[test]
fn a_new_montage_has_a_place() {
    let demo = Demo::new();
    let fold = command("graphic.fold", json!({ "clips": [demo.roles["clip:5"]] }));
    let done = run(&demo.project, &[fold]).unwrap();
    let unborn = Unborn::between(&demo.project, &done.document);
    let report = unborn.report(done.report.clone());
    let mut places = report.touched.iter().map(|touched| touched.place.sequence);
    assert!(places.any(|sequence| matches!(sequence, Sequence::New(_))));
    let mut places = report.touched.iter().map(|touched| touched.place.sequence);
    let first = demo.project.free_number();
    assert!(places.all(|sequence| !matches!(sequence, Sequence::Compound(own) if own >= first)));
    let compound = done.document.compounds().last().unwrap().id();
    let place = Place {
        sequence: SequenceId::Compound(compound),
        ..Place::MAIN
    };
    let place = place_name(place, VARIANT);
    let shown = unborn.place(place.clone());
    assert!(matches!(shown.sequence, Sequence::New(_)), "{shown:?}");
    assert_eq!(unborn.real_place(shown), place);
    let unknown = protocol::Place {
        sequence: Sequence::New(999),
        ..place
    };
    assert_eq!(unborn.real_place(unknown.clone()), unknown);
}

/// У жеста номера взяты кусками, между которыми чужие. Счёт сквозной, а чужое остаётся при своём имени.
#[test]
fn numbers_taken_in_runs_are_counted_through() {
    let unborn = Unborn::numbered(vec![10..12, 20..23]);
    for (number, name) in [
        (10, "clip:new-1"),
        (11, "clip:new-2"),
        (12, "clip:12"),
        (19, "clip:19"),
        (20, "clip:new-3"),
        (22, "clip:new-5"),
        (23, "clip:23"),
    ] {
        let own = ObjectId::Clip(number);
        let shown = unborn.name(own.clone());
        assert_eq!(shown.to_string(), name);
        assert_eq!(unborn.real(&shown), Some(own));
    }
    let far: ObjectId = "clip:new-6".parse().unwrap();
    assert_eq!(unborn.real(&far), None);
    let nothing: ObjectId = "clip:new-0".parse().unwrap();
    assert_eq!(unborn.real(&nothing), None);
}
