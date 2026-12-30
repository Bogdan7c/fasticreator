//! Неисправности, внесённые в сам движок: кеш, который теряет готовое, и поток, который не берётся за заказ. Ни одна запись не
//! подделана: причину и пострадавшие кадры находят по тому, что движок рассказал о себе сам. Потом то же без длительностей: беда
//! видна, а вывод честно ограничен.
//!
//! Отдельная программа: и журнал, и неисправности у процесса одни на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use gpu::Gpu;
use media_engine::{faults, playback::Player, test_support::*};
use recorder::{
    Cancel, Conclusion, Draft, Entry, Evidence, Fact, FlightRecorder, Levels, Missing, Offer,
    Period, PieceKind, Story,
};
use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, Id, Level, Subsystem};

const FAULT_AT: f64 = 1.0;
const UNTIL: f64 = 2.8;
/// Номер кеша кадров файла: `docs/core/events.md`.
const FILE_PICTURES: i64 = 1;

/// Проверки идут подряд: журнал и неисправности у них общие.
#[test]
fn faults_put_into_the_engine_are_found_by_its_own_records() {
    let flight = black_box(Level::Telemetry);
    let gpu = gpu();
    a_cache_that_forgets(&flight, &gpu);
    a_job_nobody_takes(&flight, &gpu);
    let mut quiet = (*flight.settings()).clone();
    quiet.memory.levels = Levels::everywhere(Level::Events);
    assert_eq!(flight.apply(quiet).corrections, []);
    without_timings(&flight, &gpu);
}

/// Большая неподвижная картинка: положить её в видеопамять дорого, а показывать готовую — нет.
fn huge_still() -> PathBuf {
    media(
        "huge-still.png",
        "-f lavfi -i testsrc2=s=7680x4320 -frames:v 1 -pix_fmt rgb24",
    )
}

/// Кеш теряет готовое с первой секунды и до третьей.
fn forgetful(flight: &FlightRecorder, gpu: &Gpu) -> (Story, Vec<FrameId>) {
    let still = footage(7, huge_still(), 0.0, 30.0);
    let scene = Scene::begin(flight);
    let mut broken = None;
    let player = play_with(gpu, montage(vec![still]), UNTIL, |_, at| {
        if at >= FAULT_AT && broken.is_none() {
            broken = Some(faults::forget_pictures());
        }
    });
    let story = story_of(scene, player, harmed);
    drop(broken);
    let harmed = harmed(&story);
    (story, harmed)
}

/// Кадры, которые опоздали или пропали после неисправности.
fn harmed(story: &Story) -> Vec<FrameId> {
    let late = named(story, "playback.frame.late").chain(named(story, "playback.frame.skipped"));
    let mut frames: Vec<_> = late
        .filter(|entry| happened_after_the_fault(story, entry))
        .map(frame_of)
        .collect();
    frames.sort_unstable();
    frames.dedup();
    frames
}

/// Разгон не в счёт: на медленной видеокарте первые кадры опаздывают сами по себе.
fn happened_after_the_fault(story: &Story, entry: &Entry) -> bool {
    let frame = frame_of(entry);
    let mut orders = named(story, "playback.frame.ordered");
    let order = orders.find(|order| order.is_about(frame));
    order.is_some_and(|order| whole(order, "at") >= seconds(FAULT_AT).ticks())
}

/// Ждёт самого вреда, а не срока: слабая машина рассказывает о нём позже.
#[track_caller]
fn story_of(scene: Scene<'_>, player: Player, harmed: impl Fn(&Story) -> Vec<FrameId>) -> Story {
    let deadline = Instant::now() + PATIENCE;
    while harmed(&scene.so_far()).is_empty() {
        assert!(
            Instant::now() < deadline,
            "неисправность никому не навредила"
        );
        player.poll();
        thread::sleep(Duration::from_millis(20));
    }
    scene.story(player)
}

/// Кадры, ради которых в этот кеш ходили и ничего не нашли.
fn missed(story: &Story) -> BTreeSet<FrameId> {
    let looked = named(story, "cache.looked");
    let looked =
        looked.filter(|entry| whole(entry, "cache") == FILE_PICTURES && whole(entry, "misses") > 0);
    let jobs: Vec<Id> = looked.flat_map(Entry::subjects).collect();
    let frames = jobs.into_iter().flat_map(|job| {
        let prepared = named(story, "playback.frame.prepare");
        let own = prepared.filter(move |entry| entry.is_about(job));
        own.map(frame_of).collect::<Vec<_>>()
    });
    frames.collect()
}

