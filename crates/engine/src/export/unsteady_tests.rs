//! Камеру просили выправить, а путь её не посчитан: ролик, где клип молча остался с тряской, хуже отказа.
use super::{physics_tests::written_along, *};
use crate::{
    editor::{EditorCommand, EditorController},
    model::{
        knowledge::Told,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Place, Speed, TrackKind},
        settings::FrameSize,
        steadiness::Steadiness,
        time::{Time, TimeRange},
    },
    steady_making::settled,
    test_support::DirectEdits as _,
};
use media_engine::{steady::Steadied, test_support::media};

/// Монтаж из одного клипа «Shaky», у которого тряску просили убрать. Декодирует файл процессор.
fn shaky() -> Project {
    let file = media(
        "unsteady.avi",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=2 -pix_fmt yuv420p -c:v rawvideo",
    );
    let length = Time::try_from_secs_f64(2.0).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("unsteady.avi", streams, length)
        .with_video_frame_size(FrameSize::new(320, 180).unwrap());
    let mut project = Project::new(Default::default());
    let source = project
        .add_source(spec.with_path(file.to_str().unwrap()))
        .unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let clip = ClipSpec::media("Shaky", source, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, clip).unwrap();
    let mut editor = EditorController::new(project);
    let command = EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    };
    editor.apply(Place::MAIN, command).unwrap();
    editor.document().clone()
}

fn paths(project: &Project, told: Told<Arc<Steadied>>) -> ReadyPaths {
    let orders = project.steady_orders().into_iter();
    orders.map(|order| (order, told.clone())).collect()
}

/// Последнее слово за рисованием: пути нет — нет и файла, а клип назван по имени. Держаться было не за что — это ответ, и файл выходит таким же, каким клип виден в окне.
#[test]
fn a_clip_without_its_camera_path_is_not_written_silently() {
    let project = shaky();
    let (outcome, left) = written_along(&project, paths(&project, Told::NotReady));
    let Err(Stop::Failed(why)) = &outcome else {
        panic!("файл вышел с тряской: {outcome:?}");
    };
    assert!(format!("{why:?}").contains("Shaky"), "{why:?}");
    assert_eq!(left, [] as [&str; 0]);

    let (outcome, left) = written_along(&project, paths(&project, settled(None)));
    outcome.unwrap();
    assert_eq!(left, ["film.mp4"]);
}
