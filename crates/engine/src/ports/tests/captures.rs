//! Глубокий захват чужой программой: просьба, список, байты и права на каждый вид содержимого.
use super::*;
use crate::black_box::{BlackBox, Screen, Shows};
use recorder::{CapturePoint, Captures, Settings as RecorderSettings};
use trace::Recorder;

const CAPTURE: &str = "diagnostics.capture";
const CAPTURES: &str = "diagnostics.captures";
const PICTURE: &str = "diagnostics.captured_picture";

/// Стол с картой и чёрным ящиком, который снимает готовый кадр и клип.
fn ready() -> (Bench, BlackBox) {
    let bench = Bench::new(drawn_film());
    let black_box = watched(&bench, |captures| {
        captures.points = [CapturePoint::Frame, CapturePoint::Clip].into();
        captures.longest_side = 80;
    });
    (bench, black_box)
}

/// Чёрный ящик этого стола. Снимает по одному кадру.
fn watched(bench: &Bench, choose: impl FnOnce(&mut Captures)) -> BlackBox {
    let mut settings = RecorderSettings::default();
    settings.triggers.after = Duration::ZERO;
    settings.captures.after_frames = 1;
    choose(&mut settings.captures);
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal, settings);
    bench.diagnostics.follow(&black_box);
    bench.resources.follow(&black_box);
    black_box
}

const ALL: [Right; 5] = [
    Right::ReadProject,
    Right::ReadFrames,
    Right::ReadTelemetry,
    Right::ReadDeep,
    Right::Engineering,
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

/// Две дороги к картинке посреди пути цвета. Просьба, которую даёт стадия, снимает ровно её: кадр файла, готовый клип и готовый кадр. Путь этого
/// кадра уже помнят, но ради снимков его рисуют ещё раз.
#[test]
fn a_stage_of_colour_brings_its_own_order_for_a_picture() {
    let (project, clip, effects) = super::measures::striped_film(vec![super::measures::brighter()]);
    let bench = Bench::new(project);
    let black_box = watched(&bench, |captures| {
        captures.points = [
            CapturePoint::Source,
            CapturePoint::Clip,
            CapturePoint::Frame,
        ]
        .into();
        captures.longest_side = 320;
    });
    let program = bench.program("doctor", &ALL);
    let input = json!({ "at": "1s", "within": super::measures::within() });
    let path = || {
        program
            .read("color.path", input.clone(), None)
            .unwrap()
            .items
    };
    let stages = path()["stages"].as_array().unwrap().clone();
    let with_picture = stages.iter().filter(|stage| !stage["capture"].is_null());
    let mut taken = Vec::new();
    for (number, stage) in with_picture.enumerate() {
        let order = stage["capture"].clone();
        let asked = program.act(&format!("stage {number}"), CAPTURE, order);
        assert_eq!(path()["stages"], json!(stages), "съёмка пути не меняет");
        assert!(black_box.captures().wait_until_done(PATIENCE));
        let incident = asked.unwrap()["incident"].clone();
        let listed = program.read(CAPTURES, json!({ "incident": incident }), None);
        let pieces = listed.unwrap().items["pieces"].as_array().unwrap().clone();
        let [piece] = &pieces[..] else {
            panic!("просили одну точку: {pieces:?}");
        };
        let lease = program.lease(PICTURE, json!({ "incident": incident, "piece": 0 }));
        let bytes = program.bytes(&lease.unwrap());
        taken.push((stage["step"].clone(), piece.clone(), bytes));
    }
    let steps: Vec<_> = taken
        .iter()
        .map(|(step, piece, _)| (step, &piece["point"]))
        .collect();
    let expected = [
        ("developed", "source"),
        ("laid", "clip"),
        ("shown", "frame"),
    ];
    let expected = expected.map(|(step, point)| (json!(step), json!(point)));
    assert_eq!(
        steps,
        expected.each_ref().map(|(step, point)| (step, point))
    );
    let [(_, source, _), (_, own, ready), (_, _, frame)] = &taken[..] else {
        panic!("снимков три: {steps:?}");
    };
    for piece in [source, own] {
        assert_eq!(piece["clip"], json!([clip.value()]), "{piece}");
    }
    assert_eq!(source["layout"]["color"]["stage"], "scene");
    assert_eq!(own["layout"]["color"]["stage"], "display");

    // Клип во весь кадр и один, поэтому дорога `look` даёт те же точки. Готовый кадр — ровно те же, а клип до холста ещё не округлён.
    let last = json!({ "show": "after_effect", "clip": format!("clip:{}", clip.value()),
        "effect": format!("effect:{}", effects[0].value()) });
    let finished = json!({ "show": "finished" });
    assert_eq!(frame.len(), 320 * 180 * 4);
    let frame = frame.iter().map(|level| f32::from(*level)).collect();
    assert_eq!(own["layout"]["pixel"], "rgba16f");
    let ready = ready.chunks(2).map(|own| half([own[0], own[1]]) * 255.0);
    for (look, taken, allowed) in [(finished, frame, 0.0), (last, ready.collect(), 1.0)] {
        let (shown, taken): (_, Vec<f32>) = (super::measures::pixels(&program, &look), taken);
        assert_eq!(shown.len() * 4, taken.len());
        let points = shown.iter().zip(taken.chunks(4));
        let differs = points.flat_map(|(one, other)| one.iter().zip(other));
        let differs = differs.map(|(one, other)| (f32::from(*one) - other).abs());
        let most = differs.fold(0.0, f32::max);
        assert!(most <= allowed, "{look}: {most}");
    }
}

/// Приборы одного места рисуют и само это место, белым на чёрном. В снимок просившему идёт картинка, а не оно.
#[test]
fn the_scopes_of_a_place_give_the_picture_and_not_the_mask() {
    let (bench, black_box) = ready();
    let program = bench.program("doctor", &ALL);
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let order = json!({ "own_frames": true, "points": ["frame"] });
    let frame_of = |key: &str, input: Value| {
        let incident = program.act(key, CAPTURE, order.clone()).unwrap()["incident"].clone();
        program.read("color.scopes", input, None).unwrap();
        assert!(black_box.captures().wait_until_done(PATIENCE));
        let piece = json!({ "incident": incident, "piece": 0 });
        program
            .bytes(&program.lease(PICTURE, piece).unwrap())
            .to_vec()
    };
    let whole = frame_of("whole", json!({ "at": "0s" }));
    let of_place = frame_of(
        "place",
        json!({ "at": "0s", "place": { "clip": format!("clip:{clip}") } }),
    );
    assert!(whole == of_place, "сняли не картинку, а место");
}

/// Число половинной точности от нуля до двух.
fn half(bytes: [u8; 2]) -> f32 {
    let bits = u16::from_le_bytes(bytes);
    let (power, part) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023) / 1024.0);
    match power {
        0 => part * 2f32.powi(-14),
        _ => (1.0 + part) * 2f32.powi(power - 15),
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
    // Читать уже снятое хватает права на записи, а заказать новое — нет: съёмка вмешивается в ход вычислений.
    let refused = reader.act("again", CAPTURE, json!({})).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::Engineering));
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
