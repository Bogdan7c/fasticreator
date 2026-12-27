//! Виды графики в файле: имена, порядок и клипы, которые в них другие.
use crate::model::knowledge::Knowledge;
use crate::model::{outside::OutsideValue, project::Look};
use crate::model::{
    project::{ClipSpec, LinkPolicy, LookEdit, OutsideEdit, Place, Project, SequenceId, TrackKind},
    shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
    time::{Time, TimeRange},
};
use crate::project_file::{read::decode, write::encode};
use property::KnobValue;

const CREAM: KnobValue = KnobValue::Color([0.95, 0.94, 0.9, 1.0]);

#[test]
fn looks_and_the_choice_of_a_copy_come_back() {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let track = project.add_track(TrackKind::Text, "");
    let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    let plate = project.add_clip(track, plate).unwrap();
    let folded = project
        .fold_into_compound(&[plate], LinkPolicy::PreserveLinks, &Knowledge::default())
        .unwrap();
    let (compound, copy) = (folded.compound, folded.clips[0]);
    project
        .edit_looks(compound, LookEdit::Add { like: None })
        .unwrap();
    let light = project.compound(compound).unwrap().looks()[1].id();
    let name = " Light ".to_owned();
    project
        .edit_looks(compound, LookEdit::Rename { look: light, name })
        .unwrap();
    let place = Place {
        look: Some(light),
        ..Place::of(SequenceId::Compound(compound))
    };
    project.stand_at(place).unwrap();
    let paint = |project: &mut Project| {
        let edit = ShapeEdit::Values([(ShapeKnob::FillColor.id(), CREAM)].into());
        project.edit_clip_shape(plate, edit)
    };
    project.edit_seen(paint, |_| true).unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();
    project.tie_together(&Knowledge::default());
    let knob = project.clip(copy).unwrap().outside().unwrap().face()[0].id;
    let choice = OutsideValue::Knob(KnobValue::Choice(light));
    project
        .edit_outside(copy, OutsideEdit::Put(vec![(knob, choice)]))
        .unwrap();
    project.tie_together(&Knowledge::default());

    let mut read = decode(&encode(&project).unwrap()).unwrap();
    read.tie_together(&Knowledge::default());
    let looks = read.compound(compound).unwrap().looks();
    let names: Vec<&str> = looks.iter().map(Look::name).collect();
    assert_eq!(names, ["Look 1", "Light"]);
    let own: Vec<usize> = looks.iter().map(|look| look.clips().count()).collect();
    assert_eq!(own, [0, 1]);
    assert_eq!(read.clip(copy).unwrap().look(), Some(light));
    let shown = read
        .content_of(read.clip(copy).unwrap(), Time::ZERO)
        .unwrap();
    let shape = shown.clip(plate).unwrap().shape().unwrap().clone();
    assert_eq!(shape.constant(ShapeKnob::FillColor.id()), Some(&CREAM));
    assert_eq!(read, project);
}
