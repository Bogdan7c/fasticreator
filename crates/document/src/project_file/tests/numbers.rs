//! Счётчик номеров и личность проекта в файле.
use crate::model::{
    copies::Copies,
    fixtures::FixtureId,
    identity::{ProjectId, ProjectIdentity},
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    project::{ClipSpec, FrameEdit, LinkPolicy, LookEdit, Project, TrackKind},
    settings::FrameSize,
    shape::{Shape, ShapeKind},
    simulation::{ForcePush, ParticlePreset},
    time::{Time, TimeRange},
};
use crate::project_file::{
    AtomicProjectWriter, ProjectRecord, Renumbering, decode, decode_renumbered, encode,
    load_document, save_document,
};
use crate::test_support::{TempDir, fixture_project};
use property::Id;
use serde_json::Value;

fn range() -> TimeRange {
    TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap()
}

fn title(project: &mut Project) -> ClipId {
    let track = project.add_track(TrackKind::Text, "T");
    let title = ClipSpec::text("Title", "Anna", range());
    project.add_clip(track, title).unwrap()
}

fn json(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn read(file: &Value) -> Project {
    decode(&serde_json::to_vec(file).unwrap()).unwrap()
}

/// Убранного клипа в файле нет, но его номер после открытия не достанется другому.
#[test]
fn a_file_remembers_numbers_of_what_was_removed() {
    let mut project = Project::new(Default::default());
    title(&mut project);
    let gone = title(&mut project);
    project.delete_clip(gone, &Knowledge::default()).unwrap();
    let mut opened = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(opened, project);
    assert_eq!(opened.free_number(), project.free_number());
    assert!(title(&mut opened).value() > gone.value());
}

/// В файле старой версии счётчика нет: он продолжает после наибольшего номера, чей бы тот ни был.
#[test]
fn an_older_file_continues_after_the_highest_number_met() {
    let mut project = Project::new(Default::default());
    let clip = title(&mut project);
    let track = project.add_track(TrackKind::Text, "S");
    let snow = ParticlePreset::find(Id::new("snow").unwrap()).unwrap();
    let frame = project.settings().frame_size();
    let snow = ClipSpec::simulation(snow.name(), snow.simulation(frame), range());
    let snow = project.add_clip(track, snow).unwrap();
    let step = MaskVector::new(200.0, 200.0);
    let copies = Copies::fitting(step, step.times(3.0));
    project.set_clip_copies(clip, Some(copies)).unwrap();
    let track = project.add_track(TrackKind::Text, "G");
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range());
    let star = project.add_clip(track, star).unwrap();
    let folded =
        project.fold_into_compound(&[star], LinkPolicy::PreserveLinks, &Knowledge::default());
    let compound = folded.unwrap().compound;

    let format = FrameEdit::Add {
        size: FrameSize::new(1080, 1920).unwrap(),
        name: String::new(),
    };
    let here = MaskVector::ZERO;
    // Каждый раз номер наибольший у вещи другого вида.
    let steps: [&dyn Fn(&mut Project); 6] = [
        &|project| {
            project.add_pin(clip, here, Time::ZERO).unwrap();
        },
        &|project| {
            project.add_copies_zone(clip, here, 50.0).unwrap();
        },
        &|project| {
            let force = (ForcePush::Blow, (here, 50.0));
            project.add_particle_force(snow, force.0, force.1).unwrap();
        },
        &|project| {
            project.edit_formats(format.clone()).unwrap();
        },
        &|project| {
            let edit = LookEdit::Add { like: None };
            project.edit_looks(compound, edit).unwrap();
        },
        &|project| {
            title(project);
        },
    ];
    for (step, add) in steps.into_iter().enumerate() {
        add(&mut project);
        let mut old = json(&project);
        assert_eq!(old["project"]["next_number"], project.free_number());
        old["version"] = 50.into();
        old["project"]
            .as_object_mut()
            .unwrap()
            .remove("next_number");
        let opened = read(&old);
        assert_eq!(opened, project, "шаг {step}");
        assert_eq!(opened.free_number(), project.free_number(), "шаг {step}");
    }
}

