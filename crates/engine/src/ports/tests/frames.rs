//! Кадр: тот же, что ляжет в файл, той версии, о которой просили, и с названными недостатками.
use super::*;
use crate::black_box::BlackBox;
use crate::model::{
    ear::{Ear, EarSource},
    motion::{Cycle, CycleKind, MotionKind, Subject},
    project::MotionEdit,
};
use crate::{
    model::{
        knowledge::{Knowledge, Told},
        physics::Bodies,
        test_support_bodies::TellsRide,
    },
    music_tests::{falling, falling_named, opened},
    plan::{PlaybackPlan, World, WorldMaker},
    ports::frames::SharedFrame,
    shelves::{FootageLooks, Shelves},
    solids::on_purpose,
    timeline::build_timeline,
    whole_montage::{Assembly, Show, WholeMontage},
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::counter_gray,
    time::{Frames, MediaTime},
    timeline::PixelSize,
};

pub(super) const TO_SEE: [Right; 3] = [Right::ReadProject, Right::ReadFrames, Right::EditDirectly];

/// Яркость середины картинки.
fn gray(lease: &Lease, pixels: &[u8]) -> f64 {
    let ResourceShape::Picture { width, height, .. } = lease.shape else {
        panic!("ждали картинки: {lease:?}");
    };
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    let middle = (height / 2 * width + width / 2) as usize * 4;
    f64::from(pixels[middle])
}

#[test]
fn a_program_without_a_window_gets_the_frame_of_its_moment() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("watcher", &TO_SEE);
    let lease = program
        .lease("project.frame", json!({ "at": "1s" }))
        .unwrap();
    assert_eq!(lease.delivery, Delivery::Raw);
    assert_eq!(lease.revision, bench.host.revision());
    assert!(!lease.is_draft && lease.lacking.is_empty(), "{lease:?}");
    let ResourceShape::Picture {
        width,
        height,
        pixel,
        color,
    } = &lease.shape
    else {
        panic!("ждали картинки: {lease:?}");
    };
    // Кадр проекта больше предела картинки, поэтому он поджат, а пропорции прежние.
    assert_eq!((*width, *height), (320, 180));
    assert_eq!((pixel.as_str(), color.stage.as_str()), ("rgba8", "display"));
    assert_eq!(lease.cost.to_processor, 1);
    let own = gray(&lease, &program.bytes(&lease));
    assert!((own - shade(0)).abs() < 2.0, "{own}");
    // Момент внутри кадра показывает этот же кадр: отпечаток входов прежний.
    let same = program.lease("project.frame", json!({ "at": "1.01s" }));
    assert_eq!(same.unwrap().inputs, lease.inputs);
    let next = program.lease("project.frame", json!({ "at": "2s" }));
    let next = next.unwrap();
    assert_ne!(next.inputs, lease.inputs);
    let next = gray(&next, &program.bytes(&next));
    assert!((next - shade(1)).abs() < 2.0, "{next}");
}

/// Кадр настоящего файла доходит до чужой программы: счётчик идёт с частотой проекта, 30 кадров в секунду.
#[test]
fn a_frame_of_a_video_file_reaches_a_program() {
    let bench = Bench::new(counting_film());
    let program = bench.program("watcher", &TO_SEE);
    let lease = program
        .lease("project.frame", json!({ "at": "1s" }))
        .unwrap();
    assert_eq!(lease.lacking, Vec::<String>::new());
    let own = gray(&lease, &program.bytes(&lease));
    assert!((own - counter_gray(30)).abs() < 4.0, "{own}");
}

/// Яркость прямоугольника в этой трети [`drawn_film`].
fn shade(third: usize) -> f64 {
    f64::from(SHARES[third]) * 2.55
}

/// Кадр клиента и кадр, из которого делают файл, совпадают до точки.
#[test]
fn the_frame_is_the_one_that_goes_into_the_file() {
    let project = drawn_film();
    let bench = Bench::new(project.clone());
    let program = bench.program("watcher", &TO_SEE);
    let input = json!({ "at": "5/2s", "within": { "width": 256, "height": 256 } });
    let lease = program.lease("project.frame", input).unwrap();
    let gpu = media_engine::test_support::gpu();
    let solids = crate::solids::SolidsWorks::new(gpu.clone(), Arc::new(|| {})).unwrap();
    let whole = WholeMontage::assemble(Assembly {
        gpu: &gpu,
        project,
        knowledge: &Default::default(),
        shelves: crate::shelves::Shelves::within(bench.folder.path()),
        solids: &solids,
        purpose: crate::plan::Purpose::Final,
        show: Show::Picture(crate::FrameLook::Finished),
        cancel: &Default::default(),
        because: trace::Causes::UNKNOWN,
    })
    .unwrap();
    let size = PixelSize {
        width: 256,
        height: 144,
    };
    let at = crate::to_media_time(seconds(2.5));
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let frame = renderer.render(&whole.timeline, at, size).unwrap();
    let expected = gpu.read_texture(&frame.texture).unwrap().bytes;
    assert_eq!(program.bytes(&lease), expected);
}

