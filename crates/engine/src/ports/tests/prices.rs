//! Цена кадра и звука известна до работы, а работу, которой больше не ждут, бросают.
use super::{
    frames::TO_SEE,
    sounds::{TO_HEAR, tone_of},
    *,
};
use crate::black_box::Captures;
use crate::ports::{
    frames::{self, FrameCraft},
    sounds::{self, SoundCraft},
    studio::Craft,
};
use kernel::{Frozen, Wanted};
use std::sync::atomic::AtomicBool;

/// Места ровно на один ответ — и он готовится. На байт меньше — отказ, и до видеокарты дело не доходит: здесь её нет, и просьба,
/// которая до неё дошла, назвала бы другую причину.
#[test]
fn what_does_not_fit_is_refused_before_it_is_made() {
    let picture = json!({ "at": "1s", "within": { "width": 320, "height": 180 } });
    let sound = json!({ "first_frame": 0, "frames": 1_000 });
    let cases = [
        (
            "project.frame",
            &TO_SEE[..],
            drawn_film(),
            picture,
            320 * 180 * 4,
        ),
        (
            "project.sound",
            &TO_HEAR[..],
            tone_of(2),
            sound,
            1_000 * 2 * 4,
        ),
    ];
    for (resource, rights, project, input, bytes) in cases {
        let refused = |bytes: u64| {
            let bench = Bench::tight(project.clone(), bytes);
            let program = bench.program("saver", rights);
            let refused = program.lease(resource, input.clone()).unwrap_err();
            reason(&refused).to_owned()
        };
        assert_eq!(refused(bytes), reasons::CARD_NOT_OPENED, "{resource}");
        assert_eq!(refused(bytes - 1), reasons::LEASE_TOO_LARGE, "{resource}");
        // Настоящий ответ столько и весит.
        let bench = Bench::new(project.clone());
        let program = bench.program("saver", rights);
        let lease = program.lease(resource, input.clone()).unwrap();
        assert_eq!(program.bytes(&lease).len() as u64, bytes, "{resource}");
    }
}

/// Основной кадр в предел не помещается, а маленький формат того же монтажа — помещается. Цена у каждого своя, и маленькому
/// чужой размер не мешает.
#[test]
fn a_small_format_costs_as_much_as_it_weighs() {
    let small = 640 * 360 * 4;
    let bench = Bench::measured(drawn_film(), small);
    let editor = bench.program("editor", &[Right::ReadProject, Right::EditDirectly]);
    let size = json!({ "width": 640, "height": 360 });
    editor.edit(
        "small",
        "format.add",
        json!({ "name": "Small", "size": size }),
    );
    let format = bench.document().formats().iter().next().unwrap().id();
    let format = json!({ "variant": 1, "format": format.as_str() });
    let format: Place = serde_json::from_value(format).unwrap();
    let program = bench.program("saver", &TO_SEE);
    let lent = program.lease_at("project.frame", json!({ "at": "1s" }), format);
    let lent = lent.unwrap();
    assert!(matches!(
        lent.shape,
        ResourceShape::Picture {
            width: 640,
            height: 360,
            ..
        }
    ));
    assert_eq!(program.bytes(&lent).len() as u64, small);
    let release = Request::Release { resource: lent.id };
    assert!(matches!(program.ask(release), ServerMessage::Done { .. }));
    // Основной кадр крупнее, и ему в том же пределе места нет.
    let whole = json!({ "at": "1s", "within": { "width": 1280, "height": 720 } });
    let refused = program.lease("project.frame", whole).unwrap_err();
    assert_eq!(reason(&refused), reasons::LEASE_TOO_LARGE);
}

/// Цену звука называют раньше, чем смотрят на длину монтажа: слишком длинный участок не готовят и не считают в байтах.
#[test]
fn a_piece_that_is_too_long_is_refused_without_a_price() {
    let bench = Bench::tight(tone_of(2), 1);
    let program = bench.program("listener", &TO_HEAR);
    let input = json!({ "first_frame": 0, "frames": 48_000 * 6 });
    let refused = program.lease("project.sound", input).unwrap_err();
    assert_eq!(reason(&refused), reasons::SOUND_TOO_LONG);
}

fn wanted<'a>(resource: &'a str, input: &'a Value, frozen: Frozen) -> Wanted<'a> {
    Wanted {
        client: ClientId(1),
        resource,
        input,
        place: crate::model::project::Place::MAIN,
        deliveries: &[Delivery::Raw],
        frozen,
    }
}

fn kit() -> Kit {
    Kit {
        gpu: media_engine::test_support::gpu(),
        shelves: crate::shelves::Shelves::within("/nonexistent"),
        prepared: FilmStyle::default(),
    }
}

fn closing(made: Result<kernel::Supply, Refusal>) -> bool {
    let refused = made.map(drop).expect_err("доделали то, чего не ждут");
    reason(&refused) == reasons::ENGINE_CLOSING
}

/// Клиент ушёл посреди сведения. Монтаж к этому времени собран, и остаётся только считать отсчёты: их и бросают.
#[test]
fn a_sound_nobody_waits_for_is_dropped_halfway() {
    let bench = Bench::new(tone_of(60));
    let frozen = bench
        .host
        .frozen(bench.host.project_turn(), VariantId(1))
        .unwrap();
    let limits = ServingLimits {
        sound: Duration::from_secs(60),
        ..serving()
    };
    let input = json!({ "first_frame": 0, "frames": 48_000 * 60 });
    let order = || sounds::order(&wanted("project.sound", &input, frozen.clone()), &limits);
    let mut craft = SoundCraft::new();
    let mut whole = || {
        let begun = Instant::now();
        let whole = craft.make(order().unwrap().1, kit(), &AtomicBool::new(false));
        assert!(whole.is_ok());
        begun.elapsed()
    };
    whole();
    // Второй раз монтаж уже собран, и время уходит только на отсчёты: начать успеет, закончить — нет.
    let soon = whole() / 10;
    let stop = AtomicBool::new(false);
    let made = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(soon);
            stop.store(true, Ordering::Release);
        });
        craft.make(order().unwrap().1, kit(), &stop)
    });
    assert!(closing(made));
}

/// Кадр, которого не ждут, не рисуют и по собранному монтажу.
#[test]
fn a_frame_nobody_waits_for_is_not_drawn() {
    let bench = Bench::new(drawn_film());
    let frozen = bench
        .host
        .frozen(bench.host.project_turn(), VariantId(1))
        .unwrap();
    let input = json!({ "at": "1s" });
    let order = || {
        let wanted = wanted("project.frame", &input, frozen.clone());
        frames::order(&wanted, &serving(), Captures::default())
    };
    let mut craft = FrameCraft::new();
    let drawn = craft.make(order().unwrap().1, kit(), &AtomicBool::new(false));
    assert!(drawn.is_ok());
    let stopped = craft.make(order().unwrap().1, kit(), &AtomicBool::new(true));
    assert!(closing(stopped));
}
