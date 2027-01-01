//! Лёгкие копии впрок и по просьбе: что пишут первым, кому уступают и чем это кончается.
use super::{
    cache_lab::{Lab, until},
    card::still,
    *,
};
use crate::{
    cache_making::{CacheTask, Stop},
    engine::file_paces::FileNote,
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        per_row::Whereabouts,
        project::{ClipSpec, Speed, TrackKind},
        settings::FrameSize,
        time::TimeRange,
    },
    session::services::ahead::{prepare::PREPARE, told::PROGRESS, tries::TRY, turns::Obstacles},
    test_support::DirectEdits as _,
};
use kernel::Opened;
use media_engine::{
    films::FilmFormat,
    proxies::{FilePace, ProxyPart},
};

impl Lab {
    /// Монтаж из одного файла длиной в три куска копии.
    pub(super) fn with_a_heavy_film() -> Self {
        Self::with_films(&[("clip.mov", 25.0)])
    }

    /// Монтаж из этих файлов, один за другим.
    fn with_films(files: &[(&str, f64)]) -> Self {
        Self::new().holding(files)
    }

    pub(super) fn holding(self, files: &[(&str, f64)]) -> Self {
        let lab = self;
        let mut film = Project::new(Default::default());
        let track = film.add_track(TrackKind::Video, "V1");
        let mut start = Time::ZERO;
        for (name, length) in files {
            let file = lab.folder.path().join(name);
            std::fs::write(&file, name).unwrap();
            let end = start.checked_add(seconds(*length)).unwrap();
            let range = TimeRange::new(start, end).unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new(name, streams, seconds(*length));
            let source = source.with_path(file.to_str().unwrap());
            let source = source.with_video_frame_size(FrameSize::new(1920, 1080).unwrap());
            let media = film.add_source(source).unwrap();
            let clip = ClipSpec::media(name, media, range, Time::ZERO, Speed::NORMAL);
            film.add_clip(track, clip).unwrap();
            start = end;
        }
        lab.bench.host.open(Opened::new(film)).unwrap();
        // Покоя здесь ждут мгновение, но ждут: пока рука держит ползунок, его нет.
        lab.bench.chosen.lock().unwrap().calm = Duration::from_millis(1);
        lab
    }

    /// Помощник померил файл: кадр разбирают почти столько же, сколько он виден.
    pub(super) fn weighs(&self, number: usize) {
        let CacheTask::WeighFile { source, .. } = self.waits_for(number) else {
            panic!("ждали замера");
        };
        let pace = FilePace {
            takes: Duration::from_millis(30),
            frame: Duration::from_millis(33),
        };
        let mut paces = self.paces_of_helper();
        paces.remember(&source, FileNote::Takes(pace)).unwrap();
        self.ends(Ok(()));
    }

    fn copies(&self, number: usize) -> ProxyPart {
        match self.waits_for(number) {
            CacheTask::Proxy { part, .. } => part,
            other => panic!("ждали копии: {other:?}"),
        }
    }

    /// Помощник дописал кусок.
    fn writes(&self, part: &ProxyPart) {
        self.known().proxies.shelf().keep_unmade(part).unwrap();
        self.ends(Ok(()));
    }
}

pub(super) fn seconds(at: f64) -> Time {
    Time::try_from_secs_f64(at).unwrap()
}

fn looking_at(second: f64) -> attention::Sight {
    attention::Sight {
        looked_at: attention::LookedAt {
            moment: seconds(second),
            ..Default::default()
        },
        ..still()
    }
}

/// Программа просит приготовить монтаж и дожидается конца. Кусок, который не вышел, остальным не мешает.
#[test]
fn a_program_prepares_the_montage_to_the_end() {
    let lab = Lab::with_a_heavy_film();
    let engineer = lab
        .bench
        .guest("engineer", &[Right::Engineering, Right::ReadProject]);
    let job = lab.bench.orders(engineer, PREPARE, json!({}));
    lab.weighs(1);
    let first = lab.copies(2);
    lab.writes(&first);
    assert_eq!(lab.copies(3).number, 1);
    lab.fails();
    // Виноват мог быть формат видеокарты: его пробуют, но просьбу не бросают.
    let last = lab.copies(4);
    lab.writes(&last);
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("подготовка не кончилась");
    };
    let told = result.unwrap()["prepared"].as_array().unwrap().clone();
    let proxies = told.last().unwrap();
    let numbers = ["ready", "missing", "unmeasured"].map(|name| proxies[name].as_u64().unwrap());
    assert_eq!(numbers, [2, 0, 0]);
    assert_eq!(lab.reads(PROGRESS)[..told.len()], told);
    let trial = CacheTask::Trial {
        format: FilmFormat::Hevc,
    };
    assert_eq!(lab.waits_for(5), trial);
}

