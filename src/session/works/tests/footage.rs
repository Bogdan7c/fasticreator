//! Улучшенные файлы впрок: шум, детали, плавные кадры — по очереди, каждый шаг из готового прошлого. И что бывает, когда готовое убирают из-под рук.
use super::{
    cache_lab::{Lab, until},
    copies::seconds,
    *,
};
use crate::{
    cache_making::CacheTask,
    engine::{
        ahead::{
            footage::FootageJob,
            frames::{Verdict, WhichFrames},
        },
        cache_kind::CacheKind,
    },
    model::{
        clip_style::ClipStyle,
        detail::DetailCare,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        settings::FrameRate,
        speed_curve::{FrameFill, SpeedRendering},
        time::TimeRange,
    },
    session::services::ahead::{
        measure::MEASURE,
        prepare::PREPARE,
        told::{CLIPS, PROGRESS},
        tries::TRY,
        turns::Obstacles,
    },
    test_support::DirectEdits as _,
};
use kernel::{Opened, ProjectTurn};
use media_engine::{
    denoise::CleanPart,
    detail::DetailPart,
    films::FilmFormat,
    smooth::SmoothPart,
    time::{MediaRange, MediaTime},
};

/// О чём просит клип.
#[derive(Clone, Copy)]
pub(super) enum Asks {
    Everything,
    CleanOnly,
}

impl Lab {
    /// Две секунды файла, снятого вдвое медленнее показа.
    fn with_footage(asks: Asks) -> Self {
        Self::with_long_footage(asks, 2.0)
    }

    fn with_long_footage(asks: Asks, length: f64) -> Self {
        let lab = Self::new();
        lab.opens_footage(asks, length);
        let mut chosen = lab.bench.chosen.lock().unwrap();
        chosen.calm = Duration::from_millis(1);
        // Копии считают в своём потоке: успел он раньше — первым взвесят файл, а проверки здесь о самих файлах.
        chosen.proxies.in_use = false;
        drop(chosen);
        lab
    }

    /// Открывает проект с этим файлом: новый, даже если такой уже был открыт.
    pub(super) fn opens_footage(&self, asks: Asks, length: f64) {
        let lab = self;
        let file = lab.folder.path().join("street.mp4");
        std::fs::write(&file, "video").unwrap();
        let mut film = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new("street.mp4", streams, seconds(20.0))
            .with_frame_rate(FrameRate::whole(30).unwrap())
            .with_path(file.to_str().unwrap());
        let media = film.add_source(source).unwrap();
        let track = film.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, seconds(length)).unwrap();
        let half = Speed::from_multiplier(0.5).unwrap();
        let clip = ClipSpec::media("street.mp4", media, range, Time::ZERO, half);
        let clip = film.add_clip(track, clip).unwrap();
        let mut style = ClipStyle::default();
        style.denoise = 100;
        if matches!(asks, Asks::Everything) {
            style.detail = DetailCare {
                strength: 100,
                ..DetailCare::default()
            };
            let rendering = SpeedRendering {
                frames: FrameFill::Smooth,
                ..SpeedRendering::default()
            };
            film.set_clip_speed_rendering(clip, rendering).unwrap();
        }
        film.set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        lab.bench.host.open(Opened::new(film)).unwrap();
    }

    /// Каким форматом велено писать это дело.
    fn format_of(&self, number: usize) -> FilmFormat {
        match self.waits_for(number) {
            CacheTask::Clean { style, .. } => style.format,
            other => panic!("ждали чистки: {other:?}"),
        }
    }

    pub(super) fn cleans(&self, number: usize) -> CleanPart {
        match self.waits_for(number) {
            CacheTask::Clean { part, .. } => part,
            other => panic!("ждали чистки: {other:?}"),
        }
    }

    fn details(&self, number: usize) -> DetailPart {
        match self.waits_for(number) {
            CacheTask::Detail { part, .. } => part,
            other => panic!("ждали деталей: {other:?}"),
        }
    }

    fn draws(&self, number: usize) -> SmoothPart {
        match self.waits_for(number) {
            CacheTask::Smooth { part, .. } => part,
            other => panic!("ждали плавных кадров: {other:?}"),
        }
    }

    pub(super) fn puts_clean(&self, number: usize) {
        let part = self.cleans(number);
        self.shelves.clean.keep_unmade(&part).unwrap();
        self.ends(Ok(()));
    }
}

