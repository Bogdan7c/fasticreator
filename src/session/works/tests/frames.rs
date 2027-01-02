//! Готовые кадры монтажа: сами, по просьбе об отрезке и ради проверки по исходникам. Что идёт раньше, кому уступают и что бывает, когда монтаж правят на ходу.
use super::{
    cache_lab::{Lab, until},
    card::still,
    copies::seconds,
    *,
};
use crate::{
    cache_making::{CacheTask, FramesTask, Stop},
    engine::{
        ahead::frames::{FramesShelf, WhichFrames},
        cache_kind::CacheKind,
        frame_costs::{Footage, FrameCosts, SeenAs},
        helper_channel::{HelperFailure, Skipped},
        refusal::EngineRefusal,
    },
    model::{
        clip_style::ClipStyle,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, GapPolicy, LinkPolicy, Speed, TrackKind},
        settings::FrameSize,
        time::TimeRange,
    },
    session::services::{
        ahead::{prepare::PREPARE, told::FRAMES, tries::TRY, turns::Obstacles},
        media::cache::CLEAR,
    },
    test_support::DirectEdits as _,
    workspace::ProxySettings,
};
use kernel::Opened;
use media_engine::{
    stacks::{StackOrder, StackPrint},
    time::{MediaRange, MediaTime},
};

impl Lab {
    /// Три клипа по четыре секунды: четыре куска по три. Последний просит убрать шум. Копий файлам не нужно.
    pub(super) fn with_three_clips() -> Self {
        let lab = Self::new();
        lab.holds_three_clips();
        lab
    }

    pub(super) fn holds_three_clips(&self) {
        let lab = self;
        let mut film = Project::new(Default::default());
        let track = film.add_track(TrackKind::Video, "V1");
        let files = ["street.mp4", "yard.mp4", "night.mp4"];
        for (place, name) in files.into_iter().enumerate() {
            let file = lab.folder.path().join(name);
            std::fs::write(&file, name).unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new(name, streams, seconds(20.0));
            let source = source.with_path(file.to_str().unwrap());
            let source = source.with_video_frame_size(FrameSize::new(1920, 1080).unwrap());
            let media = film.add_source(source).unwrap();
            let start = place as f64 * 4.0;
            let range = TimeRange::new(seconds(start), seconds(start + 4.0)).unwrap();
            let clip = ClipSpec::media(name, media, range, Time::ZERO, Speed::NORMAL);
            let clip = film.add_clip(track, clip).unwrap();
            if name == "night.mp4" {
                let mut style = ClipStyle::default();
                style.denoise = 100;
                film.set_clip_style(clip, style, &Knowledge::default())
                    .unwrap();
            }
        }
        lab.bench.host.open(Opened::new(film)).unwrap();
        {
            let mut chosen = lab.bench.chosen.lock().unwrap();
            chosen.calm = Duration::from_millis(1);
            chosen.proxies = ProxySettings {
                in_use: false,
                ..ProxySettings::default()
            }
            .rules();
        }
    }

    fn gets_clean(&self, number: usize) {
        let CacheTask::Clean { part, .. } = self.waits_for(number) else {
            panic!("ждали чистки: {:?}", self.waits_for(number));
        };
        self.shelves.clean.keep_unmade(&part).unwrap();
        self.ends(Ok(()));
    }

    pub(super) fn film_at(&self, number: usize) -> FramesTask {
        match self.waits_for(number) {
            CacheTask::Frames(task) => task,
            other => panic!("ждали кадров: {other:?}"),
        }
    }

    /// Помощник дописал кусок. Каким он вышел, говорит `print`: задание называет отпечаток не всегда.
    pub(super) fn renders(&self, task: &FramesTask, print: StackPrint) {
        self.puts(task.shelf, &task.order(print));
        self.ends(Ok(()));
    }

