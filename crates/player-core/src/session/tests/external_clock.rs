use super::test_support::*;
use super::*;
use crate::render_lease_bridge::{RenderLeaseBridge, RenderLeaseBridgeClient};
use crate::{
    ExternalPresentationClock, PlaybackRate, PresentationClockMode, PresentationClockPosition,
    PresentationClockState, SourcePresentationDeadline,
};
use std::sync::atomic::AtomicBool;

#[derive(Clone)]
struct ControlledClock {
    project: Arc<Mutex<PresentationClockPosition>>,
    trim: Duration,
    speed: u32,
    fail: Arc<AtomicBool>,
}
impl ControlledClock {
    fn sample(&self) -> PlayerResult<PresentationClockPosition> {
        if self.fail.load(Ordering::Relaxed) {
            return Err(PlayerError::new(
                PlayerErrorKind::PresentationClockUnavailable,
                "controlled clock failure",
            ));
        }
        let project = *self.project.lock().unwrap();
        Ok(PresentationClockPosition {
            source_position: self.trim + project.source_position * self.speed,
            state: project.state,
        })
    }
}
impl ExternalPresentationClock for ControlledClock {
    fn position_at(&self, _: Instant) -> PlayerResult<PresentationClockPosition> {
        self.sample()
    }
    fn position_after_wall_delay(&self, _: Instant, delay: Duration) -> PlayerResult<Duration> {
        let sample = self.sample()?;
        Ok(if sample.state == PresentationClockState::Frozen {
            sample.source_position
        } else {
            sample.source_position + delay * self.speed
        })
    }
    fn deadline(&self, _: Instant, target: Duration) -> PlayerResult<SourcePresentationDeadline> {
        let sample = self.sample()?;
        Ok(if target <= sample.source_position {
            SourcePresentationDeadline::Due
        } else if sample.state == PresentationClockState::Frozen {
            SourcePresentationDeadline::Frozen
        } else {
            SourcePresentationDeadline::After((target - sample.source_position) / self.speed)
        })
    }
}
// Observer получает настоящий lease. GPU image/import проверяются в отдельных этапах.
struct ObserverProvider;
impl crate::decoder_boundary::PresentFrameResourceProvider for ObserverProvider {
    fn resource_lookup(
        &self,
        _: video_core::FrameResourceHandle,
    ) -> crate::decoder_boundary::PresentFrameResourceProviderLookup {
        crate::decoder_boundary::PresentFrameResourceProviderLookup::Missing {
            resource_pool_lock_wait: Duration::ZERO,
        }
    }
    fn release_frame(&self, _: video_core::FrameResourceHandle) {}
}
struct ControlledWorker {
    session: PlayerSession,
    decoder: SharedFakeVideoDecoderThread,
    bridge: RenderLeaseBridge,
    observer: RenderLeaseBridgeClient,
    seeks: Arc<Mutex<Vec<Duration>>>,
}
impl ControlledWorker {
    fn new(clock: ControlledClock, frames: &[Duration]) -> Self {
        let mut session = PlayerSession::with_presentation_clock(PresentationClockMode::External(
            Arc::new(clock),
        ));
        let track = fake_track(1, TrackKind::Video);
        let seeks = Arc::new(Mutex::new(Vec::new()));
        let mut demuxer = FakeDemuxer::new(
            vec![track.clone()],
            Some(Duration::from_secs(30)),
            seeks.clone(),
        );
        let mut decoder = SharedFakeVideoDecoderThread::new();
        decoder.present_resource_provider =
            Some(PresentFrameResourceProviderHandle::new(ObserverProvider));
        for (index, &pts) in frames.iter().enumerate() {
            demuxer.push_packet(fake_video_packet(track.id, pts));
            decoder.decode_next_packet_as_frame(pts, index as u64 + 1);
        }
        session
            .pipeline
            .install_opened_media(Box::new(demuxer), None, None, vec![track.clone()]);
        session
            .select_default_video_track(&[track], "test video track")
            .unwrap();
        session.pipeline.set_video_decoder_thread(decoder.clone());
        session.set_snapshot_duration(Some(Duration::from_secs(30)));
        session.set_playback_state(PlaybackState::Playing);
        let (bridge, observer) = RenderLeaseBridge::new();
        Self {
            session,
            decoder,
            bridge,
            observer,
            seeks,
        }
    }
    fn tick(&mut self, now: Instant) -> Option<(Duration, u64)> {
        let _result = self.session.tick(PlayerTickContext::with_config(
            now,
            seek_regression_tick_config(),
        ));
        self.bridge.publish_latest_present_frame(&mut self.session);
        self.observer.try_acquire_present_frame().map(|lease| {
            (
                lease.decoded_frame().pts,
                lease.decoded_frame().resource_handle.0,
            )
        })
    }
}
#[test]
fn two_controllable_workers_deliver_frames_at_shared_time_without_seek_flood() {
    let shared = Arc::new(Mutex::new(PresentationClockPosition {
        source_position: Duration::ZERO,
        state: PresentationClockState::Advancing,
    }));
    let clock = |trim, speed| ControlledClock {
        project: shared.clone(),
        trim,
        speed,
        fail: Arc::new(AtomicBool::new(false)),
    };
    let mut first = ControlledWorker::new(
        clock(Duration::from_secs(1), 1),
        &[
            Duration::from_secs(1),
            Duration::from_millis(1040),
            Duration::from_millis(1080),
            Duration::from_millis(1120),
        ],
    );
    let mut second = ControlledWorker::new(
        clock(Duration::from_secs(2), 2),
        &[
            Duration::from_secs(2),
            Duration::from_millis(2080),
            Duration::from_millis(2160),
            Duration::from_millis(2240),
        ],
    );
    let now = Instant::now();
    let mut first_observed = Vec::new();
    let mut second_observed = Vec::new();
    for elapsed in [0, 40, 80] {
        shared.lock().unwrap().source_position = Duration::from_millis(elapsed);
        for _ in 0..4 {
            if let Some(frame) = first.tick(now)
                && first_observed.last() != Some(&frame)
            {
                first_observed.push(frame);
            }
        }
        // Cadence второго worker-а и его monotonic context намеренно отличаются.
        for _ in 0..2 {
            if let Some(frame) = second.tick(now + Duration::from_secs(99))
                && second_observed.last() != Some(&frame)
            {
                second_observed.push(frame);
            }
        }
    }
    assert_eq!(
        first_observed.iter().map(|f| f.0).collect::<Vec<_>>(),
        vec![
            Duration::from_secs(1),
            Duration::from_millis(1040),
            Duration::from_millis(1080)
        ]
    );
    assert_eq!(
        second_observed.iter().map(|f| f.0).collect::<Vec<_>>(),
        vec![
            Duration::from_secs(2),
            Duration::from_millis(2080),
            Duration::from_millis(2160)
        ]
    );
    shared.lock().unwrap().state = PresentationClockState::Frozen;
    assert_eq!(
        first.tick(now + Duration::from_secs(999)),
        first_observed.last().copied()
    );
    assert_eq!(
        second.tick(now + Duration::from_secs(999)),
        second_observed.last().copied()
    );
    assert_eq!(
        second
            .session
            .wall_delay_until_media_deadline(now, Duration::from_millis(2240)),
        None
    );
    assert!(first.seeks.lock().unwrap().is_empty());
    assert!(second.seeks.lock().unwrap().is_empty());
    assert_eq!(first.decoder.sent_packets().len(), 4);
    assert_eq!(second.decoder.sent_packets().len(), 4);
    assert_eq!(*first.decoder.flush_count.lock().unwrap(), 0);
    assert!(!first.session.pipeline.has_audio_clock());
    assert!(
        first
            .session
            .pipeline
            .monotonic_media_position(now)
            .is_none()
    );
}
#[test]
fn unavailable_and_failed_external_clock_never_fall_back_to_internal_time() {
    let mut absent =
        PlayerSession::with_presentation_clock(PresentationClockMode::ExternalUnavailable);
    let _result = absent.tick(PlayerTickContext::with_config(
        Instant::now(),
        PlayerTickConfig::default(),
    ));
    assert_eq!(
        absent.snapshot().last_error.as_ref().unwrap().kind,
        PlayerErrorKind::PresentationClockUnavailable
    );
    assert_eq!(
        absent
            .worker_wakeup_plan(
                Instant::now(),
                &PlayerTickConfig::default(),
                Duration::from_millis(2),
                Duration::from_millis(100)
            )
            .delay,
        None
    );

    let shared = Arc::new(Mutex::new(PresentationClockPosition {
        source_position: Duration::ZERO,
        state: PresentationClockState::Advancing,
    }));
    let fail = Arc::new(AtomicBool::new(false));
    let clock = ControlledClock {
        project: shared,
        trim: Duration::from_secs(1),
        speed: 1,
        fail: fail.clone(),
    };
    let mut worker = ControlledWorker::new(clock, &[Duration::from_secs(1)]);
    worker.tick(Instant::now());
    assert!(worker.tick(Instant::now()).is_some());
    fail.store(true, Ordering::Relaxed);
    assert_eq!(
        worker
            .session
            .wall_delay_until_media_deadline(Instant::now(), Duration::from_secs(3)),
        None
    );
    worker.tick(Instant::now());
    assert_eq!(
        worker
            .session
            .snapshot()
            .last_error
            .as_ref()
            .unwrap()
            .message,
        "controlled clock failure"
    );
    assert_eq!(
        worker.session.snapshot().current_position,
        Duration::from_secs(1)
    );
    assert!(worker.seeks.lock().unwrap().is_empty());
}
#[test]
fn external_mode_does_not_construct_or_start_local_audio_master() {
    let (factory, handle) = ScriptedAudioOutputFactory::success(100.0, None);
    let mut session = PlayerSession::with_audio_factories_and_presentation_clock(
        crate::audio_boundary::missing_audio_decoder_factory(),
        factory,
        PresentationClockMode::ExternalUnavailable,
    );
    session.init_audio_pipeline(&[fake_track(2, TrackKind::Audio)]);
    assert!(!session.pipeline.has_selected_audio_track());
    assert!(
        session
            .ensure_audio_output_for_decoded_spec(AudioOutputSpec::new(
                48_000,
                audio_core::AudioChannelLayout::stereo()
            ))
            .is_err()
    );
    assert!(session.play_audio_output_with_resume_event().is_none());
    assert_eq!(handle.create_count(), 0);
    assert!(!session.pipeline.has_audio_clock());
    assert_eq!(
        session.recreate_active_audio_output().unwrap(),
        crate::PlayerRuntimeAcceptedChange::Unchanged
    );
    assert!(session.take_events().is_empty());
}
#[test]
fn late_video_is_skipped_and_frozen_future_frame_does_not_spin() {
    let shared = Arc::new(Mutex::new(PresentationClockPosition {
        source_position: Duration::from_secs(1),
        state: PresentationClockState::Advancing,
    }));
    let clock = ControlledClock {
        project: shared.clone(),
        trim: Duration::ZERO,
        speed: 1,
        fail: Arc::new(AtomicBool::new(false)),
    };
    let mut worker = ControlledWorker::new(
        clock,
        &[
            Duration::from_millis(100),
            Duration::from_millis(200),
            Duration::from_secs(1),
            Duration::from_millis(1040),
        ],
    );
    let now = Instant::now();
    for _ in 0..8 {
        worker.tick(now);
    }
    assert_eq!(
        worker
            .observer
            .try_acquire_present_frame()
            .unwrap()
            .decoded_frame()
            .pts,
        Duration::from_secs(1)
    );
    shared.lock().unwrap().state = PresentationClockState::Frozen;
    let plan = worker.session.worker_wakeup_plan(
        now,
        &seek_regression_tick_config(),
        Duration::from_millis(2),
        Duration::from_millis(100),
    );
    assert_ne!(plan.delay, Some(Duration::ZERO), "{plan:?}");
    assert_eq!(
        worker.tick(now + Duration::from_secs(999)).unwrap().0,
        Duration::from_secs(1)
    );
    assert!(worker.seeks.lock().unwrap().is_empty());
}

