//! Часы устройства: перевод на часы процессора называет погрешность, а неизвестное остаётся неизвестным.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, open_recorder, records};
use std::time::Duration;
use trace::{
    ClockId, ClockSample, DeviceClock, DeviceClockSpec, FrameId, Label, Level, Moment, Phase,
    Recorder, Snapshot, Stamp, Subsystem,
};

static CARD: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.card_clock");
static PASS: Label = Label::new(Subsystem::Card, Level::FrameSnapshot, "test.pass");

const SECOND: i64 = 1_000_000_000;
/// Сколько было на часах карты, когда журнал запустился.
const CARD_AHEAD: i64 = 500 * SECOND;
const SAMPLE_ERROR: Duration = Duration::from_micros(2);

fn card_clock(recorder: &Recorder, samples_kept: usize) -> DeviceClock {
    let spec = DeviceClockSpec {
        name: &CARD,
        drift_parts_per_million: 100,
        samples_kept: records(samples_kept),
    };
    recorder.device_clock(spec).unwrap()
}

fn sample(card: i64, processor: i64) -> ClockSample {
    ClockSample {
        device_nanoseconds: card,
        processor: Moment::from_nanoseconds(processor),
        error: SAMPLE_ERROR,
    }
}

/// Проход карты с известным временем и то, что о нём знает снимок.
fn pass_at(recorder: &Recorder, clock: &DeviceClock, card: i64) -> (Snapshot, Stamp) {
    let writer = recorder.writer(&WORKER).unwrap();
    let begin = clock.id().stamp(card);
    let end = clock.id().stamp(card + 4_000_000);
    writer
        .event(&PASS)
        .about(FrameId::new(1))
        .span(begin, end)
        .unwrap();
    let snapshot = recorder.last(Duration::from_secs(1));
    let times: Vec<(Phase, Stamp)> = snapshot
        .records()
        .map(|record| (record.phase, record.at))
        .collect();
    assert_eq!(times, [(Phase::Begin, begin), (Phase::End, end)]);
    (snapshot, begin)
}

#[test]
fn time_of_an_uncompared_clock_stays_unknown() {
    let recorder = open_recorder(1, 8);
    let clock = card_clock(&recorder, 8);
    let (snapshot, begin) = pass_at(&recorder, &clock, CARD_AHEAD);
    assert_eq!(begin.clock, ClockId::Device(clock.id()));
    assert_eq!(snapshot.on_processor(begin), None);
    // Время самой записи при этом известно: по нему она и попала в окно.
    let written = snapshot.records().next().unwrap().written;
    let own = snapshot.on_processor(written.into()).unwrap();
    assert_eq!((own.moment, own.error), (written, Duration::ZERO));
}

#[test]
fn between_comparisons_the_real_rate_of_the_clock_is_used() {
    let recorder = open_recorder(1, 8);
    let mut clock = card_clock(&recorder, 8);
    // Карта спешит на пятьдесят микросекунд в секунду.
    clock.compare(sample(CARD_AHEAD, 0)).unwrap();
    clock
        .compare(sample(CARD_AHEAD + SECOND + 50_000, SECOND))
        .unwrap();
    let (snapshot, begin) = pass_at(&recorder, &clock, CARD_AHEAD + SECOND / 2 + 25_000);
    let known = snapshot.on_processor(begin).unwrap();
    assert_eq!(known.moment, Moment::from_nanoseconds(SECOND / 2));
    // Из ста миллионных пятьдесят уже ушли на средний ход: внутри время могло отойти от него ещё на
    // пятьдесят, и за полсекунды до ближней сверки это двадцать пять микросекунд.
    assert_eq!(known.error, SAMPLE_ERROR + Duration::from_nanos(25_008));
}

#[test]
fn far_from_comparisons_the_doubt_grows_and_covers_the_real_drift() {
    let recorder = open_recorder(1, 8);
    let mut clock = card_clock(&recorder, 8);
    clock.compare(sample(CARD_AHEAD, 0)).unwrap();
    for (distance, side) in [(2 * SECOND, 1), (20 * SECOND, 1), (3 * SECOND, -1)] {
        // Настоящие часы карты спешат на 80 миллионных: в пределах заявленного.
        let real = Moment::from_nanoseconds(side * distance);
        let card = CARD_AHEAD + side * (distance + distance / 1_000_000 * 80);
        let stamp = clock.id().stamp(card);
        let known = recorder.clock_book().on_processor(stamp).unwrap();
        let missed = (known.moment.nanoseconds() - real.nanoseconds()).unsigned_abs();
        assert!(missed > 0);
        assert!(
            u128::from(missed) <= known.error.as_nanos(),
            "{missed} мимо, {known:?}"
        );
        assert!(known.error >= SAMPLE_ERROR + Duration::from_nanos(distance as u64 / 10_000));
    }
}