    fn puts(&self, shelf: FramesShelf, order: &StackOrder) {
        let folder = self.folder.path().join("cache");
        let folder = folder.join(shelf.kind().folder());
        let folder = folder.join(format!("{:016x}", order.print.number()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("film"), "film").unwrap();
        let (width, height) = (order.size.width, order.size.height);
        let about = format!(r#"{{"width":{width},"height":{height},"frames":90,"is_solid":true}}"#);
        std::fs::write(folder.join("about"), about).unwrap();
    }

    /// Отпечаток куска, каким его знает разбор монтажа на экране.
    fn print_of(&self, part: i64) -> StackPrint {
        until("разбора монтажа", || {
            self.known().frames.settled().is_some()
        });
        self.known().frames.plan().part(part).unwrap().whole
    }

    fn checks(&self, from: f64, to: f64) {
        let range = MediaRange::new(MediaTime::from_secs_f64(from), MediaTime::from_secs_f64(to));
        self.meets(Obstacles {
            checks: Some(range),
            ..Default::default()
        });
    }

    fn row(&self, job: JobId) -> Value {
        let JobState::Done { result } = self.bench.ended(job) else {
            panic!("просьба не кончилась");
        };
        let told = result.unwrap()["prepared"].as_array().unwrap().clone();
        told.last().unwrap().clone()
    }
}

fn range(from: &str, to: &str) -> Value {
    json!({ "frames": { "range": { "start": from, "end": to } } })
}

fn counts(row: &Value) -> [u64; 4] {
    ["ready", "missing", "failed", "outdated"].map(|name| row[name].as_u64().unwrap())
}

/// Окна нет, и отпечатков никто не знает: помощнику называют номера кусков. Файлы готовят только того отрезка, о котором просили.
#[test]
fn a_program_renders_a_range_without_a_window() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    let engineer = lab.bench.guest("engineer", &[Right::Engineering]);
    let job = lab.bench.orders(engineer, PREPARE, range("1s", "4s"));
    for (number, part) in [(1, 0), (2, 1)] {
        let task = lab.film_at(number);
        assert_eq!((task.part, task.print()), (part, None));
        assert_eq!(task.shelf, FramesShelf::Playback);
        lab.ends(Ok(()));
    }
    let row = lab.row(job);
    assert_eq!(
        (&row["what"], counts(&row)),
        (&json!("frames"), [2, 0, 0, 0])
    );

    let mut input = range("8s", "9s");
    input["frames"]["purpose"] = json!("originals");
    let job = lab.bench.orders(engineer, PREPARE, input);
    // Клип в этом месте просил убрать шум, и кадр рисуют уже по чистому.
    lab.gets_clean(3);
    let task = lab.film_at(4);
    assert_eq!((task.part, task.shelf), (2, FramesShelf::Originals));
    lab.fails();
    assert_eq!(counts(&lab.row(job)), [0, 0, 1, 0]);
}

/// Между клипами пусто, и рисовать там нечего. Готовым такое место не называют: на полке ничего не прибавилось.
#[test]
fn an_empty_place_is_not_called_ready() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    let clips = lab.bench.document().tracks()[0].clips()[..2].to_vec();
    lab.bench.person(EditorCommand::DeleteClips {
        clips: clips.iter().map(|clip| clip.id()).collect(),
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    });
    // Последний клип начинается с восьмой секунды, а до него теперь пусто.
    let job = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("0s", "2s"));
    lab.film_at(1);
    // Так отвечает помощник, когда соберёт монтаж и увидит, что рисовать нечего.
    lab.ends(Err(Stop::Skipped(Skipped::Empty)));
    let row = lab.row(job);
    assert_eq!((&row["empty"], counts(&row)), (&json!(1), [0, 0, 0, 0]));
}

/// Кадру не хватает маски, а вырезать её никто не собирается. Ждать нечего, и готовым такой кусок не называют.
#[test]
fn what_nobody_counts_is_named_missing() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    let job = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("1s", "2s"));
    lab.film_at(1);
    lab.ends(Err(Stop::Skipped(Skipped::TooEarly)));
    assert_eq!(counts(&lab.row(job)), [0, 1, 0, 0]);
    assert_eq!(lab.started(), 1);
}

