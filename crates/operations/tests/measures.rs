//! То, что окно меряет и записывает само, клиент получает чтением: границы видимого, кусок монтажа, шаблон графики. Меры,
//! которых он не назвал, программа снимает так же, как окно.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, read, run};
use document::model::project::Project;
use serde_json::{Value, json};

fn asked(demo: &Demo, project: &Project, query: &str, input: Value) -> Value {
    read(project, query, &demo.cast(input))
}

fn done(demo: &Demo, project: &Project, commands: &[(&str, Value)]) -> Project {
    let commands: Vec<_> = commands
        .iter()
        .map(|(op, input)| command(op, demo.cast(input.clone())))
        .collect();
    let done = run(project, &commands).unwrap_or_else(|refusal| panic!("{refusal:?}"));
    done.document
}

fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .unwrap_or_else(|| panic!("{value} — не число"))
}

fn close(one: f64, other: f64) -> bool {
    (one - other).abs() < 0.05
}

/// Запись без номеров: у вернувшегося клипа они новые.
fn unnumbered(value: &Value) -> Value {
    match value {
        Value::String(text) => match text.split_once(':') {
            Some((kind, number)) if number.parse::<u64>().is_ok() => json!(kind),
            _ => value.clone(),
        },
        Value::Array(items) => items.iter().map(unnumbered).collect(),
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields = fields.map(|(name, field)| (name.clone(), unnumbered(field)));
            Value::Object(fields.collect())
        }
        plain => plain.clone(),
    }
}

#[test]
fn the_bounds_of_a_clip_are_what_is_seen() {
    let demo = Demo::new();
    let new = json!({ "content": { "shape": { "kind": "rectangle", "values": { "width": 400, "height": 200 } } },
        "look": { "position_x": 200 }, "timeline": { "start": "0s", "end": "2s" } });
    let placed = run(
        &demo.project,
        &[command("clip.connect", json!({ "new": new }))],
    )
    .unwrap();
    let clips = json!([placed.report.created[0].object, "clip:4"]);
    let bounds = json!({ "clips": clips, "at": "1s" });
    let bounds = asked(&demo, &placed.document, "clip.bounds", bounds);
    let shape = &bounds["clips"][0]["inside"];
    assert!(close(number(&shape["size"]["x"]), 400.0), "{shape}");
    assert!(close(number(&shape["size"]["y"]), 200.0), "{shape}");
    // Фигуру сдвинули вправо: внутри клипа она прежняя, а в кадре — уже нет.
    assert!(close(number(&shape["center"]["x"]), 0.0), "{shape}");
    assert!(
        close(number(&bounds["on_frame"]["center"]["x"]), 200.0),
        "{bounds}"
    );
    // У звука видеть нечего.
    assert_eq!(bounds["clips"][1].get("inside"), None);
}

#[test]
fn a_deleted_piece_comes_back_from_its_record() {
    let demo = Demo::new();
    let before = asked(
        &demo,
        &demo.project,
        "object.get",
        json!({ "object": "clip:5" }),
    );
    let record = asked(
        &demo,
        &demo.project,
        "clip.fragment",
        json!({ "clips": ["clip:5"] }),
    );
    let after = done(
        &demo,
        &demo.project,
        &[("clip.delete", json!({ "clips": ["clip:5"] }))],
    );
    let paste = command("clip.paste", json!({ "fragment": record, "at": "0s" }));
    let pasted = run(&after, &[paste]).unwrap();
    let clip = pasted
        .report
        .created
        .iter()
        .map(|named| named.object.to_string());
    let clip = clip
        .into_iter()
        .find(|name| name.starts_with("clip:"))
        .unwrap();
    let back = read(&pasted.document, "object.get", &json!({ "object": clip }));
    let (mut before, mut back) = (unnumbered(&before), unnumbered(&back));
    for clip in [&mut before, &mut back] {
        // Место на дорожках выбирает вставка.
        clip.as_object_mut().unwrap().remove("track");
    }
    assert_eq!(back, before);
}

/// Имя графики, которую клип показывает.
fn graphic_of(clip: &Value) -> String {
    let content = clip["content"].to_string();
    let from = content.find("compound:").unwrap();
    let name = content[from..].split('"').next();
    name.unwrap().to_owned()
}