/// Клиенту внутри программы кадр отдают текстурой: ни копии на карте, ни чтения в память.
#[test]
fn a_client_inside_the_program_gets_video_memory_without_a_copy() {
    let bench = Bench::new(drawn_film());
    let insider = bench.insider("panel", &TO_SEE);
    let lease = insider
        .lease("project.frame", json!({ "at": "0s" }))
        .unwrap();
    assert_eq!(lease.delivery, Delivery::Shared);
    assert_eq!((lease.cost.on_card, lease.cost.to_processor), (0, 0));
    let ResourceShape::Picture { width, height, .. } = lease.shape else {
        panic!("ждали картинки: {lease:?}");
    };
    assert_eq!(
        (width, height),
        (1920, 1080),
        "предел байтов его не касается"
    );
    let lent = insider.session.resource(insider.link, lease.id).unwrap();
    let frame = lent.downcast::<SharedFrame>().unwrap();
    assert_eq!(frame.0.texture.width(), 1920);
    let gpu = media_engine::test_support::gpu();
    let pixels = gpu.read_texture(&frame.0.texture).unwrap().bytes;
    let middle = (1080 / 2 * 1920 + 1920 / 2) * 4;
    assert!(pixels[middle] > 250, "{}", pixels[middle]);
}

/// Правка, вышедшая после просьбы, кадра прежней версии не меняет, а следующий кадр её уже видит.
#[test]
fn a_frame_belongs_to_its_revision() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("editor", &TO_SEE);
    let frame = || {
        program
            .lease("project.frame", json!({ "at": "1s" }))
            .unwrap()
    };
    let before = frame();
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let edit = json!({ "clip": format!("clip:{clip}"), "look": { "opacity": 0.0 } });
    let receipt = program.edit("hide", "clip.set_look", edit);
    let after = frame();
    assert_eq!(after.revision, receipt.revision);
    assert_ne!(after.inputs, before.inputs);
    assert!(gray(&before, &program.bytes(&before)) > 20.0);
    assert!(gray(&after, &program.bytes(&after)) < 2.0);
    // Правка в стороне от этого момента версию меняет, а картинку — нет.
    program.edit("mark", "marker.add", json!({ "at": "2s" }));
    let marked = frame();
    assert_ne!(marked.revision, after.revision);
    assert_eq!(marked.inputs, after.inputs);
}

#[test]
fn looks_show_one_side_of_the_montage() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("editor", &TO_SEE);
    let clip = bench.document().tracks()[0].clips()[0].id().value();
    let clip = format!("clip:{clip}");
    let ask = |look: Value| {
        let lease = program.lease("project.frame", json!({ "at": "1s", "look": look }));
        lease.map(|lease| gray(&lease, &program.bytes(&lease)))
    };
    // Правка не названа — её место весь клип: он белый.
    let reach = ask(json!({ "show": "reach", "clip": clip })).unwrap();
    assert!(reach > 250.0, "{reach}");
    let bare = ask(json!({ "show": "bare", "clips": [clip] })).unwrap();
    assert!((bare - shade(0)).abs() < 2.0, "{bare}");
    let gone = ask(json!({ "show": "bare", "clips": ["clip:999"] })).unwrap_err();
    assert_eq!(gone.code, RefusalCode::NotFound);
}

/// Файла нет на месте: кадр приходит без него и называет это, а тому, кто черновика не хочет, отказывают.
#[test]
fn a_frame_that_lacks_something_says_what() {
    let video = MediaStreams::only(MediaKind::Video);
    let bench = Bench::new(film_of(Path::new("/nonexistent/film.mp4"), video, 2.0));
    let program = bench.program("watcher", &TO_SEE);
    let lease = program
        .lease("project.frame", json!({ "at": "1s" }))
        .unwrap();
    assert!(lease.is_draft);
    assert_eq!(lease.lacking, ["source"]);
    let input = json!({ "at": "1s", "if_lacking": "refuse" });
    let refused = program.lease("project.frame", input).unwrap_err();
    assert_eq!(refused.code, RefusalCode::NotReady);
    assert_eq!(reason(&refused), reasons::RESOURCE_LACKING);
    assert_eq!(refused.details["lacking"], json!(["source"]));
}