/// Монтажа на экране нет — сами за копии не берутся, а смотреть, сколько готово, можно и без окна.
#[test]
fn without_a_window_copies_are_made_only_when_asked() {
    let lab = Lab::with_a_heavy_film();
    lab.attention.stir();
    lab.stays_with(0);
    let reader = lab.bench.guest("reader", &[Right::ReadProject]);
    let refused = lab.bench.acts(reader, PREPARE, json!({})).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::Engineering));
    let told = lab.reads(PROGRESS);
    assert_eq!(
        (&told[4]["what"], &told[4]["missing"]),
        (&json!("proxies"), &json!(0))
    );
}

/// Дело уже заказали, но помощник за него не взялся: идёт показ. Человек тем временем ушёл в другое место монтажа — начинают оттуда.
#[test]
fn what_is_near_the_playhead_goes_first() {
    let lab = Lab::with_films(&[("one.mov", 5.0), ("two.mov", 5.0)]);
    let plays = |sight| attention::Sight {
        is_playing: true,
        ..sight
    };
    lab.shows();
    lab.attention.watch(plays(looking_at(1.0)));
    lab.stays_with(0);
    lab.attention.watch(plays(looking_at(7.0)));
    lab.attention.stir();
    lab.stays_with(0);
    lab.attention.watch(looking_at(7.0));
    let CacheTask::WeighFile { source, .. } = lab.waits_for(1) else {
        panic!("ждали замера");
    };
    assert_eq!(source.file_name().unwrap(), "two.mov");
}

/// Тот же уход в другое место, но так, как это делает окно: на ходу показа службы никто не будит, а остановили — помощник свободен раньше, чем службы выбрали
/// заново. За выбранное для прежнего места он не берётся.
#[test]
fn a_piece_chosen_for_the_former_place_is_not_taken_up() {
    let lab = Lab::with_films(&[("one.mov", 5.0), ("two.mov", 5.0)]);
    let plays = |second| attention::Sight {
        is_playing: true,
        ..looking_at(second)
    };
    let stock = Arc::clone(&lab.bench.stock);
    let holds = || {
        let gate = Gate::default();
        *stock.stalls.lock().unwrap() = Some(gate.clone());
        lab.attention.stir();
        gate.wait_for_work();
        gate
    };
    let releases = |gate: Gate| {
        *stock.stalls.lock().unwrap() = None;
        gate.open();
    };
    // Окно показывает начало, и кусок для него заказывают уже на ходу показа.
    let gate = holds();
    lab.shows();
    lab.attention.watch(plays(1.0));
    until("плана копий", || {
        lab.known().proxies.settled().is_some()
    });
    releases(gate);
    let works = &lab.bench.engine.works;
    let hand = works.port.service(PREPARE).unwrap().occupation();
    until("заказа", || works.is_busy(hand));
    // Показ ушёл в другое место и встал, а службы ещё заняты прежним кругом.
    let gate = holds();
    lab.attention.watch(plays(7.0));
    lab.attention.watch(looking_at(7.0));
    lab.stays_with(0);
    releases(gate);
    let CacheTask::WeighFile { source, .. } = lab.waits_for(1) else {
        panic!("ждали замера");
    };
    assert_eq!(source.file_name().unwrap(), "two.mov");
}

/// Окно показало монтаж, и никто ни о чём не просил: файл меряют и пишут все куски его копии.
#[test]
fn a_shown_montage_gets_its_copies_by_itself() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.weighs(1);
    for (started, number) in [(2, 0), (3, 1), (4, 2)] {
        let part = lab.copies(started);
        assert_eq!(part.number, number);
        lab.writes(&part);
    }
    until("всё готово", || {
        lab.shows();
        let plan = lab.known().proxies.settled();
        plan.is_some_and(|plan| !plan.has_work() && plan.ready() == 3)
    });
    lab.stays_with(4);
}

