//! Чтения: ответ отвечает своей схеме, страницы складываются в целое, значение ручки названо вместе с источником.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, objects, read, run, spoil::spoil};
use document::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};
use operations::{
    Answer, Query, Shelf, answer, hide_content,
    language::{COMMON_READING_REFUSALS, fits_output},
};
use protocol::{Command, ObjectId, Page, Refusal};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn ask(
    project: &Project,
    place: Place,
    query: &str,
    input: &Value,
    page: Option<&Page>,
) -> Result<Answer, Refusal> {
    let shelf = Shelf {
        document: project,
        knowledge: &Knowledge::default(),
        place,
    };
    answer(shelf, query, input, page)
}

/// Вход примера с настоящими именами.
fn input_of(demo: &Demo, query: &str) -> Value {
    let description = Query::LIST.iter().find(|own| own.name == query).unwrap();
    demo.cast((description.example)())
}

#[test]
fn every_reading_answers_by_its_schema() {
    let demo = Demo::new();
    for query in Query::LIST {
        let input = input_of(&demo, query.name);
        let read = ask(&demo.project, Place::MAIN, query.name, &input, None);
        let read = read.unwrap_or_else(|refusal| panic!("{}: {refusal:?}", query.name));
        assert_eq!(read.items.is_array(), query.is_paged, "{}", query.name);
        let is_empty = read.items.as_array().is_some_and(Vec::is_empty);
        assert!(!is_empty, "{}: демо не показывает ничего", query.name);
        assert!(
            fits_output(query.name, &read.items),
            "{}: {}",
            query.name,
            read.items
        );
    }
}

#[test]
fn every_object_can_be_read_whole() {
    let demo = Demo::new();
    let found = objects(&demo.project);
    let kinds: BTreeSet<_> = found.iter().map(|object| object.kind().word()).collect();
    // Общие правки, папки, движения, связи, булавки, зоны и силы находятся через клипы.
    let all = [
        "clip",
        "compound",
        "effect",
        "effect_folder",
        "force",
        "format",
        "instrument",
        "link_group",
        "look",
        "marker",
        "mask",
        "media",
        "motion",
        "note",
        "pattern",
        "pin",
        "project",
        "shared_effect",
        "table",
        "track",
        "tracked_object",
        "transition",
        "zone",
    ];
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), all);
    for object in found {
        let whole = read(&demo.project, "object.get", &json!({ "object": object }));
        // Клипы и дорожки внутри графики читают из её места.
        if whole.is_null() {
            let input = json!({ "object": object });
            let mut inside = ["compound:1", "compound:2", "compound:3"].iter();
            let is_read = inside.any(|graphic| {
                let place = demo.inside(graphic);
                ask(&demo.project, place, "object.get", &input, None).is_ok()
            });
            assert!(is_read, "{object} не читается ниоткуда");
            continue;
        }
        assert!(fits_output("object.get", &whole), "{object}: {whole}");
    }
}

