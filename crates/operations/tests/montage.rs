//! Пакет, записанный текстом, собирает тот же монтаж, что и команды окна: ролики со звуком, титр с движением, эффект,
//! ключи и переход. Проект хранится, открывается и показывает собранное.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, read, run, run_at};
use document::{
    editor::{EditorCommand, EditorController},
    model::{
        creative::{EffectKind, EffectPlacement, Joint},
        effects::BuiltInEffect,
        ids::{ClipId, MediaId},
        keyframe::{KeyframeParameter, StyleParameter},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Place, Project, Speed},
        settings::{FrameRate, FrameSize, SettingsEdit},
        text::TextEdit,
        text::TextParameter,
        time::{Time, TimeRange},
    },
    project_file::{ProjectRecord, decode, encode},
    test_support::transition,
};
use property::KnobValue;
use protocol::{Command, ObjectKind};
use serde_json::json;

const WRITTEN: &str = r##"[
  { "op": "project.set", "input": { "settings": { "frame_size": { "width": 1280, "height": 720 }, "frame_rate": "25" } } },
  { "op": "media.add", "as": "film", "input": { "file": {
    "name": "film.mp4", "path": "/project/film.mp4", "has_video": true, "has_audio": true, "duration": "60s",
    "frame_size": { "width": 1280, "height": 720 }, "frame_rate": "25" } } },
  { "op": "clip.insert", "as": "first", "input": {
    "new": { "content": { "media": { "media": { "$created": "film" }, "stream": "video" } },
      "name": "film.mp4", "timeline": { "start": "0s", "end": "4s" }, "source_start": "2s" },
    "place": { "new_track": "bottom" } } },
  { "op": "clip.insert", "as": "second", "input": {
    "new": { "content": { "media": { "media": { "$created": "film" }, "stream": "video" } },
      "name": "film.mp4", "timeline": { "start": "4s", "end": "8s" }, "source_start": "10s" },
    "place": { "track": { "$created": "first" } } } },
  { "op": "clip.connect", "as": "title", "input": { "new": {
    "content": { "text": { "text": "Привет" } }, "name": "Привет", "timeline": { "start": "1s", "end": "3s" } } } },
  { "op": "title.set", "input": { "clip": { "$created": "title" }, "values": { "size": 120 } } },
  { "op": "effect.add", "input": { "clip": { "$created": "first" }, "kind": { "named": { "name": "vignette" } } } },
  { "op": "key.set", "input": { "clip": { "$created": "title" }, "knob": "opacity", "at": "0s", "value": 0 } },
  { "op": "key.set", "input": { "clip": { "$created": "title" }, "knob": "opacity", "at": "0.5s", "value": 100 } },
  { "op": "transition.add", "input": {
    "joint": { "cut": { "outgoing": { "$created": "first" }, "incoming": { "$created": "second" } } },
    "duration": "1s", "kind": { "named": { "name": "cross_dissolve" } } } }
]"##;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Тот же монтаж командами документа, как их шлёт окно.
fn built_by_commands() -> Project {
    let mut editor = EditorController::new(Demo::empty());
    let mut apply = |command: EditorCommand| {
        let done = editor.apply(Place::MAIN, command).unwrap();
        (done.change().clone(), editor.document().clone())
    };
    let size = FrameSize::new(1280, 720).unwrap();
    let rate = FrameRate::new(25, 1).unwrap();
    let edits = vec![SettingsEdit::FrameSize(size), SettingsEdit::FrameRate(rate)];
    apply(EditorCommand::EditProjectSettings { edits });
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let spec = MediaSourceSpec::new("film.mp4", streams, seconds(60.0));
    let spec = spec.with_path("/project/film.mp4");
    let spec = spec.with_video_frame_size(size).with_frame_rate(rate);
    let (_, project) = apply(EditorCommand::AddMediaSource { spec });
    let film: MediaId = project.media_sources()[0].id();
    let piece = |at: TimeRange, from: f64| {
        ClipSpec::media_stream(
            "film.mp4",
            film,
            MediaKind::Video,
            at,
            seconds(from),
            Speed::NORMAL,
        )
    };
    let main = |change: &document::editor::DocumentChange| -> ClipId {
        *change.placed_clips().last().unwrap()
    };
    let (change, project) = apply(EditorCommand::InsertMedia {
        spec: piece(range(0.0, 4.0), 2.0),
        place: MediaPlace::NewTrack(NewTrackPlace::Bottom),
    });
    let first = main(&change);
    let track = project.track_of_clip(first).unwrap().id();
    let (change, _) = apply(EditorCommand::InsertMedia {
        spec: piece(range(4.0, 8.0), 10.0),
        place: MediaPlace::Track(track),
    });
    let second = main(&change);
    let (change, _) = apply(EditorCommand::ConnectClip {
        spec: ClipSpec::text("Привет", "Привет", range(1.0, 3.0)),
    });
    let title = main(&change);
    apply(EditorCommand::EditClipText {
        clip: title,
        edit: TextEdit::Values(vec![(TextParameter::Size, 120.0)]),
    });
    apply(EditorCommand::AddClipEffect {
        clip: first,
        kind: EffectKind::from(BuiltInEffect::Vignette),
        placement: EffectPlacement::Last,
    });
    for (at, value) in [(0.0, 0.0), (0.5, 100.0)] {
        apply(EditorCommand::SetClipKeyframe {
            clip: title,
            parameter: KeyframeParameter::Style(StyleParameter::Opacity),
            at: seconds(at),
            value: KnobValue::Number(value),
        });
    }
    let (_, project) = apply(EditorCommand::AddTransition {
        joint: Joint::Cut {
            outgoing: first,
            incoming: second,
        },
        duration: seconds(1.0),
        kind: transition("cross_dissolve"),
    });
    project
}