/// Файл, исправленный руками, не заставит выдать занятый номер.
#[test]
fn a_counter_behind_its_objects_is_not_trusted() {
    let mut project = Project::new(Default::default());
    let clip = title(&mut project);
    let mut file = json(&project);
    file["project"]["next_number"] = 1.into();
    assert_eq!(read(&file).free_number(), clip.value() + 1);
}

/// Подписи булавок человек видит те же, что до записи, а в старом файле подписью был сам номер.
#[test]
fn labels_of_pins_come_back() {
    let mut project = Project::new(Default::default());
    let clip = title(&mut project);
    let add = |project: &mut Project, x| {
        let place = MaskVector::new(x, 0.0);
        project.add_pin(clip, place, Time::ZERO).unwrap()
    };
    let first = add(&mut project, 0.0);
    add(&mut project, 50.0);
    project.remove_pin(clip, first).unwrap();
    add(&mut project, 90.0);
    let names = |project: &Project| -> Vec<String> {
        let pins = project.clip(clip).unwrap().pins().unwrap();
        pins.numbers().map(|pin| pins.pin_name(pin)).collect()
    };
    let opened = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(names(&opened), ["Pin 2", "Pin 3"]);

    let mut old = json(&project);
    let pins = old.pointer_mut("/project/tracks/0/clips/0/pins").unwrap();
    pins["rests"] = serde_json::json!({"1": [0.0, 0.0], "3": [90.0, 0.0]});
    for newer in ["labels", "values"] {
        pins.as_object_mut().unwrap().remove(newer);
    }
    assert_eq!(names(&read(&old)), ["Pin 1", "Pin 3"]);
}

/// Шаблон читают под сдвинутыми номерами, и всё, что в нём когда-то выдали, сдвигается вместе с ними.
#[test]
fn a_renumbered_file_moves_its_counter_too() {
    let mut project = Project::new(Default::default());
    let clip = title(&mut project);
    let numbers = Renumbering {
        shift: 1000,
        ..Renumbering::default()
    };
    let moved = decode_renumbered(&encode(&project).unwrap(), numbers).unwrap();
    assert!(
        moved
            .clip(ClipId::from_value(clip.value() + 1000))
            .is_some()
    );
    assert_eq!(moved.free_number(), project.free_number() + 1000);
}

/// Личность лежит рядом с документом и читается обратно. Испорченная или пропавшая проекта не отнимает.
#[test]
fn an_identity_comes_back_with_the_file() {
    let directory = TempDir::new("project-identity");
    let path = directory.file("film.fcreator");
    let document = fixture_project(FixtureId::Demo);
    let [own, parent] = [7, 9].map(ProjectId::from_random);
    let identity = ProjectIdentity::new(parent).copied_as(own);
    let record = ProjectRecord::of_project(&document, Some(identity));
    save_document(record, &path, &AtomicProjectWriter).unwrap();
    let loaded = load_document(&path).unwrap();
    assert_eq!(
        (loaded.document, loaded.identity),
        (document.clone(), Some(identity))
    );

    let mut broken: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    broken["identity"]["id"] = "who knows".into();
    std::fs::write(&path, serde_json::to_vec(&broken).unwrap()).unwrap();
    let loaded = load_document(&path).unwrap();
    assert_eq!((loaded.document, loaded.identity), (document.clone(), None));
}

/// В выдержке для шаблона и помощника нет ничего, что зависит от прошлого проекта: то же содержимое — те же байты.
#[test]
fn an_excerpt_knows_nothing_of_the_past() {
    let mut project = Project::new(Default::default());
    title(&mut project);
    let excerpt = |project: &Project| encode(ProjectRecord::excerpt(project)).unwrap();
    let before = excerpt(&project);
    let gone = title(&mut project);
    project.delete_clip(gone, &Knowledge::default()).unwrap();
    project.remove_all_empty_tracks();
    assert_eq!(excerpt(&project), before);
    assert_ne!(encode(&project).unwrap(), before);
    assert_eq!(decode(&before).unwrap(), project);
}
