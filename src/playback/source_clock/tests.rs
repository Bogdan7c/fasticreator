use super::*;
use crate::{
    model::{
        project::Speed,
        time::{TimeRange, mapping::ProjectTime},
    },
    playback::clock::{ClockError, ClockState},
};
use std::sync::atomic::{AtomicU64, Ordering};
#[derive(Clone)]
struct ControlledTime(Arc<AtomicU64>);
impl MonotonicTime for ControlledTime {
    fn now(&self) -> Result<Duration, ClockError> {
        Ok(Duration::from_nanos(self.0.load(Ordering::SeqCst)))
    }
}
fn seconds(value: i64) -> Time {
    Time::from_ticks(value * TICKS_PER_SECOND)
}
fn mapping(start: i64, trim: i64, speed: f32) -> ClipTimeMapping {
    ClipTimeMapping::new(
        TimeRange::new(seconds(start), seconds(100)).unwrap(),
        SourceTime::new(seconds(trim)),
        Speed::from_multiplier(speed).unwrap(),
    )
}
#[test]
fn two_engine_sessions_follow_shared_clock_without_position_commands() {
    let time = ControlledTime(Arc::new(AtomicU64::new(0)));
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(seconds(100), time.clone()).unwrap(),
    ));
    clock
        .lock()
        .unwrap()
        .seek(ProjectTime::new(seconds(5)))
        .unwrap();
    clock.lock().unwrap().play().unwrap();
    let first = Arc::new(SourceClockBridge::new(clock.clone(), mapping(1, 10, 1.0)));
    let second = Arc::new(SourceClockBridge::new(clock.clone(), mapping(2, 20, 2.0)));
    let mut sessions = [
        player_core::PlayerSession::with_presentation_clock(
            player_core::PresentationClockMode::External(first.clone()),
        ),
        player_core::PlayerSession::with_presentation_clock(
            player_core::PresentationClockMode::External(second.clone()),
        ),
    ];
    let now = Instant::now();
    for elapsed in [0, 7, 100, 777, 1000] {
        time.0.store(elapsed * 1_000_000, Ordering::SeqCst);
        let _result = sessions[0].tick(player_core::PlayerTickContext::with_config(
            now,
            player_core::PlayerTickConfig::default(),
        ));
    }
    let _result = sessions[1].tick(player_core::PlayerTickContext::with_config(
        now + Duration::from_secs(900),
        player_core::PlayerTickConfig::default(),
    ));
    assert_eq!(
        sessions[0].snapshot().current_position,
        Duration::from_secs(15)
    );
    assert_eq!(
        sessions[1].snapshot().current_position,
        Duration::from_secs(28)
    );
    assert_eq!(
        first.deadline(now, Duration::from_secs(16)).unwrap(),
        SourcePresentationDeadline::After(Duration::from_secs(1))
    );
    assert_eq!(
        second.deadline(now, Duration::from_secs(30)).unwrap(),
        SourcePresentationDeadline::After(Duration::from_secs(1))
    );
    assert_eq!(
        second
            .position_after_wall_delay(now, Duration::from_secs(1))
            .unwrap(),
        Duration::from_secs(30)
    );
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap().position,
        ProjectTime::new(seconds(6))
    );
    clock.lock().unwrap().begin_buffering().unwrap();
    time.0.store(80_000_000_000, Ordering::SeqCst);
    assert_eq!(
        second.position_at(now).unwrap().source_position,
        Duration::from_secs(28)
    );
    assert_eq!(
        second.deadline(now, Duration::from_secs(30)).unwrap(),
        SourcePresentationDeadline::Frozen
    );
    assert_eq!(
        second
            .position_after_wall_delay(now, Duration::MAX)
            .unwrap(),
        Duration::from_secs(28)
    );
    clock.lock().unwrap().end_buffering().unwrap();
    time.0.store(81_000_000_000, Ordering::SeqCst);
    assert_eq!(
        second.position_at(now).unwrap().source_position,
        Duration::from_secs(30)
    );
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap().state,
        ClockState::Playing
    );
}
#[test]
fn bridge_reports_negative_overflow_and_lock_failure_without_changing_transport() {
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(seconds(100), ControlledTime(Arc::new(AtomicU64::new(0)))).unwrap(),
    ));
    let bridge = SourceClockBridge::new(clock.clone(), mapping(2, 0, 1.0));
    assert_eq!(
        bridge.position_at(Instant::now()).unwrap_err().kind,
        PlayerErrorKind::PresentationClockUnavailable
    );
    assert!(bridge.deadline(Instant::now(), Duration::MAX).is_err());
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap().position,
        ProjectTime::new(Time::ZERO)
    );
    let poison = clock.clone();
    assert!(
        std::thread::spawn(move || {
            let _guard = poison.lock().unwrap();
            panic!("intentional lock poison");
        })
        .join()
        .is_err()
    );
    assert!(bridge.position_at(Instant::now()).is_err());
}
#[test]
fn projections_clamp_at_eof_without_ending_transport_or_rounding_early() {
    let time = ControlledTime(Arc::new(AtomicU64::new(0)));
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(seconds(100), time.clone()).unwrap(),
    ));
    clock.lock().unwrap().play().unwrap();
    let bridge = SourceClockBridge::new(clock.clone(), mapping(0, 0, 2.0));
    assert_eq!(
        bridge
            .position_after_wall_delay(Instant::now(), Duration::MAX)
            .unwrap(),
        Duration::from_secs(200)
    );
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap().state,
        ClockState::Playing
    );
    assert!(
        matches!(bridge.deadline(Instant::now(), Duration::from_nanos(1)).unwrap(), SourcePresentationDeadline::After(delay) if delay > Duration::ZERO)
    );
    assert_eq!(
        bridge
            .deadline(Instant::now(), Duration::from_secs(200))
            .unwrap(),
        SourcePresentationDeadline::OutsideClockRange
    );
    time.0.store(100_000_000_000, Ordering::SeqCst);
    assert_eq!(
        bridge.position_at(Instant::now()).unwrap().state,
        PresentationClockState::Frozen
    );
}

