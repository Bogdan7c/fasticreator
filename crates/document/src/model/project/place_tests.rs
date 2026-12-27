#![allow(clippy::unwrap_used)]
//! Место: куда встаёт копия документа и что с ней там происходит.
use super::*;
use crate::model::{
    ids::ClipId,
    project::{ClipSpec, FrameEdit, LinkPolicy, LookEdit, TrackKind},
    settings::FrameAspectPreset,
    shape::{Shape, ShapeKind},
    time::{Time, TimeRange},
};

struct Scene {
    project: Project,
    inside: SequenceId,
    plate: ClipId,
    looks: [Id; 2],
    format: Id,
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
        let track = project.add_track(TrackKind::Text, "T");
        let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        let plate = project.add_clip(track, plate).unwrap();
        let folded = project
            .fold_into_compound(&[plate], LinkPolicy::PreserveLinks, &Knowledge::default())
            .unwrap();
        let compound = folded.compound;
        let add = LookEdit::Add { like: None };
        project.edit_looks(compound, add).unwrap();
        let add = FrameEdit::Add {
            size: FrameAspectPreset::Portrait.frame_size(),
            name: String::new(),
        };
        project.edit_formats(add).unwrap();
        let entry = project.compound(compound).unwrap();
        let looks = [0, 1].map(|place: usize| entry.looks()[place].id());
        let format = project.formats().iter().next().unwrap().id();
        Self {
            project,
            inside: SequenceId::Compound(compound),
            plate,
            looks,
            format,
        }
    }

    fn deepest(&self) -> Place {
        Place {
            sequence: self.inside,
            look: Some(self.looks[1]),
            format: Some(self.format),
        }
    }
}

/// Чтение говорит, откуда смотрит, а документ остаётся в начале. Равны они потому, что содержимое у них одно.
#[test]
fn a_reading_knows_its_place_and_the_document_has_none() {
    let scene = Scene::new();
    let seen = scene
        .project
        .seen_from(scene.deepest(), &Knowledge::default());
    let seen = seen.unwrap();
    assert_eq!(seen.place(), scene.deepest());
    assert!(seen.clip(scene.plate).is_some());
    assert_eq!(scene.project.place(), Place::MAIN);
    assert!(scene.project.clip(scene.plate).is_none());
    assert_eq!(seen, scene.project);
    assert!(!seen.is_same(&scene.project), "смотрят на разное");
}

/// Первый вид — само содержимое: назвать его по номеру и не назвать вовсе — одно место.
#[test]
fn the_first_look_is_the_place_without_a_look() {
    let scene = Scene::new();
    let named = Place {
        look: Some(scene.looks[0]),
        ..Place::of(scene.inside)
    };
    let seen = scene.project.seen_from(named, &Knowledge::default());
    assert_eq!(seen.unwrap().place(), Place::of(scene.inside));
}

/// Туда и обратно: после возвращения в начало копия неотличима от того, с чего начали.
#[test]
fn standing_back_leaves_no_trace() {
    let scene = Scene::new();
    let mut copy = scene.project.clone();
    copy.stand_at(scene.deepest()).unwrap();
    copy.stand_back();
    assert_eq!(copy.place(), Place::MAIN);
    assert_eq!(copy, scene.project);
    copy.rejoin(&scene.project);
    assert!(copy.is_same(&scene.project));
}

/// Убрали вид, формат или сам монтаж — ближайшее место отличается только этим.
#[test]
fn the_nearest_place_keeps_what_is_left() {
    let mut scene = Scene::new();
    let deepest = scene.deepest();
    assert_eq!(scene.project.nearest_place(deepest), deepest);
    let unknown = Id::new("look-77").unwrap();
    let lost = Place {
        look: Some(unknown),
        ..deepest
    };
    let nearest = Place {
        look: None,
        ..deepest
    };
    assert_eq!(scene.project.nearest_place(lost), nearest);
    let remove = FrameEdit::Remove(scene.format);
    scene.project.edit_formats(remove).unwrap();
    let nearest = Place {
        format: None,
        ..deepest
    };
    assert_eq!(scene.project.nearest_place(deepest), nearest);
    // Пропал монтаж — пропал и вид в нём, а формат главного монтажа остался бы.
    let empty = Project::new(Default::default());
    assert_eq!(empty.nearest_place(deepest), Place::MAIN);
}

/// Вид бывает только у графики: у главного монтажа его не найти, даже если номер настоящий.
#[test]
fn the_main_montage_has_no_looks() {
    let scene = Scene::new();
    let look = scene.looks[1];
    let place = Place {
        look: Some(look),
        ..Place::MAIN
    };
    assert_eq!(scene.project.check_place(place), Err(PlaceGone::Look(look)));
    let refused = scene.project.seen_from(place, &Knowledge::default());
    assert_eq!(refused.err(), Some(PlaceGone::Look(look)));
}