/// Картинке нет дела до потерянной музыки, пока под неё ничего не движется.
#[test]
fn a_lost_sound_spoils_only_the_picture_that_follows_it() {
    let input = json!({ "at": "1s", "if_lacking": "refuse" });
    let silent = with_a_lost_file(drawn_film(), MediaKind::Audio);
    let bench = Bench::new(silent.clone());
    let program = bench.program("watcher", &TO_SEE);
    let lease = program.lease("project.frame", input.clone()).unwrap();
    assert!(!lease.is_draft);
    assert_eq!(lease.lacking, Vec::<String>::new());

    let mut moving = silent;
    let ear = Ear::new(EarSource::Everything, (20.0, 150.0));
    let pulse = Cycle::new(CycleKind::Pulse, Subject::Drawing).heard_by(ear);
    let clip = moving.tracks().iter().flat_map(|track| track.clips());
    let clip = clip
        .clone()
        .find(|clip| clip.shape().is_some())
        .unwrap()
        .id();
    let edit = MotionEdit::Replace(vec![MotionKind::Cycle(pulse)]);
    moving.edit_clip_motion(clip, edit).unwrap();
    let bench = Bench::new(moving);
    let program = bench.program("watcher", &TO_SEE);
    let refused = program.lease("project.frame", input).unwrap_err();
    assert_eq!(refused.details["lacking"], json!(["source"]));
}

/// Файл на месте, а прочитать его нельзя. Который из клипов не нарисовался, отпечаток не скажет, поэтому его и нет: по нему
/// такой кадр не примут за целый и не оставят насовсем.
#[test]
fn a_frame_that_was_not_drawn_whole_has_no_print() {
    let folder = TempDir::new("ports-broken");
    let broken = folder.file("broken.mp4");
    std::fs::write(&broken, "это не видео").unwrap();
    let film = film_of(&broken, MediaStreams::only(MediaKind::Video), 2.0);
    let bench = Bench::new(film);
    let program = bench.program("watcher", &TO_SEE);
    let at = json!({ "at": "1s" });
    let lease = program.lease("project.frame", at).unwrap();
    assert_eq!(lease.lacking, ["source"]);
    assert_eq!(lease.inputs, "");
}

#[test]
fn a_wrong_request_is_refused_with_its_reason() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("watcher", &TO_SEE);
    let why = |input: Value| {
        let refused = program.lease("project.frame", input).unwrap_err();
        reason(&refused).to_owned()
    };
    assert_eq!(why(json!({ "at": "6s" })), reasons::MOMENT_OUTSIDE);
    assert_eq!(why(json!({ "at": "-1s" })), reasons::MOMENT_OUTSIDE);
    let large = json!({ "at": "0s", "within": { "width": 9000, "height": 9000 } });
    assert_eq!(why(large), reasons::PICTURE_TOO_LARGE);
    assert_eq!(why(json!({})), reasons::MESSAGE_MALFORMED);
    assert_eq!(
        why(json!({ "at": "0s", "extra": 1 })),
        reasons::MESSAGE_MALFORMED
    );
    let unknown = program.lease("project.nothing", json!({})).unwrap_err();
    assert_eq!(unknown.code, RefusalCode::UnknownOperation);
}

#[test]
fn a_frame_needs_its_right_and_a_card() {
    let bench = Bench::new(drawn_film());
    let deaf = bench.program("deaf", &[Right::ReadProject, Right::ReadSound]);
    let refused = deaf.lease("project.frame", json!({ "at": "0s" }));
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);

    // Журнал заводят до правки: записанное раньше него не сохранилось бы.
    let journal = crate::journal::heard::journal().clone();
    let bench = Bench::without_card(drawn_film());
    let black_box = BlackBox::on(journal, Default::default());
    bench.diagnostics.follow(&black_box);
    let program = bench.program("watcher", &TO_SEE);
    let refused = program.lease("project.frame", json!({ "at": "0s" }));
    assert_eq!(reason(&refused.unwrap_err()), reasons::CARD_NOT_OPENED);
    // Документ при этом работает как всегда.
    let receipt = program.edit("mark", "marker.add", json!({ "at": "2s" }));
    // История и журнал видеокарты тоже не ждут: правка есть в обоих.
    let history = program.read("history.list", json!({}), None).unwrap().items;
    let is_the_edit = |own: &Value| own["revision"] == receipt.revision.0;
    let past = history.as_array().unwrap();
    assert!(past.iter().any(is_the_edit), "{history}");
    let doctor = bench.program("doctor", &[Right::ReadTelemetry, Right::ReadDeep]);
    diagnostics::wait_for_rows(&doctor, "commands.applied");
}