/// Программа просит приготовить монтаж: чистят, прибавляют детали уже чистому, рисуют по готовому, а потом берутся за копии.
#[test]
fn every_step_is_made_from_the_one_before() {
    let lab = Lab::with_footage(Asks::Everything);
    lab.bench.chosen.lock().unwrap().proxies.in_use = true;
    let job = lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    lab.cleans(1);
    let states = |lab: &Lab| -> Vec<Value> {
        let clips = lab.reads(CLIPS);
        clips.iter().map(|own| own["state"].clone()).collect()
    };
    assert_eq!(states(&lab), ["working", "waiting", "waiting"]);
    lab.puts_clean(1);
    for number in [2, 3] {
        let part = lab.details(number);
        assert!(part.look.clean.is_some(), "детали прибавляют чистому");
        lab.shelves.detail.keep_unmade(&part).unwrap();
        lab.ends(Ok(()));
    }
    let part = lab.draws(4);
    assert!(part.retouch.clean.is_some() && part.retouch.detail.is_some());
    lab.shelves.smooth.keep_unpainted(&part).unwrap();
    lab.ends(Ok(()));
    assert!(matches!(lab.waits_for(5), CacheTask::WeighFile { .. }));
    lab.fails();
    assert!(matches!(lab.bench.ended(job), JobState::Done { .. }));
    assert_eq!(states(&lab), ["ready", "ready", "ready"]);
    let told = lab.reads(PROGRESS);
    let ready: Vec<_> = told[..5].iter().map(|own| &own["ready"]).collect();
    assert_eq!(ready, [0, 1, 2, 60, 0]);
    assert!(told.iter().all(|own| own["missing"] == 0));
}

/// Программа открыла проект и тут же просит приготовить монтаж, а поток служб о новом проекте ещё не слышал. Услышав, он не должен забыть то, что работа уже записала.
#[test]
fn a_service_thread_late_for_the_new_project_forgets_nothing() {
    let lab = Lab::new();
    let stock = Arc::clone(&lab.bench.stock);
    let rounds = || stock.rounds.load(Ordering::SeqCst);
    // О первом проекте память уже знает, а поток служб встаёт посреди круга.
    until("первый круг", || rounds() > 0);
    let gate = Gate::default();
    *stock.stalls.lock().unwrap() = Some(gate.clone());
    lab.attention.stir();
    gate.wait_for_work();
    lab.opens_footage(Asks::CleanOnly, 2.0);
    lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    lab.cleans(1);
    let before = rounds();
    gate.open();
    // Второй круг после ворот начался уже с новым проектом целиком.
    until("круг о новом проекте", || {
        rounds() >= before + 2
    });
    let states = lab.reads(CLIPS);
    let states: Vec<_> = states.iter().map(|own| &own["state"]).collect();
    assert_eq!(states, ["working"]);
}

/// Из файла не вышло убрать шум. Второй раз тем же форматом не пробуют, а следующие шаги его не ждут: они берут исходный файл.
#[test]
fn a_file_that_cannot_be_cleaned_does_not_stop_the_rest() {
    let lab = Lab::with_footage(Asks::Everything);
    let job = lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    lab.cleans(1);
    lab.fails();
    lab.details(2);
    assert_eq!(lab.reads(CLIPS)[0]["state"], "failed");
    lab.fails();
    // Неудача первого куска о втором ничего не говорит.
    lab.details(3);
    lab.fails();
    lab.draws(4);
    lab.fails();
    lab.waits_for(5);
    lab.fails();
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("неудача одного шага не должна срывать просьбу");
    };
    let told = result.unwrap()["prepared"].clone();
    // Первая строка — о краях.
    for step in &told.as_array().unwrap()[1..4] {
        assert_eq!(
            (&step["missing"], &step["failed_clips"]),
            (&json!(0), &json!(1))
        );
    }
}