#[test]
fn external_rate_command_cannot_create_competing_clock_or_change_mapping() {
    let mut session =
        PlayerSession::with_presentation_clock(PresentationClockMode::ExternalUnavailable);
    session.set_playback_state(PlaybackState::Playing);
    let generation = session.pipeline.seek_generation();
    assert_eq!(
        session
            .dispatch_command(PlayerCommand::SetPlaybackRate(PlaybackRate::MAX))
            .unwrap(),
        crate::PlayerCommandOutcome::Rejected(
            crate::PlayerCommandReject::PlaybackRateOwnedByExternalClock
        )
    );
    assert_eq!(session.snapshot().playback_rate, PlaybackRate::NORMAL);
    assert_eq!(session.pipeline.seek_generation(), generation);
    assert!(
        session
            .pipeline
            .monotonic_media_position(Instant::now())
            .is_none()
    );
}

#[test]
fn external_mode_rejects_direct_position_publication_without_touching_snapshot_or_anchor() {
    let mut session =
        PlayerSession::with_presentation_clock(PresentationClockMode::ExternalUnavailable);
    session.set_playback_state(PlaybackState::Playing);
    let position_before = session.snapshot().current_position;
    let rejected = crate::PlayerCommandOutcome::Rejected(
        crate::PlayerCommandReject::PositionOwnedByExternalClock,
    );

    assert_eq!(
        session.update_current_position(Duration::from_secs(7)),
        rejected
    );
    assert_eq!(session.advance_position(Duration::from_secs(1)), rejected);

    assert_eq!(session.snapshot().current_position, position_before);
    assert!(
        session
            .pipeline
            .monotonic_media_position(Instant::now())
            .is_none(),
        "внешняя позиция не должна создавать конкурирующий monotonic anchor"
    );
}

#[test]
fn standalone_mode_still_accepts_position_updates() {
    let mut session = PlayerSession::new();
    assert_eq!(
        session.update_current_position(Duration::from_secs(3)),
        crate::PlayerCommandOutcome::Applied
    );
    assert_eq!(session.snapshot().current_position, Duration::from_secs(3));
}
