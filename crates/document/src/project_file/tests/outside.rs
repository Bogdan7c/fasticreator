//! Вынесенные ручки графики в файле: список, его порядок и то, что поменяла каждая копия.
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::{ClipId, MediaId},
    keyframe::{KeyframeParameter, StyleParameter},
    outside::{OutsideChoices, OutsideKnob, OutsideValue, OutsideWhat, Socket},
    project::{ClipSpec, LinkPolicy, OutsideEdit, OutsideListEdit, Project, TrackKind},
    time::{Time, TimeRange},
};
use crate::project_file::{outside, read::decode, write::encode};
use property::{Id, KnobValue};

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

#[test]
fn outside_knobs_and_the_changes_of_a_copy_come_back() {
    let second = Time::try_from_secs_f64(1.0).unwrap();
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let mut title = |words: &str| {
        let track = project.add_track(TrackKind::Text, words);
        let spec = ClipSpec::text("Title", words, range);
        project.add_clip(track, spec).unwrap()
    };
    let titles = [title("Name"), title("Role")];
    let folded = project
        .fold_into_compound(&titles, LinkPolicy::PreserveLinks, &Knowledge::default())
        .unwrap();
    let (compound, copy) = (folded.compound, folded.clips[0]);
    let socket = Socket {
        clip: titles[0],
        what: OutsideWhat::Knob(OPACITY),
    };
    project.tie_together(&Knowledge::default());
    project
        .edit_outside_list(compound, OutsideListEdit::Show(socket))
        .unwrap();
    project.tie_together(&Knowledge::default());
    let ids: Vec<Id> = project.face_of(compound).iter().map(|one| one.id).collect();
    let edits = [
        OutsideListEdit::Hide(ids[1]),
        OutsideListEdit::Rename {
            id: ids[2],
            name: "How bright".to_owned(),
        },
        OutsideListEdit::Move {
            id: ids[2],
            before: 0,
        },
    ];
    for edit in edits {
        project.edit_outside_list(compound, edit).unwrap();
    }
    let anna = OutsideValue::Words("Anna".to_owned());
    project
        .edit_outside(copy, OutsideEdit::Put(vec![(ids[0], anna)]))
        .unwrap();
    project.tie_together(&Knowledge::default());
    let bright = KeyframeParameter::Outside(ids[2]);
    project
        .set_clip_keyframe(copy, bright, second, 30.0)
        .unwrap();
    let mut restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    // Описаний ручек в файле нет: проект находит их сам, и правкой это не считается.
    restored.tie_together(&Knowledge::default());
    assert_eq!(restored, project);
    assert_eq!(restored.face_of(compound), project.face_of(compound));
    assert_eq!(restored.face_of(compound)[0].name, "How bright");
    let clip = restored.clip(copy).unwrap();
    assert_eq!(
        clip.parameter_at(bright, second),
        Some(KnobValue::Number(30.0))
    );
}

/// Все виды мест и значений, в том числе картинка.
#[test]
fn every_kind_of_place_has_its_own_record() {
    let clip = ClipId::from_value(7);
    let id = Id::new("picture-7-1").unwrap();
    let places = [
        OutsideWhat::Words,
        OutsideWhat::Picture,
        OutsideWhat::Knob(OPACITY),
        OutsideWhat::Knob(KeyframeParameter::Outside(id)),
    ];
    let knob = OutsideKnob {
        id,
        name: None,
        sockets: places.map(|what| Socket { clip, what }).to_vec(),
        is_shown: false,
    };
    assert_eq!(outside::knob_of(&outside::knob_file(&knob)).unwrap(), knob);
    let choices = OutsideChoices::restored(
        [(id, "Anna".to_owned())].into(),
        [(id, MediaId::from_value(3))].into(),
        [(id, KnobValue::Number(4.0))].into(),
        Default::default(),
    );
    let again = outside::choices_of(&outside::choices_file(&choices)).unwrap();
    assert_eq!(again, choices);
}