/// Кеш очистили, пока помощник работал. Готового на диске нет — делают снова в той же работе, и неудачей это не считают.
#[test]
fn what_was_cleared_on_the_way_is_made_again() {
    let lab = Lab::with_footage(Asks::Everything);
    let gates = lab.gates.clone();
    lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    let part = lab.cleans(1);
    gates.clears(&[CacheKind::CleanFootage], || ());
    lab.ends(Ok(()));
    assert_eq!(
        lab.cleans(2),
        part,
        "готовое стёрли раньше, чем о нём узнали"
    );
    lab.puts_clean(2);
    let part = lab.details(3);
    // Чистый файл убрали из-под рук, и помощник сорвался. Ни файл, ни формат не виноваты.
    gates.clears(&[CacheKind::CleanFootage], || ());
    lab.fails();
    assert_eq!(lab.details(4), part);
    assert!(!lab.known().films.is_in_doubt());
}

/// Чистый кусок дорог: ради пробы записи его не бросают, рука на ползунке ему не мешает. А замер всех форматов начинают сразу.
#[test]
fn a_begun_file_is_finished_unless_everything_is_measured() {
    let lab = Lab::with_footage(Asks::CleanOnly);
    lab.shows();
    let part = lab.cleans(1);
    lab.attention.watch(attention::Sight {
        is_in_hand: true,
        ..card::still()
    });
    let trying = lab.bench.orders(lab.bench.owner, TRY, json!({}));
    lab.stays_with(1);
    let is_untouched = || {
        let maker = lab.maker.state();
        maker.dropped == 0 && !maker.is_held
    };
    assert!(is_untouched());
    let one = json!({ "formats": ["hevc"] });
    lab.bench.orders(lab.bench.owner, MEASURE, one);
    until("чистку бросили", || {
        lab.maker.state().dropped == 1
    });
    assert!(matches!(lab.waits_for(2), CacheTask::Check { .. }));
    lab.fails();
    lab.bench.ended(trying);
    assert!(matches!(lab.waits_for(3), CacheTask::Trial { .. }));
    lab.ends(Ok(()));
    lab.shows();
    assert_eq!(lab.cleans(4), part);
}

/// В фоне считать не велено: файлы улучшит экспорт. Но отрезок проверяют по исходникам, и улучшенное нужно сейчас, не дожидаясь покоя.
#[test]
fn footage_waits_for_the_export_unless_originals_are_checked() {
    let lab = Lab::with_footage(Asks::CleanOnly);
    {
        let mut chosen = lab.bench.chosen.lock().unwrap();
        chosen.ahead.in_background = false;
        chosen.calm = PATIENCE * 10;
    }
    lab.shows();
    lab.stays_with(0);
    lab.meets(Obstacles {
        checks: Some(MediaRange::new(
            MediaTime::ZERO,
            MediaTime::from_secs_f64(1.0),
        )),
        ..Default::default()
    });
    lab.cleans(1);
}

/// Окно показало монтаж и свернулось: кадров у него больше нет. Каждое готовое дело всё равно ведёт к следующему, и цепочка доходит до готовых кадров.
#[test]
fn a_hidden_window_does_not_stop_the_chain() {
    let lab = Lab::with_footage(Asks::Everything);
    lab.wants(WhichFrames::Everything);
    lab.shows();
    lab.puts_clean(1);
    for number in [2, 3] {
        let part = lab.details(number);
        lab.shelves.detail.keep_unmade(&part).unwrap();
        lab.ends(Ok(()));
    }
    let part = lab.draws(4);
    lab.shelves.smooth.keep_unpainted(&part).unwrap();
    lab.ends(Ok(()));
    let film = lab.film_at(5);
    lab.renders(&film, film.print().unwrap());
    let known = &lab.known().frames;
    until("готовые кадры", || {
        let plan = known.settled();
        plan.is_some_and(|plan| plan.count(Verdict::Ready) == 1)
    });
    lab.stays_with(5);
}