#[test]
fn a_written_package_builds_what_the_window_builds() {
    let package: Vec<Command> = serde_json::from_str(WRITTEN).unwrap();
    let done = run(&Demo::empty(), &package).unwrap();
    assert!(done.document == built_by_commands(), "монтажи разошлись");
    // Проект записывается в файл и открывается таким же.
    let file = encode(ProjectRecord::excerpt(&done.document)).unwrap();
    assert!(decode(&file).unwrap() == done.document);

    let clips = read(&done.document, "clip.list", &json!({ "kind": "text" }));
    assert_eq!(clips[0]["name"], "Привет");
    let title = &clips[0]["clip"];
    let opacity = |at: &str| {
        let knobs = read(
            &done.document,
            "clip.knobs",
            &json!({ "clip": title, "at": at }),
        );
        let mut knobs = knobs.as_array().unwrap().iter();
        let knob = knobs.find(|knob| knob["knob"] == "opacity").unwrap();
        knob["now"].as_f64().unwrap()
    };
    // Титр начинается на первой секунде и за полсекунды проявляется.
    assert_eq!([opacity("1s"), opacity("1.5s")], [0.0, 100.0]);
    let transitions = read(&done.document, "transition.list", &json!({}));
    assert_eq!(transitions[0]["duration"], "1s");
    let named: Vec<_> = done
        .report
        .created
        .iter()
        .filter_map(|own| own.name.as_deref())
        .collect();
    assert!(
        ["film", "first", "second", "title"]
            .iter()
            .all(|name| named.contains(name))
    );
}

/// Отказ любой команды не оставляет от пакета ничего.
#[test]
fn a_refused_package_changes_nothing() {
    let mut package: Vec<Command> = serde_json::from_str(WRITTEN).unwrap();
    package.push(Command {
        op: "clip.split".to_owned(),
        input: json!({ "clips": [{ "$created": "title" }], "at": "30s" }),
        created_as: None,
    });
    let before = Demo::empty();
    let refusal = run(&before, &package).unwrap_err();
    assert_eq!(refusal.command, Some(package.len() - 1));
    assert_eq!(refusal.reason.as_deref(), Some("clip.split_outside"));
    assert!(before == Demo::empty());
}