fn a_cache_that_forgets(flight: &FlightRecorder, gpu: &Gpu) {
    let (story, harmed) = forgetful(flight, gpu);
    let missed = missed(&story);
    // Картинка одна на весь клип: исправный кеш промахнулся бы один раз.
    assert!(missed.len() > 3, "{missed:?}");
    // Виновата перевозка картинки, а рядом среди причин — промах, из-за которого её повезли.
    let mut proven = 0;
    for frame in harmed.iter().filter(|frame| missed.contains(frame)) {
        let explanation = story.explain(*frame);
        let first = explanation.delays.first();
        if first.is_none_or(|delay| delay.entry.name() != "decoding.import") {
            continue;
        }
        assert_eq!(whole(first.unwrap().entry, "clip"), 7);
        let is_miss = |entry: &&Entry| {
            entry.name() == "cache.looked"
                && whole(entry, "cache") == FILE_PICTURES
                && whole(entry, "misses") > 0
        };
        let is_seen = explanation.points.iter().any(|entry| is_miss(entry));
        assert!(is_seen, "{}", describe(&explanation));
        proven += 1;
    }
    assert!(proven > 0, "{harmed:?} и {missed:?}");
    // Кадры до неисправности картинку заново не везли: первый не в счёт.
    let early = named(&story, "playback.frame.ordered")
        .filter(|order| whole(order, "at") < seconds(FAULT_AT * 0.8).ticks())
        .map(frame_of)
        .filter(|frame| missed.contains(frame));
    assert!(early.count() <= 1);
}

/// Файл следующего клипа заказали заранее, а поток стоит. Когда приходит пора, кадр ждёт не чтения, а своей очереди.
fn unattended(flight: &FlightRecorder, gpu: &Gpu) -> Story {
    let mut next = footage(7, raw_pictures(), 0.0, RAW_SECONDS);
    next.range = range(FAULT_AT, RAW_SECONDS);
    let broken = faults::idle_opener();
    let (reached, is_reached) = mpsc::channel();
    let repair = thread::spawn(move || {
        is_reached.recv().unwrap();
        thread::sleep(SLOW);
        drop(broken);
    });
    let scene = Scene::begin(flight);
    let clips = vec![plain(1, 0.0, FAULT_AT), next];
    let player = play_with(gpu, montage(clips), UNTIL, |_, at| {
        if at >= FAULT_AT {
            // Второй раз слушать уже некому.
            let _ = reached.send(());
        }
    });
    let story = story_of(scene, player, harmed);
    repair.join().unwrap();
    story
}

fn a_job_nobody_takes(flight: &FlightRecorder, gpu: &Gpu) {
    let story = unattended(flight, gpu);
    let waited = named(&story, "decoding.wait_open").next();
    let waited = waited.expect("кадр ждал файла");
    let job = waited.causes().next().expect("чего он ждал, известно");
    let frame = named(&story, "playback.frame.prepare")
        .find(|entry| waited.subjects().any(|work| entry.is_about(work)));
    let explanation = story.explain(frame_of(frame.expect("кадр собирали")));
    // Своё время — у ожидания: сама работа началась поздно и прошла быстро.
    let guilty = assert_guilty(&explanation, "decoding.wait_open");
    assert_eq!(whole(guilty, "clip"), 7);
    let work = explanation.delays.iter();
    let work = work.clone().find(|delay| delay.entry.is_about(job));
    let work = work.expect("работа, которой ждали, среди причин");
    assert_eq!(work.entry.name(), "decoding.open_ahead");
    assert!(
        work.length_ns * 2 < SLOW.as_nanos() as u64,
        "сама работа коротка"
    );
}

struct Nothing;

impl Evidence for Nothing {
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }

    fn offers(&self, _: Period) -> Vec<Offer> {
        Vec::new()
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, _: &str, _: &mut dyn Write, _: &Cancel) -> io::Result<()> {
        Ok(())
    }
}

/// Те же неисправности, а пишут одни события. Кого задело, видно и так; почему — нет, и ответ говорит это сам.
fn without_timings(flight: &FlightRecorder, gpu: &Gpu) {
    let (forgotten, harmed_by_cache) = forgetful(flight, gpu);
    let waited = unattended(flight, gpu);
    let harmed_by_wait = harmed(&waited);
    for (story, harmed) in [(forgotten, harmed_by_cache), (waited, harmed_by_wait)] {
        assert_eq!(named(&story, "cache.looked").count(), 0);
        assert_eq!(named(&story, "decoding.wait_open").count(), 0);
        let explanation = story.explain(harmed[0]);
        assert!(!explanation.is_certain(), "{}", describe(&explanation));
        assert!(explanation.delays.is_empty());
        let blind: Vec<_> = explanation.blind.iter().map(|own| own.0).collect();
        for silent in [Subsystem::Cache, Subsystem::Decoding, Subsystem::Card] {
            assert!(blind.contains(&silent), "{silent:?}: {blind:?}");
        }
        // Отчёт с такими записями тоже предупреждает: причину по нему не утверждают.
        let settings = flight.settings();
        let draft = Draft::new(story, Vec::new(), Arc::new(Nothing), &settings.package).unwrap();
        let limits = draft.limits();
        let cause = limits
            .iter()
            .find(|own| own.conclusion == Conclusion::TheCause);
        let cause = cause.expect("отчёт обещает причину, которой в нём нет");
        assert!(!cause.lacking.contains(&PieceKind::Records));
    }
}
