//! Составные клипы в файле: полный круг, версия и отказ от невозможных ссылок.
use crate::model::copies::{Copies, CopiesKnob, ZoneKnob};
use crate::model::keyframe::KeyframeParameter;
use crate::model::mask::MaskVector;
use crate::model::matte::{Matte, MatteReading};
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::pins::PinKnob;
use crate::model::project::restore::RestoreError;
use crate::model::project::{
    ClipOpError, ClipSpec, FittedFrames, LaidArea, LinkPolicy, Material, Project, SequenceId,
    SourceEdit, TrackKind,
};
use crate::model::settings::ProjectSettings;
use crate::model::shape::{Shape, ShapeKind};
use crate::model::time::{Time, TimeRange};
use crate::project_file::LoadError;
use crate::project_file::read::decode;
use crate::project_file::write::encode;
use serde_json::{Value, json};

/// Составной клип внутри составного, с маркером и титром, плюс запасной в библиотеке.
fn nested_project() -> (Project, [SequenceId; 2]) {
    let links = LinkPolicy::PreserveLinks;
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let media = project
        .add_source(MediaSourceSpec::new("clip.mp4", streams, seconds(4.0)))
        .unwrap();
    let placed = project
        .place_material(
            Material::Media(media),
            SourceEdit::Append,
            Time::ZERO,
            links,
        )
        .unwrap();
    let inner = project
        .fold_into_compound(&[placed.main.clip], links)
        .unwrap();
    let range = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
    let title = project
        .connect_clip(ClipSpec::text("Title", "Hello", range))
        .unwrap();
    let outer = project
        .fold_into_compound(&[inner.clips[0], title.main.clip], links)
        .unwrap();
    let ids = [inner.compound, outer.compound].map(SequenceId::Compound);
    project.enter_sequence(ids[1]).unwrap();
    project.add_marker(seconds(0.5)).unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();
    (project, ids)
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Result<Project, LoadError> {
    decode(&serde_json::to_vec(file).unwrap())
}

#[test]
fn nested_compounds_survive_a_round_trip() {
    let (mut project, [inner, outer]) = nested_project();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    assert_eq!(restored.open_sequence(), SequenceId::Root);
    assert_eq!(restored.montage(outer).unwrap().markers().len(), 1);
    // Сохранили, стоя внутри: в файле всё равно весь проект, и открывается он с главного.
    let from_root = encode(&project).unwrap();
    project.enter_sequence(inner).unwrap();
    assert_eq!(encode(&project).unwrap(), from_root);
}

/// Следующий новый клип не получает номер, занятый внутри составного.
#[test]
fn new_ids_after_loading_do_not_repeat_the_inner_ones() {
    let (project, _) = nested_project();
    let taken: Vec<_> = project.clips_everywhere().map(|clip| clip.id()).collect();
    let mut restored = decode(&encode(&project).unwrap()).unwrap();
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let added = restored
        .connect_clip(ClipSpec::text("New", "New", range))
        .unwrap();
    assert!(!taken.contains(&added.main.clip));
}

#[test]
fn a_project_without_compounds_does_not_mention_them() {
    let plain = file_of(&Project::new(ProjectSettings::default()));
    assert_eq!(plain["project"].get("compounds"), None);
}

#[test]
fn impossible_references_are_refused() {
    let (project, _) = nested_project();
    let file = file_of(&project);
    let text = serde_json::to_string(&file).unwrap();
    let ids: Vec<u64> = file["project"]["compounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|compound| compound["id"].as_u64().unwrap())
        .collect();
    // Ссылка внутреннего на внешний замыкает круг, ссылка в никуда висит.
    let target = |id: u64| format!("\"compound\":{id}");
    assert!(text.contains(&target(ids[0])), "{text}");
    let circle = text.replace(&target(ids[0]), &target(ids[1]));
    let circle = reopen(&serde_json::from_str(&circle).unwrap());
    assert!(
        matches!(
            circle,
            Err(LoadError::Restore(RestoreError::ClipRejected(
                ClipOpError::CompoundIntoItself
            )))
        ),
        "{circle:?}"
    );
    let lost = text.replace(&target(ids[1]), &target(9_999));
    let lost = reopen(&serde_json::from_str(&lost).unwrap());
    assert!(lost.is_err(), "{lost:?}");
    let mut empty = file.clone();
    empty["project"]["compounds"][0]["length_ticks"] = json!(0);
    assert!(reopen(&empty).is_err());
}

/// Группа, родитель и плашка по тексту возвращаются из файла, и внутри составного клипа тоже.
#[test]
fn families_survive_a_round_trip() {
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let above = project.add_track(TrackKind::Text, "T2");
    let below = project.add_track(TrackKind::Text, "T1");
    let title = project.add_clip(above, ClipSpec::text("Name", "Anna", range));
    let plate = Shape::new(ShapeKind::Rectangle);
    let plate = project.add_clip(below, ClipSpec::shape(plate, range));
    let (title, plate) = (title.unwrap(), plate.unwrap());
    let area = LaidArea {
        center: MaskVector::new(5.0, -7.5),
        size: MaskVector::new(300.0, 80.0),
    };
    let frames = FittedFrames {
        before: area,
        after: area,
    };
    project
        .wrap_titles(plate, &[title], frames, Time::ZERO)
        .unwrap();
    let group = project
        .group_clips(&[title, plate], MaskVector::new(12.0, 3.0), Time::ZERO)
        .unwrap();
    project.fold_group(group, true).unwrap();
    assert_eq!(reopen(&file_of(&project)).unwrap(), project);
    project
        .fold_into_compound(&[group], LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_eq!(reopen(&file_of(&project)).unwrap(), project);
}

/// Файл правили руками: родитель пропал или замкнул круг. Проект открывается, клипы ничьи.
#[test]
fn an_impossible_parent_is_forgotten() {
    let mut project = Project::new(ProjectSettings::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(1000)).unwrap();
    let track = project.add_track(TrackKind::Text, "T1");
    let title = project.add_clip(track, ClipSpec::text("Name", "Anna", range));
    let title = title.unwrap();
    for parent in [title.value(), 9_999] {
        let mut file = file_of(&project);
        let home = [0.0, 0.0, 1.0, 1.0, 0.0];
        let clip = file.pointer_mut("/project/tracks/0/clips/0");
        let clip = clip.expect("клип лежит на первой дорожке");
        clip["belongs_to"] = json!({ "pieces": [parent], "home": home });
        let restored = reopen(&file).unwrap();
        assert_eq!(restored.clip(title).unwrap().belonging(), None);
    }
}

/// Графика из файла: контуры, цвета с ключами, прорисовка и память о самом файле.
#[test]
fn a_drawing_survives_a_round_trip() {
    use crate::drawings::{ReadDrawing, fonts_with};
    use crate::model::{
        keyframe::KeyframeParameter,
        motion::{Edge, Leaves, MotionKind, MovePreset, Subject},
        project::MotionEdit,
        repaint::Shade,
    };
    let file = br##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="60">
        <path id="Ring" fill="#ff0000" fill-rule="evenodd" d="M0 0H40V40H0Z M9 9H30V30H9Z"/>
        <path id="Wave" fill="none" stroke="#00f" d="M0 50 Q45 0 90 50"/></svg>"##;
    let read = ReadDrawing::read(
        std::path::Path::new("/art/logo.svg"),
        file,
        &fonts_with(None),
    )
    .unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let drawing = read.fitted(project.settings().frame_size(), 0.6);
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let id = project.add_drawing(drawing, seconds(3.0)).unwrap();
    let placed = project
        .place_material(
            Material::Compound(id),
            SourceEdit::Connect,
            Time::ZERO,
            LinkPolicy::PreserveLinks,
        )
        .unwrap();
    let clip = placed.main.clip;
    let red = Shade([255, 0, 0]).id().unwrap();
    let blue = property::KnobValue::Color([0.0, 0.0, 1.0, 0.5]);
    project
        .set_clip_keyframe(clip, KeyframeParameter::Paint(red), seconds(1.0), blue)
        .unwrap();
    let mut movement = MovePreset::Draw.movement(Subject::Graphic);
    movement.draw.leaves = Leaves::Lines;
    movement.draw.pen = 7.5;
    let edge = Edge::In;
    project
        .edit_clip_motion(clip, MotionEdit::Add(MotionKind::Move { edge, movement }))
        .unwrap();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let known = restored.compound(id).unwrap().file().unwrap();
    assert_eq!(
        (known.path.as_str(), known.names.len()),
        ("/art/logo.svg", 2)
    );
}

/// Маска из другого клипа возвращается со всеми своими настройками, а потерянная в файле — забывается.
#[test]
fn a_clip_mask_comes_back() {
    let mut project = Project::new(Default::default());
    let length = Time::try_from_secs_f64(4.0).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let mut clip = |name| {
        let track = project.add_track(TrackKind::Text, name);
        let spec = ClipSpec::text(name, name, range);
        project.add_clip(track, spec).unwrap()
    };
    let (source, cut) = (clip("Mask"), clip("Picture"));
    let matte = Matte {
        is_inverted: true,
        shows_source: true,
        ..Matte::new(source, MatteReading::Brightness)
    };
    project.set_clip_matte(cut, Some(matte)).unwrap();
    let text = encode(&project).unwrap();
    assert_eq!(decode(&text).unwrap(), project);
    let mut file: Value = serde_json::from_slice(&text).unwrap();
    let matte = file
        .pointer_mut("/project/tracks")
        .and_then(Value::as_array_mut);
    let clips = matte.unwrap().iter_mut();
    let mut clips = clips.flat_map(|track| track["clips"].as_array_mut().unwrap());
    let cut = clips.find(|clip| clip.get("matte").is_some()).unwrap();
    let pieces = cut["matte"]["pieces"].as_array_mut().unwrap();
    pieces.push(json!(987_654));
    let restored = decode(&serde_json::to_vec(&file).unwrap()).unwrap();
    assert_eq!(restored, project, "чужой номер забыт");
}

/// Копии возвращаются вместе с ручками и ключами. Включённые, но нетронутые тоже не теряются.
#[test]
fn copies_come_back() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let second = |value| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, second(4.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("Title", "Anna", range))
        .unwrap();
    project
        .set_clip_copies(clip, Some(Copies::default()))
        .unwrap();
    assert_eq!(decode(&encode(&project).unwrap()).unwrap(), project);
    let values = [
        (CopiesKnob::Rows.id(), 7.0.into()),
        (CopiesKnob::RandomTurn.id(), 15.0.into()),
    ];
    project.set_copies_values(clip, &values.into()).unwrap();
    let turn = KeyframeParameter::Copies(CopiesKnob::NextTurn.id());
    for (at, degrees) in [(0.0, 0.0_f32), (1.0, 30.0)] {
        project
            .set_clip_keyframe(clip, turn, second(at), property::KnobValue::Number(degrees))
            .unwrap();
    }
    let line = project
        .add_clip(
            track,
            ClipSpec::shape(
                Shape::new(ShapeKind::Line),
                TimeRange::new(second(4.0), second(8.0)).unwrap(),
            ),
        )
        .unwrap();
    project.set_copies_guide(clip, line).unwrap();
    for x in [-100.0, 100.0] {
        project
            .add_copies_zone(clip, MaskVector::new(x, 20.0), 90.0)
            .unwrap();
    }
    let zones = project.clip(clip).unwrap().copies().unwrap().zones();
    let (first, second_zone) = zones.fold((None, None), |(_, last), zone| (last, Some(zone)));
    project.remove_copies_zone(clip, first.unwrap()).unwrap();
    let place = KeyframeParameter::Copies(ZoneKnob::Place.id(second_zone.unwrap()));
    let there = property::KnobValue::Vector2([300.0, 0.0]);
    project
        .set_clip_keyframe(clip, place, second(1.0), there)
        .unwrap();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let copies = restored.clip(clip).unwrap().copies().unwrap();
    assert_eq!(copies.number_at(CopiesKnob::NextTurn, second(0.5)), 15.0);
}

/// Булавки возвращаются вместе с местами, ручками и ключами, а чужие ручки не остаются.
#[test]
fn pins_come_back() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let second = |value| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, second(4.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("Title", "Anna", range))
        .unwrap();
    let place = MaskVector::new(-12.5, 40.0);
    let first = project.add_pin(clip, place, Time::ZERO).unwrap();
    let other = project
        .add_pin(clip, MaskVector::new(80.0, 0.0), Time::ZERO)
        .unwrap();
    let values = [
        (PinKnob::Stiffness.id(), 80.0.into()),
        (PinKnob::Turn(other).id(), 15.0.into()),
    ];
    project.set_pin_values(clip, &values.into()).unwrap();
    let shift = KeyframeParameter::Pin(PinKnob::Shift(first).id());
    for (at, shift_by) in [(0.0, [0.0, 0.0]), (1.0, [30.0, -5.0])] {
        project
            .set_clip_keyframe(
                clip,
                shift,
                second(at),
                property::KnobValue::Vector2(shift_by),
            )
            .unwrap();
    }
    let text = encode(&project).unwrap();
    let pins = |project: &Project| project.clip(clip).unwrap().pins().unwrap().clone();
    assert_eq!(pins(&decode(&text).unwrap()), pins(&project));
    assert_eq!(decode(&text).unwrap(), project);
    let mut file: Value = serde_json::from_slice(&text).unwrap();
    let pins = file.pointer_mut("/project/tracks/0/clips/0/pins").unwrap();
    let turn = pins["values"]["pin-2-turn"].clone();
    assert!(turn.is_object() || turn.is_number(), "{turn}");
    pins["values"]["pin-9-turn"] = turn;
    let restored = decode(&serde_json::to_vec(&file).unwrap()).unwrap();
    assert_eq!(restored, project, "девятой булавки нет");
}
