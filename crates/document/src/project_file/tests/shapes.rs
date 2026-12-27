//! Фигуры в файле: каждая ручка, ключ и связь возвращаются, а незнакомая фигура не молчит.
use crate::{
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        lead::{KnobAddress, LeadSource},
        project::{ClipSpec, Project, TrackKind},
        shape::{LineEnd, Shape, ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
    project_file::{LoadError, read::decode, write::encode},
};
use property::{Form, FormPoint, KnobKind, KnobValue};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Фигуры всех видов, у которых каждая ручка стоит не на заводском месте.
fn drawn() -> (Project, Vec<ClipId>) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let clips = ShapeKind::ALL.map(|kind| {
        let track = project.add_track(TrackKind::Text, "");
        let clip = project
            .add_clip(track, ClipSpec::shape(Shape::new(kind), range))
            .unwrap();
        // Вид остаётся своим, а остальные ручки стоят не на заводском месте.
        let knobs = kind.knobs().iter();
        let knobs = knobs.filter(|knob| knob.id() != ShapeKnob::Form.id());
        let values = knobs.map(|knob| {
            let value = match (knob.kind(), knob.default()) {
                (KnobKind::Choice(choice), _) => {
                    KnobValue::Choice(choice.options().last().unwrap().id)
                }
                (_, KnobValue::Flag(on)) => KnobValue::Flag(!on),
                // Непрозрачность и числа чуть в стороне, но в пределах.
                (_, other) => other.map(|part| part * 0.5 + 0.25),
            };
            (knob.id(), knob.accepted(&value).unwrap())
        });
        let edit = ShapeEdit::Values(values.collect());
        project.edit_clip_shape(clip, edit).unwrap();
        clip
    });
    (project, clips.to_vec())
}

#[test]
fn every_shape_comes_back_as_it_was() {
    let (mut project, clips) = drawn();
    let color = KeyframeParameter::Shape(ShapeKnob::FillColor.id());
    for (at, value) in [(0.0, [1.0, 0.0, 0.0, 1.0]), (2.0, [0.0, 0.5, 1.0, 0.25])] {
        let value = KnobValue::Color(value);
        project
            .set_clip_keyframe(clips[0], color, seconds(at), value)
            .unwrap();
    }
    let read = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(read, project);
}

#[test]
fn a_shape_led_by_another_shape_stays_tied() {
    let (mut project, clips) = drawn();
    let height = KeyframeParameter::Shape(ShapeKnob::Height.id());
    project
        .set_clip_keyframe(clips[0], height, Time::ZERO, 100.0)
        .unwrap();
    project
        .set_clip_keyframe(clips[0], height, seconds(2.0), 300.0)
        .unwrap();
    let source = KnobAddress {
        clip: clips[0],
        knob: height,
    };
    let reader = KnobAddress {
        clip: clips[1],
        knob: height,
    };
    let lead = project.usual_lead(source, reader).unwrap();
    project
        .lead_clip_knob(clips[1], height, Some(lead))
        .unwrap();
    let read = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(read, project);
    let lead = read.clip(clips[1]).unwrap().lead(height).unwrap();
    assert!(matches!(&lead.source, LeadSource::Knob { pieces, .. } if pieces == &[source]));
}

/// Файл из будущей версии называет фигуру, которой здесь нет: прямоугольник вместо неё не подставляют.
#[test]
fn an_unknown_shape_is_refused_by_name() {
    let (project, _) = drawn();
    let text = String::from_utf8(encode(&project).unwrap()).unwrap();
    let foreign = text.replace("\"star\"", "\"heart\"");
    assert_ne!(foreign, text);
    match decode(foreign.as_bytes()) {
        Err(LoadError::UnknownShape(name)) => assert_eq!(name, "heart"),
        other => panic!("{other:?}"),
    }
}

/// Потерянная или испорченная ручка получает заводское значение, а фигура остаётся.
#[test]
fn a_missing_knob_gets_its_factory_value() {
    let (project, clips) = drawn();
    let mut file: serde_json::Value = serde_json::from_slice(&encode(&project).unwrap()).unwrap();
    let tracks = file["project"]["tracks"].as_array_mut().unwrap();
    for track in tracks {
        let values = &mut track["clips"][0]["content"]["values"];
        values.as_object_mut().unwrap().remove("width");
        values["height"] = "tall".into();
    }
    let read = decode(file.to_string().as_bytes()).unwrap();
    let shape = read.clip(clips[0]).unwrap().shape().unwrap();
    let factory = Shape::new(ShapeKind::Rectangle);
    assert_eq!(
        shape.constant(ShapeKnob::Width.id()),
        factory.constant(ShapeKnob::Width.id())
    );
    assert_eq!(
        shape.constant(ShapeKnob::Height.id()),
        factory.constant(ShapeKnob::Height.id())
    );
}

/// Точки пера и предметы на концах линии возвращаются, а путь без точек не молчит.
#[test]
fn paths_and_tied_ends_come_back() {
    let mut scene = crate::model::tracking::scene::Scene::new();
    let line = scene.add_arrow();
    scene.hold_end(line, LineEnd::Finish, 1.0);
    let track = scene.project.add_track(TrackKind::Text, "");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Path), range);
    let path = scene.project.add_clip(track, spec).unwrap();
    let text = String::from_utf8(encode(&scene.project).unwrap()).unwrap();
    let read = decode(text.as_bytes()).unwrap();
    assert_eq!(read, scene.project);
    assert!(
        read.clip(line)
            .unwrap()
            .shape()
            .unwrap()
            .tie(LineEnd::Finish)
            .is_some()
    );

    let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
    for track in file["project"]["tracks"].as_array_mut().unwrap() {
        for clip in track["clips"].as_array_mut().unwrap() {
            if clip["id"] == path.value() {
                clip["content"]["values"]["form"]["form"] = serde_json::json!([]);
            }
        }
    }
    let broken = decode(file.to_string().as_bytes());
    assert!(matches!(broken, Err(LoadError::BrokenPath)), "{broken:?}");
}

/// Превращение переживает файл: и ключи видов, и путь пера с другим числом точек, и место на полпути, где
/// клип остановили или разрезали.
#[test]
fn a_transformation_comes_back() {
    let (mut project, clips) = drawn();
    let form = KeyframeParameter::Shape(ShapeKnob::Form.id());
    let kind = |name: &str| KnobValue::Form(Form::Named(property::Id::new(name).unwrap()));
    let path = |count: usize| {
        let points = (0..count).map(|index| FormPoint {
            at: [index as f32 * 10.0, 0.1],
            ..FormPoint::default()
        });
        KnobValue::Form(Form::Drawn(points.collect()))
    };
    let pen = clips[ShapeKind::ALL
        .iter()
        .position(|kind| *kind == ShapeKind::Path)
        .unwrap()];
    for (clip, at, value) in [
        (clips[0], 0.0, kind("rectangle")),
        (clips[0], 3.0, kind("star")),
        (pen, 1.0, path(3)),
        (pen, 2.0, path(5)),
    ] {
        project
            .set_clip_keyframe(clip, form, seconds(at), value)
            .unwrap();
    }
    for clip in [clips[0], pen] {
        project.split_clip(clip, seconds(1.4)).unwrap();
    }
    let read = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(read, project);
}
