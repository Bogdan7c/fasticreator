//! Цвет одного плана от документа до чисел: рисует видеокарта, а не проверка.
use super::{
    measures::{brighter, striped_film},
    *,
};
use crate::{
    model::{
        creative::EffectKind,
        ids::{ClipId, EffectId},
        project::Place as DocumentPlace,
        time::{Time, TimeRange},
    },
    ports::{ShotAsk, ShotPainter, ShotTones},
};
use document::editor::{EditorCommand, EditorController, color_match::Portrait};
use std::sync::atomic::AtomicBool;

/// Полосы с этими правками и, если велено, слой коррекции над ними.
fn film(effects: Vec<EffectKind>, layer: Option<EffectKind>) -> (Project, ClipId, Vec<EffectId>) {
    let (mut project, clip, effects) = striped_film(effects);
    if let Some(effect) = layer {
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
        let place = project.layer_place(MediaKind::Video, range, None).unwrap();
        let mut editor = EditorController::new(project);
        let lay = EditorCommand::AddEffectLayer {
            effect,
            range,
            place,
        };
        editor.apply(DocumentPlace::MAIN, lay).unwrap();
        project = editor.document().clone();
    }
    (project, clip, effects)
}

fn measured((project, clip): (Project, ClipId), before: Option<EffectId>) -> ShotTones {
    let bench = Bench::without_card(project);
    let folder = TempDir::new("shots");
    let frozen = bench.host.everywhere().documents.remove(0);
    let ask = ShotAsk {
        frozen: &frozen,
        place: DocumentPlace::MAIN,
        clip,
        at: Time::try_from_secs_f64(1.0).unwrap(),
        before,
    };
    let mut painter = ShotPainter::default();
    let measured = painter.tones(&ask, &kit_in(&folder), &AtomicBool::new(false));
    measured.unwrap()
}

/// Слой над планом в счёт не идёт, свои правки идут все, а прежняя подгонка — только до неё самой.
#[test]
fn a_shot_is_measured_without_what_lies_above_it() {
    let own = |(project, clip, _): (Project, ClipId, Vec<EffectId>)| (project, clip);
    let portrait = |told: ShotTones| {
        assert_eq!(told.lacking, [] as [String; 0]);
        Portrait::of(&told.tones).unwrap()
    };
    let bare = portrait(measured(own(film(Vec::new(), None)), None));
    let covered = portrait(measured(own(film(Vec::new(), Some(brighter()))), None));
    assert_eq!(covered, bare, "слой над планом");
    let bright = portrait(measured(own(film(vec![brighter()], None)), None));
    assert_ne!(bright, bare, "своя правка");
    let (project, clip, effects) = film(vec![brighter()], Some(brighter()));
    let before = portrait(measured((project, clip), Some(effects[0])));
    assert_eq!(before, bare, "до прежней подгонки");
}
