//! Части документа под именами языка: по ним спорят и на них ссылаются.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, VARIANT, command, read, run};
use document::model::{
    dispute::{Part, Unit as ModelUnit},
    project::Project,
};
use operations::{Content, Fault, Operation, Unborn, reasons, unit_name, unit_of, value_of_unit};
use protocol::{ObjectId, Place, RefusalCode, Unit};
use serde_json::json;
use std::collections::BTreeSet;

fn unit(object: &str, part: Option<&str>) -> Unit {
    Unit {
        object: object.parse().unwrap(),
        place: Place::root(VARIANT),
        part: part.map(str::to_owned),
    }
}

/// Всё, что занимают правки языка: по примеру каждой операции.
fn claimed() -> Vec<(Project, ModelUnit)> {
    let demo = Demo::new();
    let done = Operation::all().map(|operation| {
        let done = run(&demo.project, &[demo.example(operation)]).unwrap();
        let claims = done.document.claims_since(&demo.project);
        let units: BTreeSet<_> = claims.iter().map(|claim| claim.unit).collect();
        (done.document, units)
    });
    done.flat_map(|(after, units)| {
        let own = units.into_iter().map(move |unit| (after.clone(), unit));
        own.collect::<Vec<_>>()
    })
    .collect()
}

/// Каждая часть, о которой документ умеет спорить, имеет имя, и по нему находится она же.
#[test]
fn every_part_has_a_name_that_finds_it() {
    let mut known = BTreeSet::new();
    for (after, unit) in claimed() {
        let name = unit_name(unit, VARIANT);
        let found = unit_of(&name, &after);
        // Убранного объекта в документе больше нет: на него уже не сослаться.
        let Ok(found) = found else {
            assert!(
                value_of_unit(&after, unit, Content::Shown, &Unborn::default()).is_none(),
                "{name:?}"
            );
            continue;
        };
        assert_eq!(found, unit, "{name:?}");
        known.insert((
            name.object.kind().word(),
            matches!(unit.part, Part::Key(..)),
        ));
    }
    for seen in [
        ("clip", true),
        ("clip", false),
        ("effect", false),
        ("project", false),
    ] {
        assert!(known.contains(&seen), "проверка не дошла до {seen:?}");
    }
}

/// Имя свойства из отчёта о правке годится и для `reads`: его присылают обратно как есть.
#[test]
fn a_property_from_a_receipt_is_a_part() {
    let demo = Demo::new();
    let (mut checked, mut unknown) = (0, BTreeSet::new());
    for operation in Operation::all() {
        let done = run(&demo.project, &[demo.example(operation)]).unwrap();
        for touched in &done.report.touched {
            for property in &touched.properties {
                let unit = Unit {
                    object: touched.object.clone(),
                    place: touched.place.clone(),
                    part: Some(property.clone()),
                };
                checked += 1;
                // Места могло и не стать: формат или вид убрали этой же правкой.
                let found = unit_of(&unit, &done.document);
                let is_unknown = |fault: Fault| fault.reason() == reasons::PART_UNKNOWN;
                if found.is_err_and(is_unknown) {
                    let kind = touched.object.kind().word();
                    unknown.insert(format!("{kind}: {property}"));
                }
            }
        }
    }
    assert!(unknown.is_empty(), "{unknown:#?}");
    assert!(checked > 100, "{checked}");
}

/// Чужому объекту, чужой части и выдуманному имени отказывают словами, а не молчанием.
#[test]
fn an_unknown_part_is_refused() {
    let demo = Demo::new();
    let clip = demo.roles["clip:5"].clone();
    for part in [
        "nonsense",
        "look.nonsense",
        "animation.opacity@soon",
        "fades@1s",
        "",
    ] {
        let fault = unit_of(&unit(&clip, Some(part)), &demo.project).unwrap_err();
        assert_eq!(fault.reason(), reasons::PART_UNKNOWN, "{part}");
    }
    let refusal = unit_of(&unit("clip:999999", None), &demo.project).unwrap_err();
    let refusal = protocol::Refusal::from(refusal);
    assert_eq!(refusal.code, RefusalCode::NotFound);
    assert_eq!(refusal.field.as_deref(), Some("object"));
    let motion = demo.roles["motion:1"].clone();
    let fault = unit_of(&unit(&motion, None), &demo.project).unwrap_err();
    assert_eq!(fault.reason(), reasons::OBJECT_WRONG_KIND);
}

/// Значение части — то же, что в чтении объекта. Обе оси места — одна часть, а чужим глазам текст не показывают.
#[test]
fn a_part_tells_its_value() {
    let demo = Demo::new();
    let title = demo.roles["clip:5"].clone();
    let whole = read(&demo.project, "object.get", &json!({ "object": title }));
    let value = |part: Option<&str>, content| {
        let unit = unit_of(&unit(&title, part), &demo.project).unwrap();
        value_of_unit(&demo.project, unit, content, &Unborn::default())
    };
    let fades = value(Some("fades"), Content::Shown);
    assert_eq!(fades.as_ref(), Some(&whole["fades"]));
    let place = value(Some("look.position_y"), Content::Shown).unwrap();
    assert_eq!(place["look.position_x"], whole["look"]["position_x"]);
    assert_eq!(place["look.position_y"], whole["look"]["position_y"]);
    assert_eq!(value(None, Content::Shown), Some(whole.clone()));

    let words = value(Some("text.letters"), Content::Shown).unwrap();
    assert_eq!(words["content.text.text"], whole["content"]["text"]["text"]);
    let hidden = value(Some("text.letters"), Content::Hidden).unwrap();
    assert_eq!(
        hidden["content.text.text"],
        json!({"$hidden": "read_content"})
    );

    let gone: ObjectId = title.parse().unwrap();
    let delete = command("clip.delete", json!({ "clips": [gone] }));
    let after = run(&demo.project, &[delete]).unwrap().document;
    let was = unit_of(&unit(&title, Some("fades")), &demo.project).unwrap();
    assert_eq!(
        value_of_unit(&after, was, Content::Shown, &Unborn::default()),
        None
    );
}
