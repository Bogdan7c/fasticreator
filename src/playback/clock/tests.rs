use super::*;
use crate::model::{
    project::Speed,
    time::{
        TimeRange,
        mapping::{ClipTimeMapping, SourceTime},
    },
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
struct ControlledTime(Rc<Cell<Result<Duration, ClockError>>>);
impl ControlledTime {
    fn new() -> Self {
        Self(Rc::new(Cell::new(Ok(Duration::ZERO))))
    }
    fn set(&self, time: Duration) {
        self.0.set(Ok(time));
    }
}
impl MonotonicTime for ControlledTime {
    fn now(&self) -> Result<Duration, ClockError> {
        self.0.get()
    }
}
fn seconds(value: i64) -> Time {
    Time::from_ticks(value * TICKS_PER_SECOND)
}
fn position(value: i64) -> ProjectTime {
    ProjectTime::new(seconds(value))
}
fn setup() -> (ProjectClock<ControlledTime>, ControlledTime) {
    let source = ControlledTime::new();
    (
        ProjectClock::new(seconds(100), source.clone()).unwrap(),
        source,
    )
}

#[test]
fn transport_seek_buffering_and_eof_work_through_owner() {
    let (mut clock, source) = setup();
    clock.play().unwrap();
    source.set(Duration::from_secs(3));
    assert_eq!(clock.pause().unwrap().position, position(3));
    source.set(Duration::from_secs(50));
    assert_eq!(clock.snapshot().unwrap().position, position(3));
    clock.play().unwrap();
    source.set(Duration::from_secs(52));
    assert_eq!(clock.begin_buffering().unwrap().position, position(5));
    source.set(Duration::from_secs(90));
    clock.play().unwrap();
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Buffering);
    clock.end_buffering().unwrap();
    source.set(Duration::from_secs(92));
    assert_eq!(clock.snapshot().unwrap().position, position(7));
    clock.seek(position(80)).unwrap();
    source.set(Duration::from_secs(94));
    assert_eq!(clock.snapshot().unwrap().position, position(82));
    clock.begin_buffering().unwrap();
    clock.seek(position(20)).unwrap();
    source.set(Duration::from_secs(200));
    assert_eq!(clock.snapshot().unwrap().position, position(20));
    clock.pause().unwrap();
    clock.end_buffering().unwrap();
    assert_eq!(clock.snapshot().unwrap().state, ClockState::Paused);
    clock.play().unwrap();
    source.set(Duration::from_secs(400));
    assert_eq!(
        clock.snapshot().unwrap(),
        ClockSnapshot {
            position: position(100),
            state: ClockState::Ended
        }
    );
    assert_eq!(clock.play().unwrap().state, ClockState::Ended);
    assert_eq!(clock.seek(position(10)).unwrap().state, ClockState::Paused);
}

#[test]
fn polling_and_repeated_play_do_not_lose_fractional_ticks() {
    let (mut frequent, source) = setup();
    let (mut delayed, delayed_source) = setup();
    frequent.play().unwrap();
    delayed.play().unwrap();
    for nanos in 1..=1000 {
        source.set(Duration::from_nanos(nanos));
        frequent.snapshot().unwrap();
        frequent.play().unwrap();
    }
    delayed_source.set(Duration::from_nanos(1000));
    assert_eq!(frequent.snapshot().unwrap(), delayed.snapshot().unwrap());
    assert_eq!(frequent.snapshot().unwrap().position.time().ticks(), 35);
    source.set(Duration::from_secs(70));
    delayed_source.set(Duration::from_secs(70));
    assert_eq!(frequent.snapshot().unwrap(), delayed.snapshot().unwrap());
    assert_eq!(delayed.snapshot().unwrap().position, position(70));
}

#[test]
fn empty_range_and_invalid_commands_are_explicit_and_atomic() {
    let source = ControlledTime::new();
    assert!(matches!(
        ProjectClock::new(seconds(-1), source.clone()),
        Err(ClockError::NegativeDuration)
    ));
    let mut empty = ProjectClock::new(Time::ZERO, source).unwrap();
    assert_eq!(empty.play().unwrap().state, ClockState::Ended);
    assert_eq!(empty.seek(position(1)), Err(ClockError::PositionOutOfRange));
    assert_eq!(empty.seek(position(0)).unwrap().state, ClockState::Ended);
    assert_eq!(
        empty.presentation_deadline(position(0)).unwrap(),
        PresentationDeadline::OutsideProject
    );
    let (mut clock, source) = setup();
    clock.play().unwrap();
    source.set(Duration::from_secs(2));
    let before = clock.snapshot().unwrap();
    assert_eq!(
        clock.seek(position(-1)),
        Err(ClockError::PositionOutOfRange)
    );
    assert_eq!(
        clock.seek(position(101)),
        Err(ClockError::PositionOutOfRange)
    );
    assert_eq!(clock.snapshot().unwrap(), before);
    source.set(Duration::from_secs(3));
    assert_eq!(clock.snapshot().unwrap().position, position(3));
}