/// Кеш полон, и рисовать отрезок некуда. Ждать можно и час, поэтому ждёт просьба, а не работа: помощник свободен для проб, а место появилось — отрезок рисуют без новой просьбы.
#[test]
fn a_range_waits_for_room_without_holding_the_helper() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.fills_cache(true);
    let order = || {
        lab.bench
            .orders(lab.bench.owner, PREPARE, range("1s", "5s"))
    };
    let JobState::Done { result } = lab.bench.ended(order()) else {
        panic!("просьба держит руку помощника");
    };
    let result = result.unwrap();
    assert_eq!(result["waits_for"], json!("room"));
    assert_eq!(
        counts(result["prepared"].as_array().unwrap().last().unwrap()),
        [0, 2, 0, 0]
    );
    let trying = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    assert!(matches!(lab.waits_for(1), CacheTask::Check { .. }));
    lab.fails();
    lab.bench.ended(trying);
    lab.stays_with(1);

    lab.fills_cache(false);
    assert_eq!(lab.film_at(2).part, 0);
    lab.ends(Ok(()));
    assert_eq!(lab.film_at(3).part, 1);
    lab.ends(Ok(()));
    lab.stays_with(3);
    until("просьба исполнена", || {
        lab.reads("cache.waiting").is_empty()
    });

    // Снять её можно, пока она ждёт.
    lab.fills_cache(true);
    lab.bench.ended(order());
    let waiting = lab.reads("cache.waiting");
    assert_eq!(waiting[0]["waits_for"], json!("room"));
    let forget = json!({ "request": waiting[0]["request"] });
    let forgotten = lab
        .bench
        .orders(lab.bench.owner, "cache.forget", forget.clone());
    assert!(matches!(lab.bench.ended(forgotten), JobState::Done { .. }));
    lab.fills_cache(false);
    lab.stays_with(3);
    let again = lab.bench.orders(lab.bench.owner, "cache.forget", forget);
    assert!(matches!(lab.bench.ended(again), JobState::Failed { .. }));
}

/// Место появилось, за отложенную просьбу взялись, и помощник на ней упал. Ждать больше нечего: просьбы в списке нет, а не «идёт» навсегда.
#[test]
fn a_waiting_request_ends_with_the_crash_of_its_work() {
    let lab = Lab::with_making(Arc::new(|_, _, _, _| panic!("так падает помощник")));
    lab.holds_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.fills_cache(true);
    let order = range("1s", "5s");
    let job = lab.bench.orders(lab.bench.owner, PREPARE, order);
    assert!(matches!(lab.bench.ended(job), JobState::Done { .. }));
    assert_eq!(lab.reads("cache.waiting")[0]["state"], json!("waiting"));
    lab.fills_cache(false);
    until("конца просьбы", || {
        lab.reads("cache.waiting").is_empty()
    });
}

/// Ждущая просьба программы держится на её праве: отобрали — за неё не берутся и тогда, когда место появилось, а вернувшееся право прежней
/// просьбы не оживляет.
#[test]
fn a_waiting_request_ends_with_the_right_of_who_asked() {
    const RIGHTS: [Right; 2] = [Right::ReadProject, Right::Engineering];
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.fills_cache(true);
    let program = lab.bench.guest("preparer", &RIGHTS);
    let job = lab.bench.orders(program, PREPARE, range("1s", "5s"));
    assert!(matches!(lab.bench.ended(job), JobState::Done { .. }));
    assert_eq!(lab.reads("cache.waiting")[0]["waits_for"], json!("room"));

    lab.bench.gives("preparer", &[Right::ReadProject]);
    lab.bench.gives("preparer", &RIGHTS);
    assert!(
        lab.reads("cache.waiting").is_empty(),
        "отобранное видно сразу"
    );
    lab.fills_cache(false);
    lab.stays_with(0);
}