/// Из предложенных способов отдачи берут первый, который движок исполняет. Если такого нет, отказ названный, а не байты наугад.
#[test]
fn the_way_of_delivery_is_agreed_or_refused() {
    let bench = Bench::new(drawn_film());
    let ask = |program: &Program| program.lease("project.frame", json!({ "at": "1s" }));
    let remote = bench.come("remote", &TO_SEE, vec![Delivery::Exported, Delivery::Raw]);
    assert_eq!(ask(&remote).unwrap().delivery, Delivery::Raw);
    let unserved = vec![Delivery::Exported, Delivery::Encoded];
    let refused = ask(&bench.come("picky", &TO_SEE, unserved)).unwrap_err();
    assert_eq!(reason(&refused), reasons::LEASE_DELIVERY);
}

/// Закрытые порты отказывают, а не ждут вечно и не заводят потоков заново.
#[test]
fn a_closed_port_refuses() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("watcher", &TO_SEE);
    assert!(
        program
            .lease("project.frame", json!({ "at": "0s" }))
            .is_ok()
    );
    bench.resources.close();
    let refused = program.lease("project.frame", json!({ "at": "0s" }));
    assert_eq!(refused.unwrap_err().code, RefusalCode::Unavailable);
    bench.resources.close();
}

/// Физика сорвалась на первой секунде: кадр до сбоя окончательный, а дальше предмет повис, и кадр об этом говорит. Просьбу стоит
/// повторить: во второй раз расчёт удаётся.
#[test]
fn a_frame_where_things_hang_in_the_air_is_a_draft() {
    let bench = Bench::new(opened(falling_named(&on_purpose::named(60))));
    let program = bench.program("watcher", &TO_SEE);
    let ask = |program: &Program, at: &str, if_lacking: &str| {
        program.lease(
            "project.frame",
            json!({ "at": at, "if_lacking": if_lacking }),
        )
    };
    let early = ask(&program, "0.2s", "refuse").unwrap();
    assert!(!early.is_draft && early.lacking.is_empty(), "{early:?}");
    let late = ask(&program, "1.5s", "show").unwrap();
    assert!(late.is_draft, "{late:?}");
    assert_eq!(late.lacking, ["physics"]);
    let refused = ask(&program, "1.5s", "refuse").unwrap_err();
    assert_eq!(refused.code, RefusalCode::NotReady);
    assert_eq!(reason(&refused), reasons::RESOURCE_LACKING);

    let bench = Bench::new(opened(falling_named(&on_purpose::once(30, "кадр"))));
    let program = bench.program("watcher", &TO_SEE);
    let first = ask(&program, "1.5s", "show").unwrap();
    assert_eq!(first.lacking, ["physics"]);
    let next = ask(&program, "1.5s", "refuse").unwrap();
    assert!(!next.is_draft, "{next:?}");
}

/// Физика ещё считается, а программа спросила, чего ждут. Монтаж отвечает сразу: дождаться расчёта самому значило бы встать на том, о чём
/// спросили.
#[test]
fn a_montage_tells_that_its_physics_is_not_ready_without_waiting() {
    struct StillCounting;
    impl WorldMaker for StillCounting {
        fn bodies_of(&self, _: World) -> Arc<dyn Bodies> {
            Arc::new(TellsRide(Told::NotReady))
        }
    }
    let project = opened(falling());
    let timeline = |worlds: Option<Arc<dyn WorldMaker>>| {
        let plan = PlaybackPlan::snapshot_with(&project, &Knowledge::default(), worlds).unwrap();
        build_timeline(
            &plan,
            &Default::default(),
            &Default::default(),
            &Shelves::of_system(FootageLooks::usual()),
            &Default::default(),
        )
    };
    let is_known = |own: media_engine::timeline::Timeline| {
        let at = MediaTime::from_secs_f64(1.0);
        own.is_known_for(&Frames::around(at, own.frame_rate))
    };
    assert!(!is_known(timeline(Some(Arc::new(StillCounting)))));
    assert!(is_known(timeline(None)));
}