#[test]
fn source_errors_and_regression_preserve_transport() {
    let absent = ControlledTime::new();
    absent.0.set(Err(ClockError::TimeSourceUnavailable));
    assert!(matches!(
        ProjectClock::new(seconds(1), absent),
        Err(ClockError::TimeSourceUnavailable)
    ));
    let (mut clock, source) = setup();
    clock.play().unwrap();
    source.set(Duration::from_secs(2));
    let before = clock.snapshot().unwrap();
    source.0.set(Err(ClockError::TimeSourceUnavailable));
    assert_eq!(clock.pause(), Err(ClockError::TimeSourceUnavailable));
    source.set(Duration::from_secs(1));
    assert_eq!(
        clock.seek(position(10)),
        Err(ClockError::MonotonicRegression)
    );
    source.set(Duration::from_secs(2));
    assert_eq!(clock.snapshot().unwrap(), before);
    source.set(Duration::from_secs(4));
    assert_eq!(clock.snapshot().unwrap().position, position(4));
}

#[test]
fn huge_elapsed_and_maximum_project_duration_reach_eof_without_overflow() {
    let source = ControlledTime::new();
    let mut clock = ProjectClock::new(Time::from_ticks(i64::MAX), source.clone()).unwrap();
    clock.play().unwrap();
    assert!(matches!(
        clock
            .presentation_deadline(ProjectTime::new(Time::from_ticks(i64::MAX - 1)))
            .unwrap(),
        PresentationDeadline::After(_)
    ));
    source.set(Duration::MAX);
    assert_eq!(
        clock.snapshot().unwrap(),
        ClockSnapshot {
            position: ProjectTime::new(Time::from_ticks(i64::MAX)),
            state: ClockState::Ended
        }
    );
}

#[test]
fn deadlines_describe_presentation_without_mutating_seek_or_transport() {
    let (mut clock, source) = setup();
    assert_eq!(
        clock.presentation_deadline(position(2)).unwrap(),
        PresentationDeadline::Frozen
    );
    clock.play().unwrap();
    source.set(Duration::from_nanos(1));
    assert_eq!(
        clock.presentation_deadline(position(2)).unwrap(),
        PresentationDeadline::After(Duration::from_nanos(1_999_999_999))
    );
    source.set(Duration::from_secs(3));
    assert_eq!(
        clock.presentation_deadline(position(2)).unwrap(),
        PresentationDeadline::Due
    );
    assert_eq!(
        clock.presentation_deadline(position(3)).unwrap(),
        PresentationDeadline::Due
    );
    assert_eq!(
        clock.presentation_deadline(position(100)).unwrap(),
        PresentationDeadline::OutsideProject
    );
    clock.begin_buffering().unwrap();
    assert_eq!(
        clock.presentation_deadline(position(4)).unwrap(),
        PresentationDeadline::Frozen
    );
    assert_eq!(clock.snapshot().unwrap().position, position(3));
}

#[test]
fn two_source_consumers_follow_one_snapshot_without_changing_clock() {
    let (mut clock, source) = setup();
    let first = ClipTimeMapping::new(
        TimeRange::new(seconds(1), seconds(90)).unwrap(),
        SourceTime::new(seconds(10)),
        Speed::NORMAL,
    );
    let second = ClipTimeMapping::new(
        TimeRange::new(seconds(2), seconds(90)).unwrap(),
        SourceTime::new(seconds(20)),
        Speed::from_multiplier(2.0).unwrap(),
    );
    clock.play().unwrap();
    source.set(Duration::from_secs(5));
    let snapshot = clock.snapshot().unwrap();
    // Два управляемых потребителя получают одну позицию независимо от числа worker polls.
    let mut presented = Vec::new();
    for mapping in [first, second] {
        presented.push(mapping.source_at(snapshot.position).unwrap());
    }
    for _ in 0..100 {
        assert_eq!(first.source_at(snapshot.position).unwrap(), presented[0]);
    }
    assert_eq!(
        presented,
        vec![SourceTime::new(seconds(14)), SourceTime::new(seconds(26))]
    );
    assert_eq!(clock.snapshot().unwrap(), snapshot);
    source.set(Duration::from_secs(7));
    let next = clock.snapshot().unwrap();
    assert_eq!(
        first.source_at(next.position).unwrap(),
        SourceTime::new(seconds(16))
    );
    assert_eq!(
        second.source_at(next.position).unwrap(),
        SourceTime::new(seconds(30))
    );
}

#[test]
fn system_source_provides_non_decreasing_monotonic_samples() {
    let source = SystemMonotonicTime::default();
    let first = source.now().unwrap();
    assert!(source.now().unwrap() >= first);
}

#[test]
fn redundant_buffering_completion_observes_current_position_and_eof() {
    let (mut clock, source) = setup();
    clock.play().unwrap();
    source.set(Duration::from_secs(3));
    assert_eq!(clock.end_buffering().unwrap().position, position(3));
    source.set(Duration::from_secs(200));
    assert_eq!(clock.end_buffering().unwrap().state, ClockState::Ended);
}

#[test]
fn seek_after_eof_is_independent_of_prior_polling() {
    let (mut polled, first) = setup();
    let (mut delayed, second) = setup();
    polled.play().unwrap();
    delayed.play().unwrap();
    first.set(Duration::from_secs(200));
    second.set(Duration::from_secs(200));
    assert_eq!(polled.snapshot().unwrap().state, ClockState::Ended);
    assert_eq!(
        polled.seek(position(10)).unwrap(),
        delayed.seek(position(10)).unwrap()
    );
    assert_eq!(delayed.snapshot().unwrap().state, ClockState::Paused);
}