/// Снять ждущую просьбу вправе тот, кто просил, и хозяин. Чужая программа — нет, а о той, что просили двое, отказ одного другому не мешает.
#[test]
fn a_waiting_request_is_taken_back_only_by_its_own() {
    const RIGHTS: [Right; 2] = [Right::ReadProject, Right::Engineering];
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.fills_cache(true);
    let first = lab.bench.guest("first", &RIGHTS);
    let other = lab.bench.guest("other", &RIGHTS);
    let asks = |who| {
        let job = lab.bench.orders(who, PREPARE, range("1s", "5s"));
        assert!(matches!(lab.bench.ended(job), JobState::Done { .. }));
    };
    let forgets = |who| {
        let number = lab.reads("cache.waiting")[0]["request"].clone();
        let input = json!({ "request": number });
        let job = lab.bench.orders(who, "cache.forget", input);
        lab.bench.ended(job)
    };
    let waiting = || lab.reads("cache.waiting").len();
    asks(first);
    let refused = forgets(other);
    assert!(
        matches!(&refused, JobState::Failed { refusal } if refusal.reason.as_deref() == Some(reasons::OWNER_ONLY)),
        "{refused:?}"
    );
    assert_eq!(waiting(), 1);

    asks(other);
    assert_eq!(waiting(), 1, "о том же самом второй раз не помнят");
    assert!(matches!(forgets(other), JobState::Done { .. }));
    assert_eq!(waiting(), 1, "первый своё не снимал");
    assert!(matches!(forgets(first), JobState::Done { .. }));
    assert_eq!(waiting(), 0);

    asks(first);
    assert!(matches!(forgets(lab.bench.owner), JobState::Done { .. }));
    assert_eq!(waiting(), 0, "хозяин снимает любую");
}

/// Первый кусок записали, а пока рисовали второй, полку очистили. Готовым называют только то, что лежит на ней в конце: стёртое рисуют снова.
#[test]
fn what_was_cleared_on_the_way_is_drawn_again() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    // Клип, который просит убрать шум, в отрезок не попал, и чистить его сейчас незачем.
    lab.bench.chosen.lock().unwrap().ahead.in_background = false;
    lab.shows();
    let prints: Vec<_> = (0..2).map(|part| lab.print_of(part)).collect();
    let job = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("0s", "5s"));
    lab.renders(&lab.film_at(1), prints[0]);
    let second = lab.film_at(2);
    let clear = json!({ "kinds": ["frames"] });
    let clearing = lab.bench.orders(lab.bench.owner, CLEAR, clear);
    assert!(matches!(lab.bench.ended(clearing), JobState::Done { .. }));
    lab.renders(&second, prints[1]);
    let again = lab.film_at(3);
    assert_eq!((again.part, again.print()), (0, Some(prints[0])));
    lab.renders(&again, prints[0]);
    assert_eq!(counts(&lab.row(job)), [2, 0, 0, 0]);
    assert!(prints.iter().all(|print| {
        let shelves = lab.known().frames.shelves();
        shelves.playback.has(*print)
    }));
}

/// Место кончилось посреди отрезка, а перед этим полку успели очистить. И здесь готовым зовут только то, что на ней лежит.
#[test]
fn a_range_that_waits_for_room_counts_what_lies_on_the_shelf() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.bench.chosen.lock().unwrap().ahead.in_background = false;
    lab.shows();
    let prints: Vec<_> = (0..2).map(|part| lab.print_of(part)).collect();
    let job = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("0s", "9s"));
    lab.gets_clean(1);
    lab.renders(&lab.film_at(2), prints[0]);
    let second = lab.film_at(3);
    let clear = json!({ "kinds": ["frames"] });
    let clearing = lab.bench.orders(lab.bench.owner, CLEAR, clear);
    assert!(matches!(lab.bench.ended(clearing), JobState::Done { .. }));
    lab.fills_cache(true);
    lab.renders(&second, prints[1]);
    assert_eq!(counts(&lab.row(job)), [1, 2, 0, 0]);

    lab.fills_cache(false);
    let mut drawn = [4, 5].map(|number| {
        let task = lab.film_at(number);
        lab.renders(&task, task.print().unwrap_or(prints[0]));
        task.part
    });
    drawn.sort_unstable();
    assert_eq!(drawn, [0, 2], "стёртое и недостающее");
}