/// Созданное внутри графики названо так же, как созданное снаружи, а ушедшее до конца пакета — не названо.
#[test]
fn a_receipt_names_what_is_left_of_the_created() {
    let demo = Demo::new();
    let effect = Command {
        created_as: Some("blur".to_owned()),
        ..command(
            "effect.add",
            json!({ "clip": demo.name("clip:19"), "kind": { "named": { "name": "gaussian_blur" } } }),
        )
    };
    let place = demo.inside("compound:1");
    let inside = run_at(&demo.project, place, &[effect]).unwrap();
    let [named] = inside.report.created.as_slice() else {
        panic!("создан один эффект, а названо {:?}", inside.report.created);
    };
    assert_eq!(named.object.kind(), ObjectKind::Effect);

    // Ручку этого эффекта показывают снаружи дважды: второй раз — ничего нового, но и не отказ.
    let socket = json!({ "clip": demo.name("clip:19"), "what": {
        "knob": { "effect": named.object, "knob": "radius" } } });
    let show = json!({ "graphic": demo.name("compound:1"), "socket": socket });
    let show = command("outside_list.show", show);
    let shown = run(&inside.document, std::slice::from_ref(&show)).unwrap();
    let again = run(&shown.document, &[show]).unwrap();
    assert!(!shown.report.touched.is_empty() && again.report.touched.is_empty());

    let insert = json!({ "new": {
        "content": { "text": { "text": "Мимо" } }, "timeline": { "start": "0s", "end": "1s" }
    } });
    let insert = Command {
        created_as: Some("short".to_owned()),
        ..command("clip.connect", insert)
    };
    let delete = command("clip.delete", json!({ "clips": [{ "$created": "short" }] }));
    let gone = run(&demo.project, &[insert, delete]).unwrap();
    assert!(gone.report.created.is_empty(), "{:?}", gone.report.created);
    assert!(gone.report.touched.is_empty(), "{:?}", gone.report.touched);
}

/// Следующая команда видит и то, что из прошлой только вытекает: свежую графику подписывают тем же пакетом.
#[test]
fn a_new_graphic_is_filled_in_the_same_package() {
    let title = json!({ "new": {
        "content": { "text": { "text": "Имя" } }, "timeline": { "start": "0s", "end": "3s" }
    } });
    let named = |name: &str, own: Command| Command {
        created_as: Some(name.to_owned()),
        ..own
    };
    let fold = json!({ "clips": [{ "$created": "title" }] });
    let mut package = vec![
        named("title", command("clip.connect", title)),
        named("graphic", command("graphic.fold", fold)),
    ];
    let folded = run(&Demo::empty(), &package).unwrap();
    let words = folded.document.compounds()[0].outside()[0].id;
    let put = |value: serde_json::Value| {
        let values = json!({ words.as_str(): value });
        let input = json!({ "clip": { "$created": "graphic" }, "values": values });
        command("outside.set", input)
    };
    // Ручке достаётся только её значение: молчаливого «ничего не изменилось» нет.
    package.push(put(json!({ "knob": 30.0 })));
    let refusal = run(&Demo::empty(), &package).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some("knob.value_wrong"));
    assert_eq!(refusal.command, Some(2));

    package[2] = put(json!({ "words": "Гость" }));
    let done = run(&Demo::empty(), &package).unwrap();
    let clips = done.document.clips_everywhere();
    let own = clips.filter_map(|clip| clip.outside()?.own_words());
    assert_eq!(own.collect::<Vec<_>>(), ["Гость"]);
}

/// Клипы меняются местами: на полпути два стоят на одном, а судят итог. Итог, который нарушает правило, не проходит, и
/// виновата тогда не команда, а пакет.
#[test]
fn a_package_is_judged_by_its_end() {
    let connect = |name: &str, start: u32| {
        let timeline = json!({ "start": format!("{start}s"), "end": format!("{}s", start + 2) });
        let new = json!({ "content": { "text": { "text": name } }, "timeline": timeline });
        Command {
            created_as: Some(name.to_owned()),
            ..command("clip.connect", json!({ "new": new }))
        }
    };
    let built = run(&Demo::empty(), &[connect("one", 0), connect("two", 2)]).unwrap();
    let clip = |name: &str| {
        let mut own = built.report.created.iter();
        let own = own
            .find(|own| own.name.as_deref() == Some(name) && own.object.kind() == ObjectKind::Clip);
        own.unwrap().object.to_string()
    };
    let track = built.document.tracks()[0].id().value();
    let to = |name: &str, start: &str| {
        let input = json!({ "clip": clip(name), "to": format!("track:{track}"), "start": start });
        command("clip.move", input)
    };
    let swapped = run(&built.document, &[to("one", "2s"), to("two", "0s")]).unwrap();
    let clips = swapped.document.tracks()[0].clips();
    let names: Vec<_> = clips.iter().map(|clip| clip.name()).collect();
    assert_eq!(names, ["two", "one"]);
}