#[test]
fn pages_add_up_to_the_whole_list() {
    let demo = Demo::new();
    let whole = read(&demo.project, "clip.list", &json!({}));
    let whole = whole.as_array().unwrap();
    let (mut rows, mut after, mut pages) = (Vec::new(), None, 0);
    loop {
        let page = Page { most: 5, after };
        let read = ask(
            &demo.project,
            Place::MAIN,
            "clip.list",
            &json!({}),
            Some(&page),
        )
        .unwrap();
        let items = read.items.as_array().unwrap();
        assert!(items.len() == 5 || read.next.is_none());
        rows.extend(items.iter().cloned());
        pages += 1;
        after = read.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(pages, whole.len().div_ceil(5));
    assert_eq!(&rows, whole);
    let broken = Page {
        most: 5,
        after: Some("100000".to_owned()),
    };
    let refused = ask(
        &demo.project,
        Place::MAIN,
        "clip.list",
        &json!({}),
        Some(&broken),
    );
    assert_eq!(refused.unwrap_err().reason.as_deref(), Some("page.broken"));
}

#[test]
fn a_reading_names_exactly_the_refusals_it_gives() {
    let demo = Demo::new();
    let objects = objects(&demo.project);
    let mut wrong = Vec::new();
    for query in Query::LIST {
        let mut given = BTreeSet::new();
        let example = input_of(&demo, query.name);
        let named = ["object", "owner", "effect", "track"]
            .iter()
            .find(|field| example.get(**field).is_some());
        let mut inputs = Vec::new();
        spoil(&example, &objects, &mut |input| inputs.push(input));
        // Имя объекта любого вида: свои и те, которых нет.
        for object in named
            .into_iter()
            .flat_map(|field| objects.iter().map(move |own| (field, own)))
        {
            let (field, object) = object;
            let name = object.to_string();
            let gone = name
                .trim_end_matches(|letter: char| letter.is_ascii_digit())
                .to_owned()
                + "999999";
            inputs.extend([name, gone].map(|name| json!({ *field: name })));
        }
        for input in inputs {
            let read = ask(&demo.project, Place::MAIN, query.name, &input, None);
            if let Err(refusal) = read {
                given.insert(refusal.reason.unwrap().to_string());
            }
        }
        given.retain(|reason| !COMMON_READING_REFUSALS.contains(&reason.as_str()));
        let named: BTreeSet<_> = query.refusals.iter().map(|own| (*own).to_owned()).collect();
        if given != named {
            let given: Vec<_> = given.into_iter().collect();
            wrong.push(format!("{} {}", query.name, given.join(" ")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let unknown = ask(&demo.project, Place::MAIN, "clip.guess", &json!({}), None).unwrap_err();
    assert_eq!(unknown.reason.as_deref(), Some("reading.unknown"));
}

fn knob(project: &Project, clip: &str, at: &str, name: &str) -> Value {
    let page = json!({ "clip": clip, "at": at });
    let knobs = read(project, "clip.knobs", &page);
    let mut knobs = knobs.as_array().unwrap().iter();
    let found = knobs.find(|knob| knob["knob"] == name);
    found.unwrap_or_else(|| panic!("нет ручки {name}")).clone()
}

/// Ключи непрозрачности клипа в демо: 100 в начале, 50 через секунду.
#[test]
fn a_knob_is_read_at_a_moment_together_with_its_source() {
    let demo = Demo::new();
    let project = &demo.project;
    let film = demo.name("clip:1");
    let [first, middle, last] =
        ["0s", "0.5s", "1s"].map(|at| knob(project, film, at, "opacity")["now"].as_f64().unwrap());
    assert_eq!([first, last], [100.0, 50.0]);
    assert!(middle > 50.0 && middle < 100.0);
    assert_eq!(knob(project, film, "0s", "opacity")["source"], "keys");
    assert_eq!(knob(project, film, "0s", "scale")["source"], "constant");
    // Формула в демо — «time * 10».
    let led = knob(project, demo.name("clip:6"), "2s", "rotation");
    assert_eq!(
        (&led["source"], led["now"].as_f64()),
        (&json!("formula"), Some(20.0))
    );
    let limits = &knob(project, film, "0s", "opacity")["shape"]["number"];
    assert_eq!(limits["limits"], json!({ "least": 0.0, "most": 100.0 }));
    assert_eq!(limits["unit"], "percent");
    let place = knob(project, film, "0s", "position");
    assert_eq!(place["shape"]["vector"]["unit"], "project_pixels");

    let lead = |from: Value| {
        let input =
            json!({ "clip": demo.name("clip:15"), "knob": "opacity", "lead": { "from": from } });
        let done = run(project, &[command("knob.lead", input)]).unwrap();
        knob(&done.document, demo.name("clip:15"), "1s", "opacity")["source"].clone()
    };
    let other = json!({ "pieces": [{ "clip": film, "knob": "opacity" }] });
    assert_eq!(lead(json!({ "knob": other })), "knob");
    let hears = json!({ "low": 20, "high": 200, "hears": "loudness", "quiet": 10, "fade": "0.2s" });
    assert_eq!(lead(json!({ "sound": hears })), "sound");
}

/// Одна копия графики поставила себе своё, другая показывает то, что стоит внутри.
#[test]
fn a_copy_tells_its_own_value_from_the_one_inside() {
    let demo = Demo::new();
    let name = |clip: &str| demo.name(clip).to_owned();
    let knobs = read(
        &demo.project,
        "clip.outside",
        &json!({ "clip": name("clip:9") }),
    );
    let knobs = knobs.as_array().unwrap();
    let words = knobs
        .iter()
        .find(|knob| knob["home"].get("words").is_some())
        .unwrap();
    assert_eq!(words["home"], json!({ "words": "Имя" }));
    assert_eq!(words["own"], json!({ "words": "Гость" }));
    let shown = knobs.iter().map(|knob| &knob["knob"]);
    let opacity = shown
        .map(|knob| knob.as_str().unwrap())
        .find(|knob| knob.starts_with("knob-"));
    let opacity = opacity.unwrap();
    let outside = format!("outside.{opacity}");
    let input = json!({ "clip": name("clip:9"), "values": { opacity: { "knob": 30.0 } } });
    let done = run(&demo.project, &[command("outside.set", input)])
        .unwrap()
        .document;
    let own = knob(&done, &name("clip:9"), "0s", &outside);
    let other = knob(&done, &name("clip:23"), "0s", &outside);
    assert_eq!(
        (&own["source"], own["now"].as_f64()),
        (&json!("own_of_copy"), Some(30.0))
    );
    assert_eq!(
        (&other["source"], other["now"].as_f64()),
        (&json!("graphic"), Some(100.0))
    );
}

/// Чтение из формата кадра показывает клип таким, каким его видно в нём.
#[test]
fn a_clip_is_read_as_its_place_shows_it() {
    let demo = Demo::new();
    let Ok(ObjectId::Format(format)) = demo.name("format:format-1").parse() else {
        panic!("формат зовётся не по-форматному");
    };
    let format = Place {
        format: property::Id::new(format.as_str()),
        ..Place::MAIN
    };
    let input = json!({ "object": demo.name("clip:1") });
    let read = |place| {
        ask(&demo.project, place, "object.get", &input, None)
            .unwrap()
            .items
    };
    let (main, other) = (read(Place::MAIN), read(format));
    assert_ne!(main["look"]["position_x"], other["look"]["position_x"]);
    assert_eq!(other["look"]["position_x"], 40.0);
    assert!(main.get("format").is_none());
    assert_eq!(other["format"]["parts"], json!(["position"]));
}

/// Состав группы и то, кого вырезает маска, записаны у других клипов. Читают их у самой группы и у самой маски.
#[test]
fn a_group_names_its_members_and_a_mask_the_clips_it_cuts() {
    let demo = Demo::new();
    let [one, another] = ["clip:5", "clip:6"].map(|clip| demo.name(clip));
    let gathered = json!({
        "clips": [one, another],
        "at": "1s",
        "middle": { "x": 0.0, "y": 0.0 },
    });
    let edited = |edit: Command| run(&demo.project, &[edit]).unwrap().document;
    let grouped = edited(command("group.make", gathered));
    let whole =
        |project: &Project, clip: &str| read(project, "object.get", &json!({ "object": clip }));
    let group = whole(&grouped, one)["belonging"]["pieces"][0].clone();
    let group = group.as_str().unwrap();
    let mut members = whole(&grouped, group)["members"]
        .as_array()
        .unwrap()
        .clone();
    members.sort_by_key(Value::to_string);
    assert_eq!(members, [json!(one), json!(another)]);

    let cut = demo.name("clip:1");
    let masked = json!({ "clip": cut, "matte": { "pieces": [another], "reading": "shape" } });
    let masked = edited(command("clip.set_matte", masked));
    assert_eq!(whole(&masked, another)["cuts"], json!([cut]));
    assert!(whole(&masked, one).get("cuts").is_none());
}

/// Общее ли у клипов содержимое, говорит сама графика: она называет всех, кто её показывает.
#[test]
fn a_graphic_names_every_clip_that_shows_it() {
    let demo = Demo::new();
    let graphics = read(&demo.project, "graphic.list", &json!({}));
    let mut shared = 0;
    for graphic in graphics.as_array().unwrap() {
        let named: Vec<&str> = graphic["clips"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        shared += named.len();
        for clip in named {
            let own = demo.project.clips_everywhere().find(|own| {
                let id = own.id().value();
                clip == format!("clip:{id}")
            });
            let compound = own.unwrap().compound().unwrap().value();
            assert_eq!(graphic["graphic"], format!("compound:{compound}"));
        }
    }
    let shown = demo.project.clips_everywhere();
    let shown = shown.filter(|clip| clip.compound().is_some()).count();
    assert!(shown > 1, "демо должно показывать графику");
    assert_eq!(shared, shown);
}

/// Без права на содержимое в ответах не остаётся ни одного слова, названия или пути человека.
#[test]
fn hidden_content_leaves_no_words_of_the_person() {
    let demo = Demo::new();
    let words = [
        "Hello",
        "Имя",
        "Гость",
        "interview",
        "/project/",
        "Табличка",
        "Привет",
        "Продажи",
        "Январь",
        "Вывеска",
        "Вертикальный",
        "круг",
        "Логотип",
        "плёнка",
    ];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut check = |query: &str, input: &Value| {
        let mut items = ask(&demo.project, Place::MAIN, query, input, None)
            .unwrap()
            .items;
        let open = items.to_string();
        seen.extend(words.iter().filter(|word| open.contains(**word)));
        hide_content(query, &mut items);
        let hidden = items.to_string();
        let left: Vec<_> = words
            .iter()
            .filter(|word| hidden.contains(**word))
            .collect();
        assert!(left.is_empty(), "{query} {input}: {left:?} в {hidden}");
    };
    for query in Query::LIST {
        check(query.name, &input_of(&demo, query.name));
    }
    for clip in objects(&demo.project) {
        if !read(&demo.project, "object.get", &json!({ "object": clip })).is_null() {
            check("object.get", &json!({ "object": clip }));
        }
    }
    assert_eq!(seen.len(), words.len(), "видели только {seen:?}");
    let mut media = read(&demo.project, "media.list", &json!({}));
    hide_content("media.list", &mut media);
    assert_eq!(media[0]["name"], json!({ "$hidden": "read_content" }));
    assert_eq!(media[0]["duration"], "60s");
}

/// Кто из звуковых дорожек молчит, клиент читает готовым, и правило то же, что в предпросмотре: соло на дорожке, с которой сняли
/// все клипы, никого не глушит, хотя сама отметка на месте.
#[test]
fn a_solo_with_nothing_to_play_silences_nobody() {
    let demo = Demo::new();
    let sounding = |project: &Project| -> Vec<Value> {
        let tracks = read(project, "track.list", &json!({}));
        let tracks = tracks.as_array().unwrap().iter();
        let audio = tracks.filter(|track| track["kind"] == "audio" && track["muted"] == false);
        audio.cloned().collect()
    };
    let tracks = sounding(&demo.project);
    assert!(tracks.len() > 1, "{tracks:?}");
    assert!(tracks.iter().all(|track| track["is_silenced"] == false));
    let own = tracks[0]["track"].clone();
    let commands = [
        command("track.set_solo", json!({ "track": own, "solo": true })),
        command("track.set_volume", json!({ "track": own, "volume": -6.0 })),
    ];
    let soloed = run(&demo.project, &commands).unwrap();
    let others_are_silenced = |project: &Project| -> Vec<bool> {
        let others = sounding(project).into_iter();
        let others = others.filter(|track| track["track"] != own);
        others.map(|track| track["is_silenced"] == true).collect()
    };
    let soloed = &soloed.document;
    assert!(others_are_silenced(soloed).iter().all(|is| *is));
    let clips = read(soloed, "clip.list", &json!({ "track": own }));
    let clips = clips
        .as_array()
        .unwrap()
        .iter()
        .map(|clip| clip["clip"].clone());
    let clips: Vec<Value> = clips.collect();
    let emptied = run(soloed, &[command("clip.delete", json!({ "clips": clips }))]).unwrap();
    let emptied = &emptied.document;
    let kept = sounding(emptied)
        .into_iter()
        .find(|track| track["track"] == own);
    let kept = kept.expect("дорожку держит громкость");
    assert_eq!(
        (&kept["clips"], &kept["mix"]["solo"]),
        (&json!(0), &json!(true))
    );
    assert!(others_are_silenced(emptied).iter().all(|is| !*is));
}

/// То же, когда звучать нечему внутри графики: свернули выключенные клипы, и соло перешло к ней.
#[test]
fn a_solo_graphic_with_nothing_to_play_silences_nobody() {
    let demo = Demo::new();
    let audio = |project: &Project| -> Vec<Value> {
        let tracks = read(project, "track.list", &json!({}));
        let tracks = tracks.as_array().unwrap().iter();
        let audio = tracks.filter(|track| track["kind"] == "audio" && track["muted"] == false);
        audio.cloned().collect()
    };
    let own = audio(&demo.project)[0]["track"].clone();
    let clips = read(&demo.project, "clip.list", &json!({ "track": own }));
    let clips = clips.as_array().unwrap().iter();
    let clips: Vec<Value> = clips.map(|clip| clip["clip"].clone()).collect();
    let mut commands = vec![
        command("track.set_solo", json!({ "track": own, "solo": true })),
        command(
            "clip.set_enabled",
            json!({ "clips": clips, "enabled": false, "links": "ignore_links" }),
        ),
        command(
            "graphic.fold",
            json!({ "clips": clips, "links": "ignore_links" }),
        ),
    ];
    let folded = run(&demo.project, &commands).unwrap();
    let tracks = audio(&folded.document);
    assert!(tracks.iter().any(|track| track["mix"]["solo"] == true));
    let is_silenced = |track: &Value| track["is_silenced"] == true;
    assert!(!tracks.iter().any(is_silenced), "{tracks:?}");
    // Те же клипы включёнными — соло слушают.
    commands.remove(1);
    let folded = run(&demo.project, &commands).unwrap();
    assert!(audio(&folded.document).iter().any(is_silenced));
}
