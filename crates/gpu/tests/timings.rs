//! Замеры видеокарты: сколько бы читателей ни было, каждый видит всё своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Toil, WAIT, open};
use gpu::*;
use std::{
    num::NonZeroUsize,
    sync::Arc,
    time::{Duration, Instant},
};

/// Работа, которой хватает, чтобы заметить её по часам.
const ROUNDS: u32 = 16_000;

/// Отправляет один подписанный проход в фоновую полосу и ждёт его.
fn run(gpu: &Gpu, toil: &Toil, label: &str) -> Submission {
    let mut work = gpu.computation().unwrap();
    let span = work.begin_span(label);
    toil.record(ROUNDS, |pass| work.dispatch(pass));
    work.end_span(span);
    let submission = work.submit().unwrap();
    gpu.wait(submission, WAIT).unwrap();
    submission
}

fn labels(news: &TimingNews) -> Vec<&str> {
    let spans = news.timings.iter().flat_map(|timing| &timing.spans);
    spans.map(|span| span.label.as_str()).collect()
}

/// Два читателя и встроенный третий получают одно и то же, кто бы ни пришёл первым.
#[test]
fn every_reader_sees_the_same_timings() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let first = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    let second = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    gpu.set_profiling(true);
    let sent = ["раз", "два"].map(|label| run(&gpu, &toil, label));

    let own = first.take();
    assert_eq!(labels(&own), ["раз", "два"]);
    assert_eq!(
        own.timings
            .iter()
            .map(|timing| timing.submission)
            .collect::<Vec<_>>(),
        sent
    );
    assert!(first.take().timings.is_empty(), "забранное не повторяется");
    let other = second.take();
    let built_in = gpu.take_timings();
    assert_eq!((own.timings.len(), built_in.len()), (2, 2));
    for (own, other) in own.timings.iter().zip(&other.timings) {
        assert!(Arc::ptr_eq(own, other), "замер один на всех");
    }
    assert_eq!(built_in, own.timings);

    // Уход одного читателя замеров у другого не отнимает.
    drop(first);
    gpu.set_profiling(false);
    run(&gpu, &toil, "три");
    assert_eq!(labels(&second.take()), ["три"]);
    // А когда никто не просит, видеокарта не меряет: новому читателю прошлое не достаётся.
    drop(second);
    run(&gpu, &toil, "четыре");
    let late = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    gpu.wait_idle(WAIT).unwrap();
    assert!(late.take().timings.is_empty());
    assert!(gpu.take_timings().is_empty());
}

/// На паузе новое не меряется, но начатое до неё приходит: так плеер узнаёт цену последних кадров.
#[test]
fn a_paused_reader_still_gets_what_it_had_asked_for() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    let mut work = gpu.computation().unwrap();
    let span = work.begin_span("до паузы");
    toil.record(ROUNDS, |pass| work.dispatch(pass));
    work.end_span(span);
    feed.pause();
    work.submit().unwrap();
    run(&gpu, &toil, "на паузе");
    assert_eq!(labels(&feed.take()), ["до паузы"]);
    feed.resume();
    run(&gpu, &toil, "после паузы");
    assert_eq!(labels(&feed.take()), ["после паузы"]);
}

/// Забытая подписка не копит без предела, а потерянное считает. Соседу её забывчивость не мешает.
#[test]
fn what_did_not_fit_is_counted() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let short = gpu.watch_timings(NonZeroUsize::new(2).unwrap());
    let long = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    for label in ["1", "2", "3", "4", "5"] {
        run(&gpu, &toil, label);
    }
    let news = short.take();
    assert_eq!((labels(&news), news.lost), (vec!["4", "5"], 3));
    assert_eq!(short.take().lost, 0, "о потере говорят один раз");
    let news = long.take();
    assert_eq!((news.timings.len(), news.lost), (5, 0));

    // Проходы сверх набора отметок тоже не пропадают молча, как и начатый, но не законченный.
    let mut work = gpu.computation().unwrap();
    for _ in 0..300 {
        let span = work.begin_span("много");
        work.end_span(span);
    }
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    let mut work = gpu.computation().unwrap();
    let whole = work.begin_span("закончен");
    work.end_span(whole);
    let _forgotten = work.begin_span("брошен");
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    let news = long.take();
    let [many, dropped] = &news.timings[..] else {
        panic!("две отправки: {news:?}");
    };
    assert_eq!(many.spans.len() + many.unmeasured as usize, 300);
    assert!(many.unmeasured > 0);
    assert_eq!((dropped.spans.len(), dropped.unmeasured), (1, 1));
}

/// Проход внутри прохода: его время входит в занятость один раз.
#[test]
fn a_span_inside_a_span_is_not_counted_twice() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    let mut work = gpu.computation().unwrap();
    let whole = work.begin_span("целое");
    for _ in 0..2 {
        let part = work.begin_span("часть");
        toil.record(ROUNDS, |pass| work.dispatch(pass));
        work.end_span(part);
    }
    work.end_span(whole);
    gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    let news = feed.take();
    let timing = &news.timings[0];
    let [whole, parts @ ..] = &timing.spans[..] else {
        panic!("проходов нет: {timing:?}");
    };
    assert_eq!(parts.len(), 2);
    let milliseconds = |time: Duration| time.as_secs_f64() * 1e3;
    let sum: f64 = timing.spans.iter().map(|span| span.milliseconds).sum();
    assert!((milliseconds(timing.busy()) - whole.milliseconds).abs() < 1e-3);
    assert!(
        sum > whole.milliseconds * 1.5,
        "части внутри целого: {timing:?}"
    );
}

