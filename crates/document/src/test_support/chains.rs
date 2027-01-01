//! Цепочка, где каждая плашка стоит рядом с предыдущей и едет на той, что перед ней. Руками такое не собрать, а программа соберёт за секунду, и к первой
//! плашке от последней ведёт больше дорог, чем клипов в любом проекте.
use super::Viewer;
use crate::{
    editor::{EditorCommand, FamilyEdit},
    model::{
        beside::{Beside, Side},
        ids::ClipId,
        knowledge::Knowledge,
        project::{ClipSpec, Project},
        settings::ProjectSettings,
        shape::{Shape, ShapeKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    project_file::encode,
};
use serde_json::Value;

/// Просвет между плашками, точки кадра.
const GAP: f32 = 24.0;
/// Сколько плашек собирают правками: остальные — записи файла по образцу последней.
const MADE_BY_HAND: usize = 3;

/// Файл проекта с цепочкой из `length` плашек.
pub fn chain_file(length: usize) -> Vec<u8> {
    let small = encode(&small_chain()).expect("проект записывается");
    let mut file: Value = serde_json::from_slice(&small).expect("файл проекта — JSON");
    let project = &mut file["project"];
    let tracks = project["tracks"].as_array_mut().expect("дорожки");
    // Верхняя дорожка первая, и последняя плашка лежит на ней.
    let pattern = tracks.first().expect("дорожка последней плашки").clone();
    for number in MADE_BY_HAND..length {
        let mut track = pattern.clone();
        let clip = &mut track["clips"][0];
        clip["id"] = clip_id(number).value().into();
        clip["beside"]["pieces"] = vec![clip_id(number - 1).value()].into();
        clip["belonging"]["pieces"] = vec![clip_id(number - 2).value()].into();
        // Номера дорожек и клипов чередуются: дорожка заводится перед своим клипом.
        track["id"] = (clip_id(number).value() - 1).into();
        tracks.insert(0, track);
    }
    project["next_number"] = (clip_id(length).value()).into();
    serde_json::to_vec(&file).expect("файл проекта записывается")
}

/// Плашка цепочки по порядку, считая от нуля.
pub fn clip_id(number: usize) -> ClipId {
    ClipId::from_value(2 * number as u64 + 2)
}

fn small_chain() -> Project {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(4 * TICKS_PER_SECOND));
    let range = range.expect("непустой отрезок");
    let mut apply = |command| {
        let done = editor.apply(command);
        assert!(done.is_ok(), "цепочка собирается: {done:?}");
    };
    for _ in 0..MADE_BY_HAND {
        let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        apply(EditorCommand::ConnectClip { spec });
    }
    for number in 1..MADE_BY_HAND {
        let beside = Beside {
            pieces: vec![clip_id(number - 1)],
            side: Side::RightOf,
            gap: GAP,
        };
        apply(EditorCommand::Family(FamilyEdit::StandBeside {
            clip: clip_id(number),
            beside: Some(beside),
            at: Time::ZERO,
        }));
    }
    for number in 2..MADE_BY_HAND {
        apply(EditorCommand::Family(FamilyEdit::SetParent {
            clip: clip_id(number),
            parent: Some(clip_id(number - 2)),
            at: Time::ZERO,
        }));
    }
    editor.confirmed_document().clone()
}

/// Где середины плашек на экране в момент `at`, по порядку цепочки.
pub fn middles(document: &Project, length: usize, at: Time) -> Vec<f32> {
    let knowledge = Knowledge::default();
    let views = document.lookout(document.tracks(), &knowledge);
    let clips = (0..length).map(|number| document.clip(clip_id(number)).expect("плашка на месте"));
    clips
        .map(|clip| clip.posed_look_at(at, &views.sights_of(clip)).middle.x)
        .collect()
}