/// Формат видеокарты не дался, и проба это подтвердила. Другим пишут сразу, хотя окно свёрнуто и о пробе не слышало.
#[test]
fn another_format_is_taken_without_a_frame_of_the_window() {
    let lab = Lab::with_footage(Asks::CleanOnly);
    lab.shows();
    let part = lab.cleans(1);
    assert_eq!(lab.format_of(1), FilmFormat::Hevc);
    lab.fails();
    assert!(matches!(lab.waits_for(2), CacheTask::Trial { .. }));
    lab.fails();
    assert_eq!(lab.cleans(3), part);
    assert_ne!(lab.format_of(3), FilmFormat::Hevc);
}

/// Не вышел один кусок — остальные куски того же файла тут ни при чём.
#[test]
fn a_failed_piece_does_not_give_up_the_rest_of_the_file() {
    let lab = Lab::with_long_footage(Asks::CleanOnly, 16.0);
    let job = lab.bench.orders(lab.bench.owner, PREPARE, json!({}));
    let first = lab.cleans(1);
    lab.fails();
    let next = lab.cleans(2);
    assert_ne!(next.number, first.number);
    lab.puts_clean(2);
    let JobState::Done { result } = lab.bench.ended(job) else {
        panic!("неудача одного куска не должна срывать просьбу");
    };
    let clean = &result.unwrap()["prepared"][1];
    let numbers = ["ready", "missing", "failed_clips"].map(|name| clean[name].as_u64().unwrap());
    assert_eq!(numbers, [1, 0, 1]);
}

/// Не вышло, причину устранили и открыли другой проект с тем же файлом: пробуют снова. А в прежнем проекте сами второй раз не начинают.
#[test]
fn a_failure_is_forgotten_with_the_project() {
    let lab = Lab::with_footage(Asks::CleanOnly);
    {
        let mut chosen = lab.bench.chosen.lock().unwrap();
        chosen.ahead.format = Some(FilmFormat::Hevc);
        chosen.proxies.in_use = false;
    }
    lab.shows();
    let part = lab.cleans(1);
    lab.fails();
    assert!(matches!(lab.waits_for(2), CacheTask::Trial { .. }));
    lab.ends(Ok(()));
    lab.shows();
    lab.stays_with(2);
    lab.opens_footage(Asks::CleanOnly, 2.0);
    lab.shows();
    assert_eq!(lab.cleans(3), part);
}

/// Работа прежнего проекта сорвалась, когда открыт уже другой, с тем же самым файлом. Её неудача о нём ничего не говорит: в новом проекте пробуют сами.
#[test]
fn a_late_failure_of_the_closed_project_is_not_believed() {
    let lab = Lab::with_footage(Asks::CleanOnly);
    lab.shows();
    let part = lab.cleans(1);
    let before = lab.bench.host.everywhere().project;
    lab.opens_footage(Asks::CleanOnly, 2.0);
    lab.shows();
    fails_late(&lab, before, &FootageJob::Clean(part.clone()));
    lab.shows();
    let known = &lab.known().footage;
    until("плана", || known.settled().is_some());
    let jobs = known.plan().in_order(MediaTime::ZERO);
    assert_eq!(jobs, [FootageJob::Clean(part)]);
}

fn fails_late(lab: &Lab, project: ProjectTurn, job: &FootageJob) {
    let why = "The disk is full".to_owned().into();
    lab.known().hears_of(Some(project), |known| {
        known.footage.lost(job, FilmFormat::Hevc, &why);
    });
}