#[test]
fn bridge_follows_consumed_audio_and_freezes_through_underrun() {
    use crate::playback::audio::{
        AudioFormat, ChannelLayout, CommonAudioOutput, OutputTransport, fake::FakeAudioOutput,
    };
    let time = ControlledTime(Arc::new(AtomicU64::new(0)));
    let mut owner = ProjectClock::new(seconds(100), time.clone()).unwrap();
    let format = AudioFormat {
        sample_rate: std::num::NonZeroU32::new(48_000).unwrap(),
        layout: ChannelLayout::Stereo,
    };
    let epoch = owner.use_audio(format).unwrap();
    let mut output = FakeAudioOutput::new(format, 100_000);
    output.start_epoch(epoch, format).unwrap();
    owner.play().unwrap();
    output.set_transport(OutputTransport::Playing).unwrap();
    let clock = Arc::new(Mutex::new(owner));
    let bridge = SourceClockBridge::new(clock.clone(), mapping(0, 10, 2.0));
    let now = Instant::now();
    time.0.store(60_000_000_000, Ordering::SeqCst);
    assert_eq!(
        bridge.position_at(now).unwrap().source_position,
        Duration::from_secs(10)
    );
    assert_eq!(
        bridge
            .position_after_wall_delay(now, Duration::from_secs(60))
            .unwrap(),
        Duration::from_secs(10)
    );
    assert_eq!(
        bridge.deadline(now, Duration::from_secs(12)).unwrap(),
        SourcePresentationDeadline::Frozen
    );
    output.consume_output(48_000).unwrap();
    clock.lock().unwrap().poll_audio(&mut output).unwrap();
    assert_eq!(
        bridge.position_at(now).unwrap().source_position,
        Duration::from_secs(12)
    );
    output.underrun().unwrap();
    clock.lock().unwrap().poll_audio(&mut output).unwrap();
    assert_eq!(
        bridge.position_at(now).unwrap().state,
        PresentationClockState::Frozen
    );
    time.0.store(120_000_000_000, Ordering::SeqCst);
    output.resume().unwrap();
    clock.lock().unwrap().poll_audio(&mut output).unwrap();
    output.consume_output(48_000).unwrap();
    clock.lock().unwrap().poll_audio(&mut output).unwrap();
    assert_eq!(
        bridge.position_at(now).unwrap().source_position,
        Duration::from_secs(14)
    );
}

/// Чтения worker-а — чистая проекция: они не двигают last_observed и не фиксируют Ended.
/// Доказательство: после чтения «в будущем» владелец ещё может опросить более раннее время.
#[test]
fn worker_reads_do_not_mutate_project_clock_state() {
    let time = ControlledTime(Arc::new(AtomicU64::new(0)));
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(seconds(100), time.clone()).unwrap(),
    ));
    clock.lock().unwrap().play().unwrap();
    let bridge = SourceClockBridge::new(clock.clone(), mapping(0, 0, 1.0));
    // Время ушло за конец проекта: проекция Ended, но владелец ничего не фиксировал.
    time.0.store(200_000_000_000, Ordering::SeqCst);
    assert_eq!(
        bridge.position_at(Instant::now()).unwrap().state,
        PresentationClockState::Frozen
    );
    bridge
        .position_after_wall_delay(Instant::now(), Duration::from_secs(1))
        .unwrap();
    bridge
        .deadline(Instant::now(), Duration::from_secs(1))
        .unwrap();
    // Прежние чтения записали бы last_observed=200s, и owner получил бы MonotonicRegression.
    time.0.store(50_000_000_000, Ordering::SeqCst);
    assert_eq!(
        clock.lock().unwrap().snapshot().unwrap(),
        crate::playback::clock::ClockSnapshot {
            position: ProjectTime::new(seconds(50)),
            state: ClockState::Playing,
        }
    );
}

/// Source-цель вне области mapping и позиция часов до окна клипа — не авария часов.
#[test]
fn deadline_for_out_of_domain_targets_is_not_a_clock_fault() {
    let clock = Arc::new(Mutex::new(
        ProjectClock::new(seconds(100), ControlledTime(Arc::new(AtomicU64::new(0)))).unwrap(),
    ));
    // Позиция часов 0 < старта клипа 2s: source отрицательный (preroll), цель в будущем.
    let before_clip = SourceClockBridge::new(clock.clone(), mapping(2, 0, 1.0));
    assert_eq!(
        before_clip
            .deadline(Instant::now(), Duration::from_secs(3))
            .unwrap(),
        SourcePresentationDeadline::Frozen
    );
    // Обратная проекция цели переполняет i64: вне диапазона, а не PresentationClockUnavailable.
    let slow = SourceClockBridge::new(clock, mapping(0, 0, 0.01));
    assert_eq!(
        slow.deadline(Instant::now(), Duration::from_secs(10_000_000_000))
            .unwrap(),
        SourcePresentationDeadline::OutsideClockRange
    );
}