/// Отрезка в монтаже нет, готовые кадры выключены, такого монтажа не бывает: отказывают сразу и по имени.
#[test]
fn an_impossible_range_is_refused_at_once() {
    let lab = Lab::with_three_clips();
    let why = |input: Value| {
        let refusal = lab.bench.acts(lab.bench.owner, PREPARE, input).unwrap_err();
        refusal.reason.unwrap_or_default().into_string()
    };
    assert_eq!(why(range("0s", "3s")), reasons::FRAMES_ARE_OFF);
    lab.wants(WhichFrames::OnlyAsked);
    assert_eq!(why(range("50s", "60s")), reasons::MOMENT_OUTSIDE);
    let mut inside = range("0s", "3s");
    inside["frames"]["sequence"] = json!({ "compound": 77 });
    assert_ne!(why(inside), "");
    lab.stays_with(0);
}

/// Монтаж на экране: готовое второй раз не рисуют, а кусок, который поправили посреди работы, уже никому не нужен.
#[test]
fn a_range_on_the_screen_skips_what_is_ready_and_what_was_edited() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    let prints: Vec<_> = (0..4).map(|part| lab.print_of(part)).collect();
    let job = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("0s", "12s"));
    let first = lab.film_at(2);
    assert_eq!((first.part, first.print()), (0, Some(prints[0])));
    // Второй кусок тем временем уже нарисовал кто-то другой.
    let ready = lab.film_at(2).order(prints[1]);
    lab.puts(FramesShelf::Playback, &ready);
    lab.known().frames.arrived(FramesShelf::Playback, prints[1]);
    // На полосе остальные ждут, хотя сами по себе никому не нужны.
    lab.shows();
    until("полосы", || {
        let states: Vec<_> = lab.reads(FRAMES);
        let states: Vec<_> = states.iter().map(|own| own["state"].clone()).collect();
        states == ["rendering", "ready", "waiting", "waiting"]
    });
    lab.renders(&first, prints[0]);
    assert_eq!(lab.film_at(3).part, 2);
    let last = lab.bench.document().tracks()[0].clips()[2].id();
    let mut style = lab.bench.document().clip(last).unwrap().style().clone();
    style.opacity = 50.0;
    lab.bench
        .person(EditorCommand::SetClipStyle { clip: last, style });
    lab.shows();
    lab.renders(&lab.film_at(3), prints[2]);
    assert_eq!(counts(&lab.row(job)), [3, 0, 0, 1]);
    assert_eq!(lab.started(), 3);
}

/// Сперва файлы, по которым рисуют, потом проверка по исходникам, а обычные кадры — после неё. Проверка бросает и начатое.
#[test]
fn a_check_goes_before_everything_that_can_wait() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::Everything);
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    let playback = lab.film_at(2);
    assert_eq!((playback.part, playback.shelf), (0, FramesShelf::Playback));
    lab.checks(3.5, 5.0);
    until("кадры бросили", || {
        lab.maker.state().dropped == 1
    });
    let original = lab.film_at(3);
    assert_eq!((original.part, original.shelf), (1, FramesShelf::Originals));
    // Рука на ползунке проверку не останавливает: её просили прямо сейчас.
    lab.attention.watch(attention::Sight {
        is_in_hand: true,
        ..still()
    });
    std::thread::sleep(Duration::from_millis(30));
    assert!(!lab.maker.state().is_held);
    lab.shows();
    lab.renders(&original, lab.print_of(1));
    let back = lab.film_at(4);
    assert_eq!((back.part, back.shelf), (0, FramesShelf::Playback));
    assert_eq!(lab.started(), 4);
}

