//! Форматы кадра в файле: список, зоны и своё место клипов вместе с ключами.
use crate::model::knowledge::Knowledge;
use crate::model::{
    clip_style::ClipStyle,
    frame_place::{Fit, PlacePart},
    keyframe::KeyframeParameter,
    pivot::PivotSpot,
    project::{ClipSpec, FrameEdit, Place, Project, SafeZone, TrackKind},
    settings::FrameAspectPreset,
    time::{Time, TimeRange},
};
use crate::project_file::{read::decode, write::encode};
use property::KnobValue;

#[test]
fn formats_and_own_places_come_back() {
    let mut project = Project::new(Default::default());
    let second = |value: f64| Time::try_from_secs_f64(value).unwrap();
    let range = TimeRange::new(Time::ZERO, second(4.0)).unwrap();
    let track = project.add_track(TrackKind::Text, "");
    let title = ClipSpec::text("Name", "Anna", range);
    let title = project.add_clip(track, title).unwrap();
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: " Stories ".to_owned(),
    };
    project.edit_formats(add).unwrap();
    let format = project.formats().iter().next().unwrap().id();
    let zone = |name: &str, bottom| SafeZone {
        name: name.to_owned(),
        left: 0.05,
        top: 0.1,
        right: 0.05,
        bottom,
    };
    for (place, zone) in [(Some(format), zone("App", 0.3)), (None, zone("TV", 0.1))] {
        let zone = Some(zone);
        let edit = FrameEdit::SetZone {
            format: place,
            zone,
        };
        project.edit_formats(edit).unwrap();
    }
    let spot = PivotSpot::restored([-1, 1]).unwrap();
    let fit = FrameEdit::Fit {
        format,
        clips: vec![title],
        fit: Fit::Hold(spot),
    };
    project.edit_formats(fit).unwrap();
    let place = Place {
        format: Some(format),
        ..Place::MAIN
    };
    project.stand_at(place).unwrap();
    let key = |project: &mut Project| {
        let place = KnobValue::Vector2([10.0, -300.0]);
        project.set_clip_keyframe(title, KeyframeParameter::Position, second(1.0), place)
    };
    project
        .edit_shown(key, |_| true, &Knowledge::default())
        .unwrap();
    let turn = |project: &mut Project| {
        let style = ClipStyle {
            rotation: 12.0,
            ..project.clip(title).unwrap().style().clone()
        };
        project.set_clip_style(title, style, &Knowledge::default())
    };
    project
        .edit_shown(turn, |_| true, &Knowledge::default())
        .unwrap();

    let read = decode(&encode(&project).unwrap()).unwrap();
    assert!(read == project);
    let stored = read.formats().get(format).unwrap();
    assert_eq!(
        (stored.name(), stored.zone().unwrap().bottom),
        ("Stories", 0.3)
    );
    let own = read.clip(title).unwrap().frames().own(format).unwrap();
    assert_eq!(own.fit, Fit::Hold(spot));
    assert!(own.has(PlacePart::Position) && own.has(PlacePart::Rotation));
    assert!(own.place().keyframes.path().is_animated());

    // Проект в формате уходит на экспорт отдельным файлом: кадр материала в нём остаётся прежним.
    let sent = project.in_format(format, &Knowledge::default()).unwrap();
    let got = decode(&encode(&sent).unwrap()).unwrap();
    assert_eq!(got.settings(), sent.settings());
    assert_eq!(got.settings().material_frame().width(), 1920);
}