#[test]
fn a_graphic_travels_as_a_template() {
    let demo = Demo::new();
    let mut template = asked(
        &demo,
        &demo.project,
        "template.get",
        json!({ "clip": "clip:9" }),
    );
    // У графики, которую шаблоном ещё не сохраняли, отметки нет: её даёт хранилище шаблонов.
    template["mark"] = json!({ "key": "00000000000000b1", "edition": "0000000000000001" });
    let accept = json!({ "template": template, "delivery": { "place": { "at": "20s" } } });
    let shelves = [Demo::empty(), demo.project.clone()];
    for project in shelves {
        let taken = run(&project, &[command("template.accept", accept.clone())]).unwrap();
        let clip = taken
            .report
            .created
            .iter()
            .map(|named| named.object.to_string());
        let clip = clip
            .into_iter()
            .find(|name| name.starts_with("clip:"))
            .unwrap();
        let clip = read(&taken.document, "object.get", &json!({ "object": clip }));
        assert_eq!(clip["timeline"]["start"], "20s");
        let mine = json!({ "object": graphic_of(&clip) });
        let mine = read(&taken.document, "object.get", &mine);
        let own = json!({ "object": "compound:1" });
        let own = asked(&demo, &demo.project, "object.get", own);
        let (mine, own) = (
            mine["name"].as_str().unwrap(),
            own["name"].as_str().unwrap(),
        );
        // Второй графике с тем же именем дают номер.
        assert!(mine.starts_with(own), "{mine} вместо {own}");
    }
}

#[test]
fn an_unnamed_measure_is_taken_as_the_window_takes_it() {
    let demo = Demo::new();
    let clips = json!(["clip:5", "clip:6"]);
    let bounds = asked(
        &demo,
        &demo.project,
        "clip.bounds",
        json!({ "clips": clips, "at": "1s" }),
    );
    let middle = &bounds["on_frame"]["center"];
    for (op, input, field) in [
        (
            "group.make",
            json!({ "clips": clips, "at": "1s" }),
            "middle",
        ),
        ("graphic.fold", json!({ "clips": ["clip:8"] }), "center"),
    ] {
        let mut named = input.clone();
        named[field] = match op {
            "group.make" => middle.clone(),
            _ => {
                let own = json!({ "clips": input["clips"], "at": "0s" });
                asked(&demo, &demo.project, "clip.bounds", own)["on_frame"]["center"].clone()
            }
        };
        let taken = done(&demo, &demo.project, &[(op, input)]);
        assert!(taken == done(&demo, &demo.project, &[(op, named)]), "{op}");
    }
}

/// Титр вырос от своего края, а на экране его середина осталась, где была.
#[test]
fn a_retyped_title_is_held_in_place() {
    let demo = Demo::new();
    let align = (
        "title.align",
        json!({ "clip": "clip:5", "alignment": "left" }),
    );
    let project = done(&demo, &demo.project, &[align]);
    let middle = |project: &Project| {
        let input = json!({ "clips": ["clip:5"], "at": "4s" });
        let bounds = asked(&demo, project, "clip.bounds", input);
        number(&bounds["on_frame"]["center"]["x"])
    };
    let longer = json!({ "clip": "clip:5", "text": "Hello 100 and many more words" });
    let retyped = ("title.write", longer);
    let drifted = done(&demo, &project, std::slice::from_ref(&retyped));
    let hold = ("clip.hold_in_place", json!({ "clip": "clip:5" }));
    let held = done(&demo, &project, &[retyped, hold]);
    assert!(
        close(middle(&held), middle(&project)),
        "{} и {}",
        middle(&held),
        middle(&project)
    );
    assert!(
        !close(middle(&drifted), middle(&project)),
        "двигать было нечего"
    );
}

/// Плашка облегает титр: его видно внутри неё целиком.
#[test]
fn a_plate_without_measures_covers_the_title() {
    let demo = Demo::new();
    let wrap = json!({ "plate": "clip:6", "titles": ["clip:5"], "at": "1s" });
    let project = done(&demo, &demo.project, &[("plate.wrap", wrap)]);
    let seen = |clip: &str| {
        let bounds = asked(
            &demo,
            &project,
            "clip.bounds",
            json!({ "clips": [clip], "at": "2s" }),
        );
        let area = &bounds["on_frame"];
        ["x", "y"].map(|axis| {
            let (middle, half) = (
                number(&area["center"][axis]),
                number(&area["size"][axis]) / 2.0,
            );
            (middle - half, middle + half)
        })
    };
    for (plate, title) in seen("clip:6").into_iter().zip(seen("clip:5")) {
        assert!(
            plate.0 <= title.0 && plate.1 >= title.1,
            "{plate:?} не закрывает {title:?}"
        );
    }
}