#[test]
fn a_restarted_clock_is_refused_and_old_times_keep_their_meaning() {
    let recorder = open_recorder(1, 8);
    let mut clock = card_clock(&recorder, 8);
    clock.compare(sample(CARD_AHEAD, 0)).unwrap();
    clock.compare(sample(CARD_AHEAD + SECOND, SECOND)).unwrap();
    let old = clock.id().stamp(CARD_AHEAD + SECOND / 2);
    let before = recorder.clock_book().on_processor(old).unwrap();

    // Драйвер перезапустился: счётчик начал с нуля.
    let restarted = sample(1000, 2 * SECOND);
    let jump = clock.compare(restarted).unwrap_err();
    assert_eq!(jump.rejected, restarted);
    assert_eq!(recorder.clock_book().on_processor(old), Some(before));

    let mut fresh = card_clock(&recorder, 8);
    assert_ne!(fresh.id(), clock.id());
    fresh.compare(restarted).unwrap();
    let book = recorder.clock_book();
    let new = book.on_processor(fresh.id().stamp(1000)).unwrap();
    assert_eq!(new.moment, Moment::from_nanoseconds(2 * SECOND));
    assert_eq!(book.on_processor(old), Some(before));
}

#[test]
fn only_the_latest_comparisons_are_kept() {
    let recorder = open_recorder(1, 8);
    let mut clock = card_clock(&recorder, 4);
    for second in 0..50 {
        let time = second * SECOND;
        clock.compare(sample(CARD_AHEAD + time, time)).unwrap();
    }
    // Повтор той же сверки ничего не вытесняет.
    clock
        .compare(sample(CARD_AHEAD + 49 * SECOND, 49 * SECOND))
        .unwrap();
    let book = recorder.clock_book();
    let history = book.history(clock.id()).unwrap();
    let kept: Vec<i64> = history
        .samples
        .iter()
        .map(|sample| sample.processor.nanoseconds())
        .collect();
    assert_eq!(kept, [46, 47, 48, 49].map(|second| second * SECOND));
    // Старое время переводится и дальше, только грубее.
    let old = book.on_processor(clock.id().stamp(CARD_AHEAD)).unwrap();
    assert_eq!(old.moment, Moment::from_nanoseconds(0));
    // Часы, отстающие на сто миллионных, прошли 46 секунд за 46 / 0,9999 настоящих.
    assert_eq!(old.error, SAMPLE_ERROR + Duration::from_nanos(4_600_461));
}

/// Ход часов карты по отрезкам: сколько прошло у процессора и на сколько миллионных карта при этом спешит.
type Rate = Vec<(i64, i64)>;

fn card_at(rate: &Rate, processor: i64) -> i64 {
    let mut left = processor;
    let mut card = CARD_AHEAD;
    for (length, ahead) in rate {
        let passed = left.min(*length);
        card += passed + passed / 1_000_000 * ahead;
        left -= passed;
    }
    card
}

#[test]
fn a_changing_rate_never_leaves_the_named_error() {
    let mut rates: Vec<Rate> = Vec::new();
    for switch in (1..8).map(|eighth| SECOND / 8 * eighth) {
        for ahead in [100, -100] {
            rates.push(vec![(switch, ahead), (SECOND - switch, -ahead)]);
            rates.push(vec![(switch, ahead), (SECOND - switch, 0)]);
        }
    }
    rates.push(vec![
        (SECOND / 4, 100),
        (SECOND / 2, -100),
        (SECOND / 4, 100),
    ]);
    let mut closest_call = 0.0_f64;
    for rate in &rates {
        // Сверки и сами неточны, каждая в свою сторону.
        for [first, second] in [[0, 0], [2000, -2000], [-2000, 2000], [2000, 2000]] {
            let recorder = open_recorder(1, 8);
            let mut clock = card_clock(&recorder, 8);
            clock.compare(sample(card_at(rate, 0), first)).unwrap();
            let end = card_at(rate, SECOND);
            clock.compare(sample(end, SECOND + second)).unwrap();
            let book = recorder.clock_book();
            for real in (0..=64).map(|part| SECOND / 64 * part) {
                // Отрезки кратны миллиону наносекунд, поэтому время карты здесь целое и точное.
                let real = real / 1_000_000 * 1_000_000;
                let stamp = clock.id().stamp(card_at(rate, real));
                let known = book.on_processor(stamp).unwrap();
                let missed = (known.moment.nanoseconds() - real).unsigned_abs();
                let error = known.error.as_nanos() as f64;
                assert!(
                    missed as f64 <= error,
                    "{rate:?}, {real}: {missed} мимо, {known:?}"
                );
                if missed > 1000 {
                    closest_call = closest_call.max(missed as f64 / error);
                }
            }
        }
    }
    // Погрешность — достижимая граница, а не число с запасом, за которым не видно порядка событий.
    assert!(closest_call > 0.9, "{closest_call}");
}
