//! Результат правки различает то, что лежит внутри клипа и по-разному выглядит в видах графики и форматах кадра: правки
//! разных ручек и разных клипов не должны выглядеть одинаково.
use super::numbers::Stage;
use super::touched::{appeared, changed, changed_at};
use super::*;
use crate::{
    editor::{CommandOutcome, CompoundEdit, CopiesEdit, ParticlesEdit, PinEdit},
    model::{
        clip_style::StyleEdit,
        difference::{DocumentObject, ObjectChange, Property},
        keyframe::StyleParameter,
        mask::MaskVector,
        pins::PinKnob,
        project::{FrameEdit, LookEdit, Place, SequenceId},
        shape::{ShapeEdit, ShapeKnob},
        simulation::{ForceKnob, ForcePush},
    },
};
use property::{Id, KnobValue};

const HERE: MaskVector = MaskVector::ZERO;

fn done(stage: &mut Stage, command: EditorCommand) -> CommandOutcome {
    stage.controller.apply(command).expect("правка проходит")
}

fn turned(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(parameter, value)],
    }
}

fn knob(parameter: StyleParameter) -> Property {
    Property::Knob(parameter.described().knob().id())
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Всё, чему счётчик проекта дал номер, названо созданным, и правка по этому номеру называет его же.
#[test]
fn everything_with_a_number_is_named() {
    let mut stage = Stage::new();
    let (wall, snow, compound) = (stage.wall, stage.snow, stage.compound);

    let pin = PinEdit::Add {
        place: HERE,
        at: Time::ZERO,
    };
    let command = EditorCommand::EditPins {
        clip: wall,
        edit: pin,
    };
    let added = done(&mut stage, command);
    let DocumentChange::PinAdded { pin, .. } = *added.change() else {
        panic!("{added:?}");
    };
    let of_pin = DocumentObject::Pin { clip: wall, pin };
    let list = |clip, name| changed(DocumentObject::Clip(clip), &[Property::Field(name)]);
    assert_eq!(added.touched(), [appeared(of_pin), list(wall, "pins")]);
    let shift = PinKnob::Shift(pin).id();
    let moved = PinEdit::Values([(shift, KnobValue::Vector2([40.0, 0.0]))].into());
    let moved = EditorCommand::EditPins {
        clip: wall,
        edit: moved,
    };
    let moved = done(&mut stage, moved);
    assert_eq!(moved.touched(), [changed(of_pin, &[Property::Knob(shift)])]);

    let zone = CopiesEdit::AddZone {
        place: HERE,
        radius: 50.0,
    };
    let command = EditorCommand::EditCopies {
        clip: wall,
        edit: zone,
    };
    let added = done(&mut stage, command);
    let DocumentChange::ZoneAdded { zone, .. } = *added.change() else {
        panic!("{added:?}");
    };
    let of_zone = DocumentObject::Zone { clip: wall, zone };
    assert_eq!(added.touched(), [appeared(of_zone), list(wall, "zones")]);

    let force = ParticlesEdit::AddForce {
        push: ForcePush::Blow,
        place: HERE,
        radius: 50.0,
    };
    let command = EditorCommand::EditParticles {
        clip: snow,
        edit: force,
    };
    let added = done(&mut stage, command);
    let DocumentChange::ForceAdded { force, .. } = *added.change() else {
        panic!("{added:?}");
    };
    let of_force = DocumentObject::Force { clip: snow, force };
    assert_eq!(added.touched(), [appeared(of_force), list(snow, "forces")]);
    // Ручка силы и ручка самих частиц стоят в одном списке, а названы врозь. «Зерно» есть и у копий.
    let strength = ForceKnob::Strength.id(force);
    let seed = id("seed");
    let values = [(strength, 250.0.into()), (seed, 7.0.into())].into();
    let command = EditorCommand::EditParticles {
        clip: snow,
        edit: ParticlesEdit::Values(values),
    };
    let blown = done(&mut stage, command);
    let expected = [
        changed(of_force, &[Property::Knob(strength)]),
        changed(
            DocumentObject::Clip(snow),
            &[Property::PartKnob("particles", seed)],
        ),
    ];
    assert_eq!(blown.touched(), expected);
    let command = EditorCommand::EditCopies {
        clip: wall,
        edit: CopiesEdit::Values([(seed, 7.0.into())].into()),
    };
    let scattered = done(&mut stage, command);
    let of_copies = [Property::PartKnob("copies", seed)];
    let expected = [changed(DocumentObject::Clip(wall), &of_copies)];
    assert_eq!(scattered.touched(), expected);

    let format = FrameEdit::Add {
        size: FrameSize::new(1080, 1920).unwrap(),
        name: String::new(),
    };
    let added = done(&mut stage, EditorCommand::Frames(format));
    let DocumentChange::FormatAdded { format } = *added.change() else {
        panic!("{added:?}");
    };
    let created: Vec<_> = added.created().collect();
    assert_eq!(created, [DocumentObject::Format(format)]);

    let edit = LookEdit::Add { like: None };
    let edit = CompoundEdit::Look { compound, edit };
    let added = done(&mut stage, EditorCommand::Compound(edit));
    // Имя вместе со вторым видом получает и первый.
    let created: Vec<_> = added.created().collect();
    let graphic = stage.controller.document().compound(compound).unwrap();
    let looks: Vec<_> = graphic.looks().iter().map(|look| look.id()).collect();
    let looks = looks.iter().map(|look| DocumentObject::Look {
        compound,
        look: *look,
    });
    assert_eq!(created, looks.collect::<Vec<_>>());
}

/// В одном виде графики один поворачивает плашку, другой — имя, третий гасит плашку. Правки разные, и названы они
/// по-разному, вместе с видом. Основа при этом не тронута.
#[test]
fn edits_of_one_look_are_told_apart() {
    let mut stage = Stage::new();
    let compound = stage.compound;
    let sequence = SequenceId::Compound(compound);
    stage.controller.enter_sequence(sequence).unwrap();
    let name = ClipSpec::text("Name", "Anna", range(0.0, 4.0));
    let name = done(&mut stage, EditorCommand::ConnectClip { spec: name });
    let name = name.change().placed_clips()[0];
    let edit = LookEdit::Add { like: None };
    let edit = CompoundEdit::Look { compound, edit };
    let added = done(&mut stage, EditorCommand::Compound(edit));
    let DocumentChange::LookAdded { look } = *added.change() else {
        panic!("{added:?}");
    };
    stage.controller.wear_look(Some(look)).unwrap();
    let place = Place {
        look: Some(look),
        ..Place::of(sequence)
    };
    let plate = stage.plate;
    for (clip, parameter, value) in [
        (plate, StyleParameter::Rotation, 10.0),
        (name, StyleParameter::Rotation, 10.0),
        (plate, StyleParameter::Opacity, 50.0),
    ] {
        let told = done(&mut stage, turned(clip, parameter, value)).touched();
        let object = DocumentObject::Clip(clip);
        assert_eq!(told, [changed_at(place, object, &[knob(parameter)])]);
    }
    let radius = ShapeKnob::FillColor.id();
    let red = KnobValue::Color([1.0, 0.0, 0.0, 1.0]);
    let command = EditorCommand::EditClipShape {
        clip: plate,
        edit: ShapeEdit::Values([(radius, red)].into()),
    };
    let painted = done(&mut stage, command).touched();
    let property = Property::PartKnob("shape", radius);
    let object = DocumentObject::Clip(plate);
    assert_eq!(painted, [changed_at(place, object, &[property])]);

    // Правка основы доходит и до вида, у которого свой только поворот: названы оба места.
    stage.controller.wear_look(None).unwrap();
    let faded = done(&mut stage, turned(name, StyleParameter::Opacity, 40.0));
    let object = DocumentObject::Clip(name);
    let opacity = [knob(StyleParameter::Opacity)];
    let base = changed_at(Place::of(sequence), object, &opacity);
    let mut told = faded.touched();
    told.retain(|one| one.object == object);
    assert_eq!(told, [changed_at(place, object, &opacity), base]);

    // Клип ушёл из графики, а с ним и из вида.
    let command = EditorCommand::DeleteClips {
        clips: vec![name],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::PreserveLinks,
    };
    let gone = done(&mut stage, command);
    let gone = gone
        .touched()
        .into_iter()
        .filter(|one| one.object == object);
    let gone: Vec<_> = gone.map(|one| (one.place, one.change)).collect();
    let removed = [place, Place::of(sequence)].map(|place| (place, ObjectChange::Removed));
    assert_eq!(gone, removed);
    // Вернувшийся клип назван созданным один раз, хотя мест у него два.
    let crate::editor::HistoryOutcome::Restored(back) = stage.controller.undo().unwrap() else {
        panic!("отменять есть что");
    };
    assert_eq!(back.created().filter(|one| *one == object).count(), 1);
}

/// В вертикальном формате один двигает клип, другой его поворачивает. Названы ручка и формат, а не «что-то своё у клипа».
#[test]
fn edits_of_one_format_are_told_apart() {
    let mut stage = Stage::new();
    let wall = stage.wall;
    let format = FrameEdit::Add {
        size: FrameSize::new(1080, 1920).unwrap(),
        name: String::new(),
    };
    let added = done(&mut stage, EditorCommand::Frames(format));
    let DocumentChange::FormatAdded { format } = *added.change() else {
        panic!("{added:?}");
    };
    stage.controller.wear_format(Some(format)).unwrap();
    let place = Place {
        format: Some(format),
        ..Place::MAIN
    };
    let across = [StyleParameter::PositionX, StyleParameter::PositionY].map(knob);
    let turn = [knob(StyleParameter::Rotation)];
    let sideways = turned(wall, StyleParameter::PositionX, 90.0);
    let cases: [(EditorCommand, &[Property]); 3] = [
        // Место взяли в руки целиком: обе его ручки больше не считает редактор.
        (sideways, &across),
        (turned(wall, StyleParameter::Rotation, 30.0), &turn),
        (turned(wall, StyleParameter::PositionX, 120.0), &across[..1]),
    ];
    let object = DocumentObject::Clip(wall);
    for (command, properties) in cases {
        let told = done(&mut stage, command).touched();
        assert_eq!(told, [changed_at(place, object, properties)]);
    }
}
