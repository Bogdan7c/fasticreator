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
        .records
        .iter()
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
    let own = snapshot
        .on_processor(snapshot.records[0].written.into())
        .unwrap();
    assert_eq!(
        (own.moment, own.error),
        (snapshot.records[0].written, Duration::ZERO)
    );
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
    // До ближайшей сверки полсекунды: к её погрешности прибавлен возможный уход хода.
    assert_eq!(known.error, SAMPLE_ERROR + Duration::from_nanos(50_003));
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
    assert_eq!(old.error, SAMPLE_ERROR + Duration::from_micros(4600));
}
