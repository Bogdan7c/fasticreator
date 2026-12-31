//! Глубокий захват чужой программой: просьба, список, байты и права на каждый вид содержимого.
use super::*;
use crate::black_box::{BlackBox, Screen, Shows};
use recorder::{CapturePoint, Settings as RecorderSettings};
use trace::Recorder;

const CAPTURE: &str = "diagnostics.capture";
const CAPTURES: &str = "diagnostics.captures";
const PICTURE: &str = "diagnostics.captured_picture";

/// Стол с картой и чёрным ящиком, который снимает готовый кадр и клип.
fn ready() -> (Bench, BlackBox) {
    let bench = Bench::new(drawn_film());
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    settings.captures.points = [CapturePoint::Frame, CapturePoint::Clip].into();
    settings.captures.after_frames = 1;
    settings.captures.longest_side = 80;
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal, settings);
    bench.diagnostics.follow(&black_box);
    bench.resources.follow(&black_box);
    (bench, black_box)
}

const ALL: [Right; 4] = [
    Right::ReadProject,
    Right::ReadFrames,
    Right::ReadTelemetry,
    Right::ReadDeep,
];

/// Просит снять, рисует кадр и ждёт конца съёмки. Номер — происшествия.
fn taken(program: &Program, black_box: &BlackBox, key: &str) -> Value {
    let asked = program.act(key, CAPTURE, json!({})).unwrap();
    let frame = program
        .lease("project.frame", json!({ "at": "0s" }))
        .unwrap();
    drop(program.bytes(&frame));
    assert!(black_box.captures().wait_until_done(PATIENCE));
    asked["incident"].clone()
}

#[test]
fn a_program_takes_a_frame_from_inside_and_reads_it() {
    let (bench, black_box) = ready();
    let program = bench.program("doctor", &ALL);
    let incident = taken(&program, &black_box, "capture");
    let input = json!({ "incident": incident });
    let listed = program.read(CAPTURES, input, None).unwrap().items;
    let pieces = listed["pieces"].as_array().unwrap();
    let points: Vec<_> = pieces.iter().map(|own| own["point"].clone()).collect();
    assert_eq!(points, ["clip", "frame"]);
    assert_eq!(listed["status"]["taking"], 0);
    let frame = &pieces[1];
    assert_eq!(frame["resource"], PICTURE);
    assert_eq!(frame["layout"]["width"], 80);
    assert_eq!(frame["layout"]["color"]["stage"], "display");
    assert_eq!(frame["reduced"][0]["how"], "scaled");
    let input = json!({ "incident": incident, "piece": 1 });
    let lease = program.lease(PICTURE, input).unwrap();
    let ResourceShape::Picture { width, height, .. } = lease.shape else {
        panic!("{:?}", lease.shape);
    };
    let bytes = program.bytes(&lease);
    assert_eq!(bytes.len() as u32, width * height * 4);
    assert_eq!(json!(bytes.len()), frame["bytes"]);
    assert!(bytes.iter().any(|byte| *byte > 0), "кадр пуст");
    // Та же просьба второй раз снимает не второй раз, а отвечает прежним номером.
    let again = program.act("capture", CAPTURE, json!({})).unwrap();
    assert_eq!(again["incident"], incident);
}

/// У программы есть окно. Просьба снимает то, что на экране, а не кадр, который та же программа просит себе; свои кадры снимают, если
/// так и сказано, и по каждому видно, кому и по какой ветке его рисовали.
#[test]
fn a_program_tells_the_screen_from_its_own_frames() {
    let (bench, black_box) = ready();
    let captures = black_box.captures();
    captures.attach_window(|| {});
    captures.window_shows(Shows::TheSame, Screen::Moves);
    let program = bench.program("doctor", &ALL);
    let lease = || {
        let frame = program.lease("project.frame", json!({ "at": "0s" }));
        drop(program.bytes(&frame.unwrap()));
    };
    let pieces = |incident: &Value| {
        let input = json!({ "incident": incident });
        let listed = program.read(CAPTURES, input, None).unwrap().items;
        listed["pieces"].as_array().unwrap().clone()
    };
    let of_screen = program.act("screen", CAPTURE, json!({})).unwrap();
    lease();
    assert_eq!(captures.status().taking, 1, "чужой кадр пошёл в счёт");
    // Человек поставил паузу, а показывать нечего: съёмка экрана кончилась ни с чем.
    captures.window_shows(Shows::TheSame, Screen::Blank);
    assert!(captures.wait_until_done(PATIENCE));
    assert_eq!(pieces(&of_screen["incident"]), Vec::<Value>::new());

    let own = json!({ "own_frames": true });
    let own = program.act("own", CAPTURE, own).unwrap();
    lease();
    assert!(captures.wait_until_done(PATIENCE));
    let taken = pieces(&own["incident"]);
    assert_eq!(taken.len(), 2);
    for piece in &taken {
        assert!(piece["drawn_for"]["client"].is_u64(), "{piece}");
        assert_eq!(piece["drawn_for"]["branch"], 1);
    }
}

#[test]
fn the_records_are_open_to_one_right_and_the_pictures_to_another() {
    let (bench, black_box) = ready();
    let full = bench.program("doctor", &ALL);
    let incident = taken(&full, &black_box, "capture");
    let piece = json!({ "incident": incident, "piece": 1 });
    // Без права на глубокие записи снимать нельзя, даже видя кадры.
    let viewer = bench.program("viewer", &[Right::ReadProject, Right::ReadFrames]);
    let refused = viewer.act("capture", CAPTURE, json!({})).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    let refused = viewer.read(CAPTURES, json!({ "incident": incident }), None);
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);
    // А с одним правом на записи виден список, но не картинки.
    let reader = bench.program("reader", &[Right::ReadProject, Right::ReadDeep]);
    let listed = reader.read(CAPTURES, json!({ "incident": incident }), None);
    assert_eq!(listed.unwrap().items["pieces"].as_array().unwrap().len(), 2);
    let refused = reader.lease(PICTURE, piece.clone()).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Forbidden);
    // Картинку не вынести под именем чисел, на которые право есть.
    let refused = reader.lease("diagnostics.captured_numbers", piece);
    assert_eq!(reason(&refused.unwrap_err()), reasons::CAPTURE_GONE);
}

#[test]
fn what_cannot_be_captured_is_named() {
    let (bench, _black_box) = ready();
    let program = bench.program("doctor", &ALL);
    let input = json!({ "points": ["thoughts"] });
    let refused = program.act("one", CAPTURE, input).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Malformed);
    assert_eq!(refused.details["known"][0], "source");
    let refused = program.read(CAPTURES, json!({ "incident": 99 }), None);
    assert_eq!(reason(&refused.unwrap_err()), reasons::INCIDENT_GONE);

    let silent = Bench::without_card(drawn_film());
    let program = silent.program("doctor", &ALL);
    let refused = program.act("one", CAPTURE, json!({})).unwrap_err();
    assert_eq!(reason(&refused), reasons::RECORDING_OFF);
}