/// Тяжёлые места находит замер, и пока программа сама читает файлы, его не начинают: он солгал бы.
#[test]
fn slow_parts_are_weighed_first() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::WhatIsSlow);
    lab.meets(Obstacles {
        reads_files: true,
        ..Default::default()
    });
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    lab.stays_with(1);
    lab.meets(Obstacles::default());
    let CacheTask::Weigh(task) = lab.waits_for(2) else {
        panic!("ждали замера кадров");
    };
    assert_eq!((task.parts, task.proxies), (vec![0, 1, 2, 3], None));
    let mut costs = FrameCosts::within(lab.folder.path().join("costs"), "test card");
    let seen = SeenAs {
        width: task.width,
        footage: Footage::Originals,
    };
    for (part, cost) in [(0, 5), (1, 90), (2, 5), (3, 5)] {
        costs.weighed(lab.print_of(part), seen, Duration::from_millis(cost));
    }
    costs.save_weighed();
    lab.ends(Ok(()));
    let slow = lab.film_at(3);
    assert_eq!(slow.part, 1);
    lab.renders(&slow, lab.print_of(1));
    lab.stays_with(3);
    let told = lab.counts_of_now();
    let row = told.last().unwrap();
    assert_eq!(
        row,
        &json!({ "what": "frames", "ready": 1, "missing": 0, "unmeasured": 0 })
    );
}

/// Плёнки, по которым рисуют, стёрли посреди дела. Виноват не кусок и не формат: рисовать его ещё придётся.
#[test]
fn a_part_spoiled_by_clearing_is_not_a_failure() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::Everything);
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    let first = lab.film_at(2);
    lab.gates.clone().clears(&[CacheKind::SmoothFrames], || ());
    lab.fails();
    assert_eq!(lab.film_at(3).print(), first.print());
    assert!(!lab.known().films.is_in_doubt());
    // А монтаж, который помощник собрал иначе, — беда куска, но не формата.
    let other = HelperFailure::Engine(EngineRefusal::NotPlayable);
    lab.ends(Err(Stop::Failed(other)));
    assert_ne!(lab.film_at(4).print(), first.print());
    assert!(!lab.known().films.is_in_doubt());
}

/// Отрезок, отложенный в прежнем проекте, не заказывают в новом, когда для него появилось место: просили о том монтаже. Чтениями службы здесь не спрашивают —
/// иначе о новом проекте они узнали бы от чтения, а не от своего потока.
#[test]
fn a_range_put_off_in_the_former_project_is_not_ordered_in_the_new_one() {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    lab.fills_cache(true);
    let order = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("1s", "5s"));
    lab.bench.ended(order);
    let film = Project::new(Default::default());
    lab.bench.host.open(Opened::new(film)).unwrap();
    // Два полных круга потока служб: в первом он услышал о новом проекте, во втором видит свободное место.
    let passes_a_round = || lab.bench.holds_next_settings_read().open();
    passes_a_round();
    let asked = lab.bench.jobs_of(PREPARE);
    lab.fills_cache(false);
    passes_a_round();
    passes_a_round();
    assert_eq!(lab.bench.jobs_of(PREPARE), asked);
}

/// Просьба об отрезке ждёт места, а план на экране посчитан.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let lab = Lab::with_three_clips();
    lab.wants(WhichFrames::OnlyAsked);
    lab.shows();
    lab.gets_clean(1);
    lab.shows();
    lab.fills_cache(true);
    let order = lab
        .bench
        .orders(lab.bench.owner, PREPARE, range("1s", "5s"));
    lab.bench.ended(order);
    until("полосы", || !lab.reads(FRAMES).is_empty());
    let reads = [
        "cache.waiting",
        "cache.frames",
        "cache.progress",
        "cache.clips",
    ];
    let reads = reads.map(|query| (query, json!({})));
    let [waiting, frames, _, clips] = switching.switched(&lab.bench, reads);
    assert_eq!([waiting, frames, clips], [json!([]), json!([]), json!([])]);
}