/// Кто просил только кадр, не заставляет мерить звук, и наоборот. Подписку на всё это не касается.
#[test]
fn a_reader_of_one_lane_leaves_the_others_alone() {
    let gpu = open();
    let toil = Toil::new(&gpu);
    let send = |mut work: Computation, label: &str| {
        let span = work.begin_span(label);
        toil.record(ROUNDS, |pass| work.dispatch(pass));
        work.end_span(span);
        gpu.wait(work.submit().unwrap(), WAIT).unwrap();
    };
    let both = |labels: [&str; 2]| {
        send(gpu.computation().unwrap(), labels[0]);
        send(gpu.sound_computation().unwrap(), labels[1]);
        gpu.tidy_sound();
    };
    let slow = gpu.watch_lanes(&[Lane::Background], TimingFeed::USUAL_DEPTH);
    both(["фон 1", "звук 1"]);
    let sound = gpu.watch_lanes(&[Lane::Sound], TimingFeed::USUAL_DEPTH);
    both(["фон 2", "звук 2"]);
    let whole = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    both(["фон 3", "звук 3"]);
    slow.pause();
    both(["фон 4", "звук 4"]);
    assert_eq!(labels(&slow.take()), ["фон 1", "фон 2", "фон 3"]);
    assert_eq!(labels(&sound.take()), ["звук 2", "звук 3", "звук 4"]);
    let told = whole.take();
    assert_eq!(labels(&told), ["фон 3", "звук 3", "фон 4", "звук 4"]);
}

/// Две полосы работают одновременно, и по общим часам это видно. Их время не складывается.
#[test]
fn lanes_that_overlap_share_their_time() {
    let gpu = open();
    let toils = [(); 2].map(|()| Toil::new(&gpu));
    let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    const LONG: u32 = 1_600_000;
    let before = Instant::now();
    let mut background = gpu.computation().unwrap();
    let span = background.begin_span("фон");
    toils[0].record(LONG, |pass| background.dispatch(pass));
    background.end_span(span);
    let mut picture = gpu.recorder().unwrap();
    let span = picture.begin_span("кадр");
    toils[1].record(LONG, |pass| picture.dispatch(pass));
    picture.end_span(span);
    let sent = [background.submit().unwrap(), picture.submit().unwrap()];
    gpu.wait_idle(WAIT).unwrap();
    let after = Instant::now();

    let mut timings = feed.take().timings;
    timings.sort_by_key(|timing| timing.lane() == Lane::Picture);
    assert_eq!(
        timings
            .iter()
            .map(|timing| timing.submission)
            .collect::<Vec<_>>(),
        sent
    );
    assert_eq!(
        sent.map(|submission| (submission.lane(), submission.number())),
        [(Lane::Background, 1), (Lane::Picture, 1)]
    );
    let moments: Option<Vec<_>> = timings
        .iter()
        .map(|timing| timing.moments(&timing.spans[0]))
        .collect();
    let Some(moments) = moments else {
        // Драйвер часов не сводит: тогда и сравнение полос обязано быть неизвестным, а не нулём.
        assert_eq!(busy_together(timings.iter().map(Arc::as_ref)), None);
        return;
    };
    for (timing, span) in timings.iter().zip(&moments) {
        assert!((before..=after).contains(&timing.sent));
        // Работа не начинается раньше отправки и не кончается позже, чем её дождались.
        assert!(span.begin.at + span.begin.uncertainty >= timing.sent);
        assert!(span.end.at <= after + span.end.uncertainty);
        assert!(span.begin.at < span.end.at);
        assert!(span.end.uncertainty < Duration::from_millis(20), "{span:?}");
    }
    let together = busy_together(timings.iter().map(Arc::as_ref)).unwrap();
    let apart: Duration = timings.iter().map(|timing| timing.busy()).sum();
    let longest = timings.iter().map(|timing| timing.busy()).max().unwrap();
    assert!(together >= longest);
    let [one, other] = &moments[..] else {
        panic!("полос две");
    };
    let start = one.begin.at.max(other.begin.at);
    let common = one
        .end
        .at
        .min(other.end.at)
        .saturating_duration_since(start);
    // Общее время взято по часам процессора, а сумма — по тактам: разойтись они вправе на погрешность сверок.
    let doubts = moments
        .iter()
        .map(|span| span.begin.uncertainty + span.end.uncertainty);
    let mistake = Duration::from_micros(100) + doubts.sum::<Duration>();
    assert!((apart - common).abs_diff(together) < mistake, "{moments:?}");
    // На видеокарте с одной очередью полосы идут по очереди: там общего времени нет.
    if gpu.lane_seat(Lane::Background).queue == QueueShare::Own {
        assert!(
            common > longest / 4,
            "полосы мешают друг другу: {moments:?}"
        );
    }
}