/// Файл переписали под прежним именем. Что бы ни вышло с прежним — не померился он или его копия уже лежала готовой, — новый меряют и копируют заново, хотя дело называется так же.
#[test]
fn a_rewritten_file_gets_another_copy() {
    let lab = Lab::with_films(&[("clip.mov", 5.0)]);
    let file = lab.folder.path().join("clip.mov");
    lab.shows();
    assert!(matches!(lab.waits_for(1), CacheTask::WeighFile { .. }));
    lab.fails();
    lab.stays_with(1);
    let pages = lab.bench.engine.pages();
    until("первого взгляда", || {
        matches!(pages.whereabouts(&file), Whereabouts::At(_))
    });
    std::fs::write(&file, "another film").unwrap();
    lab.weighs(2);
    let part = lab.copies(3);
    lab.writes(&part);
    lab.stays_with(3);
    std::fs::write(&file, "the third film of them").unwrap();
    lab.weighs(4);
    assert_eq!(lab.copies(5), part);
    lab.writes(&part);
    lab.stays_with(5);
}

/// Окно показало монтаж один раз и свернулось. О том, что копии готовы, узнают и без него: их ждёт следующее дело.
#[test]
fn a_hidden_window_learns_that_its_copies_are_ready() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.weighs(1);
    for started in 2..5 {
        let part = lab.copies(started);
        lab.writes(&part);
    }
    until("всё готово", || {
        let plan = lab.known().proxies.settled();
        plan.is_some_and(|plan| !plan.has_work() && plan.ready() == 3)
    });
    lab.stays_with(4);
}

/// Человек попросил о пробе, пока пишется копия. Копию бросают сразу, а когда проба кончилась, берутся за неё снова.
#[test]
fn a_copy_yields_to_what_a_person_asks_for() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.weighs(1);
    let part = lab.copies(2);
    let job = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    assert!(matches!(lab.waits_for(3), CacheTask::Check { .. }));
    assert_eq!(
        lab.maker.state().dropped,
        1,
        "двух помощников рядом не бывает"
    );
    lab.fails();
    lab.bench.ended(job);
    assert_eq!(lab.copies(4), part);
}

/// Рука на ползунке важнее копии: помощник замирает посреди дела и идёт дальше, когда она успокоилась.
#[test]
fn a_hand_on_a_slider_makes_a_copy_stand_still() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.weighs(1);
    lab.copies(2);
    until("помощник идёт", || !lab.maker.state().is_held);
    lab.attention.watch(attention::Sight {
        is_in_hand: true,
        ..still()
    });
    until("помощник замер", || lab.maker.state().is_held);
    lab.shows();
    until("помощник пошёл", || !lab.maker.state().is_held);
    assert_eq!((lab.started(), lab.maker.state().dropped), (2, 0));
}

/// Начатое доделывают, а нового не начинают: кеш полон или открыты настройки.
#[test]
fn obstacles_hold_the_next_copy() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.weighs(1);
    let first = lab.copies(2);
    lab.fills_cache(true);
    lab.stays_with(2);
    assert_eq!(lab.maker.state().dropped, 0, "начатое доделывают");
    lab.writes(&first);
    lab.stays_with(2);
    lab.fills_cache(false);
    let second = lab.copies(3);
    lab.meets(Obstacles {
        is_being_set_up: true,
        ..Default::default()
    });
    lab.writes(&second);
    lab.stays_with(3);
    assert_eq!(lab.maker.state().dropped, 0);
}

/// Пока программа сама читает файлы, замер солгал бы, и верили бы ему всегда. А копии уже измеренного пишут.
#[test]
fn nothing_is_measured_while_files_are_read() {
    let lab = Lab::with_a_heavy_film();
    lab.meets(Obstacles {
        reads_files: true,
        ..Default::default()
    });
    lab.shows();
    lab.stays_with(0);
    lab.meets(Obstacles::default());
    lab.weighs(1);
    lab.meets(Obstacles {
        reads_files: true,
        ..Default::default()
    });
    lab.copies(2);
}

/// Помощник не завёлся. Второй раз с тем же не лезут, а остальное дела не ждёт: план об этом куске больше не говорит.
#[test]
fn a_copy_whose_helper_never_started_is_not_asked_for_again() {
    let lab = Lab::with_a_heavy_film();
    lab.shows();
    lab.waits_for(1);
    lab.ends(Err(Stop::NotStarted("no memory".to_owned())));
    until("план пуст", || {
        let plan = lab.known().proxies.settled();
        plan.is_some_and(|plan| !plan.has_work())
    });
    lab.stays_with(1);
}
