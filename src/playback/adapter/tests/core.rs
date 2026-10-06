//! Настоящий production worker: без test-only load_prepared_media.
use super::super::core_install::*;
use super::*;
use media_core::{DemuxReadEvent, DemuxSeekResult, DemuxSeekability, Demuxer, TrackInfo};
use player_core::{
    MediaInstallVideoResourcePort, PlayerCommandSender, PlayerWorker, PlayerWorkerConfig,
    PreparedMedia,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use video_backend_api::*;

struct EmptyDemux;
impl Demuxer for EmptyDemux {
    fn tracks(&self) -> &[TrackInfo] {
        &[]
    }
    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs(4))
    }
    fn seekability(&self) -> DemuxSeekability {
        DemuxSeekability::Seekable
    }
    fn next_event(&mut self) -> anyhow::Result<DemuxReadEvent> {
        Ok(DemuxReadEvent::EndOfStream)
    }
    fn seek(&mut self, timestamp: Duration) -> anyhow::Result<DemuxSeekResult> {
        Ok(DemuxSeekResult {
            requested_position: timestamp.into(),
            actual_position: timestamp.into(),
            actual_track_timestamp: None,
        })
    }
}

#[test]
fn real_lifecycle_releases_playing_installed_owner_and_joins_worker_once() {
    use super::super::lifecycle::{CoreWorkerLifecycle, ReleasePoll};
    use player_core::{
        ExactMediaTransportAction, ExactMediaTransportOutcome, ExactMediaTransportRequest,
        InstalledMediaRelease, InstalledMediaReleaseOutcome, PlayerWorkerSendError,
        PlayerWorkerShutdownOutcome,
    };
    let worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let sender = worker.command_sender();
    let factory = CoreFactory {
        sender: sender.clone(),
        work: Rc::default(),
        commits: Rc::new(Cell::new(0)),
        drops: Rc::new(Cell::new(0)),
        readiness: Rc::new(Cell::new(ResourceReadiness::Ready)),
        fail_resources: Rc::new(Cell::new(false)),
    };
    let physical_owner = factory.work.clone();
    let mut host = PlaybackAdapter::new(factory, NonZeroUsize::MIN, Arc::new(Wake::default()));
    let capacity = host.physical_capacity();
    let plan = plan(&mut IdentitySequence::default());
    host.replace_plan(plan);
    let (snapshot, clip) = snapshot();
    let key = host.prepare_source(plan, snapshot, clip).unwrap();
    wait_for(
        || host.try_next_install(),
        |event| {
            matches!(
                event,
                HostEvent::Progress {
                    stage: InstallStage::ReadyToCommit,
                    ..
                }
            )
        },
    );
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    let source = match wait_for(
        || host.try_next_install(),
        |event| matches!(event, HostEvent::Installed { .. }),
    ) {
        HostEvent::Installed { source, .. } => source,
        _ => unreachable!(),
    };
    let play = ExactMediaTransportRequest {
        media_instance_id: source.media,
        action: ExactMediaTransportAction::SetPlaybackIntent {
            intent: PlaybackIntent::StartPlaying,
        },
    };
    let receipt = sender.exact_media_transport(play).unwrap();
    assert!(
        matches!(receipt.wait_for_outcome().unwrap(), ExactMediaTransportOutcome::Applied { media_instance_id } if media_instance_id == source.media)
    );
    let mut lifecycle = CoreWorkerLifecycle::new(worker);
    let release = InstalledMediaRelease {
        request_id: key.request,
        media_instance_id: source.media,
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    let released = loop {
        let outcome = lifecycle.poll_release(release);
        if outcome != ReleasePoll::Pending {
            break outcome;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    };
    assert_eq!(
        released,
        ReleasePoll::Outcome(InstalledMediaReleaseOutcome::Applied {
            media_instance_id: source.media
        })
    );
    assert_eq!(lifecycle.poll_release(release), released); // receipt consumed once
    let other = InstalledMediaRelease {
        request_id: MediaInstallRequestId::new_unique(),
        ..release
    };
    assert!(matches!(
        lifecycle.poll_release(other),
        ReleasePoll::IdentityMismatch { .. }
    ));
    // Проверяем фактическое отсутствие installed owner, а не только release receipt.
    let receipt = sender.exact_media_transport(play).unwrap();
    assert!(matches!(
        receipt.wait_for_outcome().unwrap(),
        ExactMediaTransportOutcome::StaleInstance {
            current_media_instance_id: None,
            ..
        }
    ));
    // Drop logical host ДО join не должен освободить живой worker slot.
    drop(host);
    assert_eq!(capacity.occupied(), 1);
    loop {
        match lifecycle.poll_shutdown() {
            PlayerWorkerShutdownOutcome::Completed { .. }
            | PlayerWorkerShutdownOutcome::AlreadyCompleted => break,
            PlayerWorkerShutdownOutcome::TimedOut { .. } => {}
            unexpected => panic!("unexpected physical shutdown: {unexpected:?}"),
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(
        lifecycle.poll_shutdown(),
        PlayerWorkerShutdownOutcome::AlreadyCompleted
    );
    assert_eq!(capacity.occupied(), 1);
    physical_owner.borrow_mut().clear(); // join уже доказан выше
    assert_eq!(capacity.occupied(), 0);
    assert!(matches!(
        sender.exact_media_transport(play),
        Err(PlayerWorkerSendError::Disconnected)
    ));
}
struct NoVideoPort;
impl DetachedVideoBackendResourcePort for NoVideoPort {
    type RequestId = MediaInstallRequestId;
    fn request_detached_backend(
        &mut self,
        request: DetachedVideoBackendRequest<Self::RequestId>,
    ) -> Result<DetachedVideoBackendReply<Self::RequestId>, DetachedVideoBackendPortError> {
        Ok(DetachedVideoBackendReply::unavailable(
            *request.request_id(),
            DetachedVideoBackendResourceError::Unavailable {
                reason: "no video resource".into(),
            },
        ))
    }
    fn publish_candidate_status(
        &mut self,
        _: DetachedVideoBackendCandidateStatus<Self::RequestId>,
    ) -> Result<(), DetachedVideoBackendPortError> {
        Ok(())
    }
    fn cancel_candidate(
        &mut self,
        _: Self::RequestId,
        _: DetachedVideoBackendCandidateCancellationCause,
    ) -> Result<(), DetachedVideoBackendPortError> {
        Ok(())
    }
}
struct EmptyExecutor;
impl PlaybackExecutor for EmptyExecutor {
    type Frame = u8;
    fn set_wake_hook(&mut self, _: WakeHook) {}
    fn try_submit(&mut self, _: CommandEnvelope) -> SubmitOutcome {
        SubmitOutcome::Absent
    }
    fn try_next_event(&mut self) -> PollEvent<u8> {
        PollEvent::Idle
    }
}
struct Resources {
    commits: Rc<Cell<usize>>,
    drops: Rc<Cell<usize>>,
    readiness: Rc<Cell<ResourceReadiness>>,
    fail_resources: Rc<Cell<bool>>,
}
impl Drop for Resources {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
impl CandidateResourceOwner<EmptyExecutor> for Resources {
    fn try_prepare_commit(
        &mut self,
        _: MediaInstallRequestId,
    ) -> Result<ResourceReadiness, InstallError> {
        if self.fail_resources.get() {
            Err(InstallError::AbsentResource)
        } else {
            Ok(self.readiness.get())
        }
    }
    fn commit(self: Box<Self>, _: SourceIdentity) -> EmptyExecutor {
        self.commits.set(self.commits.get() + 1);
        EmptyExecutor
    }
}
struct CoreFactory {
    sender: PlayerCommandSender,
    work: Rc<std::cell::RefCell<Vec<PhysicalWorkPermit>>>,
    commits: Rc<Cell<usize>>,
    drops: Rc<Cell<usize>>,
    readiness: Rc<Cell<ResourceReadiness>>,
    fail_resources: Rc<Cell<bool>>,
}
struct PreparedOnce {
    prepared: Option<CorePreparedSource<EmptyExecutor>>,
    cancelled: Option<MediaInstallCancellationCause>,
}
impl SourcePreparation<EmptyExecutor> for PreparedOnce {
    fn try_prepare(&mut self) -> PreparationPoll<EmptyExecutor> {
        if let Some(cause) = self.cancelled.take() {
            return PreparationPoll::Cancelled(cause);
        }
        self.prepared
            .take()
            .map_or(PreparationPoll::Pending, |prepared| {
                PreparationPoll::Prepared(Box::new(prepared))
            })
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) {
        self.prepared.take();
        self.cancelled = Some(cause);
    }
}
impl SourceFactory for CoreFactory {
    type Executor = EmptyExecutor;
    fn prepare(
        &mut self,
        request: SourceRequest,
        work: PhysicalWorkPermit,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<EmptyExecutor>>, InstallError> {
        self.work.borrow_mut().push(work);
        Ok(Box::new(PreparedOnce {
            prepared: Some(CorePreparedSource {
                request: request.install,
                sender: self.sender.clone(),
                media: PreparedMedia::from_external_label(
                    "S11 controlled demux",
                    Box::new(EmptyDemux),
                ),
                initial_intent: PlaybackIntent::StartPaused,
                initial_intent_revision: PlaybackIntentRevision::INITIAL,
                video_port: MediaInstallVideoResourcePort::any_playable(NoVideoPort),
                resources: Box::new(Resources {
                    commits: self.commits.clone(),
                    drops: self.drops.clone(),
                    readiness: self.readiness.clone(),
                    fail_resources: self.fail_resources.clone(),
                }),
            }),
            cancelled: None,
        }))
    }
}
fn wait_for<E: PlaybackExecutor>(
    mut poll: impl FnMut() -> HostEvent<E>,
    expected: impl Fn(&HostEvent<E>) -> bool,
) -> HostEvent<E> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let event = poll();
        if expected(&event) {
            return event;
        }
        assert!(
            !matches!(event, HostEvent::Failed { .. } | HostEvent::Error { .. }),
            "unexpected install error"
        );
        assert!(Instant::now() < deadline, "worker receipt timeout");
        std::thread::yield_now();
    }
}
#[test]
fn real_staged_worker_requires_both_resource_ready_and_explicit_authorization() {
    let mut worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let commits = Rc::new(Cell::new(0));
    let drops = Rc::new(Cell::new(0));
    let readiness = Rc::new(Cell::new(ResourceReadiness::Pending));
    let factory = CoreFactory {
        sender: worker.command_sender(),
        work: Rc::default(),
        commits: commits.clone(),
        drops: drops.clone(),
        readiness: readiness.clone(),
        fail_resources: Rc::new(Cell::new(false)),
    };
    let mut host = PlaybackAdapter::new(factory, NonZeroUsize::MIN, Arc::new(Wake::default()));
    let plan = plan(&mut IdentitySequence::default());
    host.replace_plan(plan);
    let (snapshot, clip) = snapshot();
    let key = host.prepare_source(plan, snapshot, clip).unwrap();
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Progress {
            stage: InstallStage::AwaitingReady,
            ..
        }
    ));
    // Worker может успеть подготовиться, но app half пока не даёт readiness.
    for _ in 0..20 {
        assert!(matches!(host.try_next_install(), HostEvent::Idle));
    }
    assert_eq!(host.authorize_install(key), ControlResult::NotReady);
    assert_eq!(commits.get(), 0);
    assert!(host.current_source().is_none());
    readiness.set(ResourceReadiness::Ready);
    wait_for(
        || host.try_next_install(),
        |event| {
            matches!(
                event,
                HostEvent::Progress {
                    stage: InstallStage::ReadyToCommit,
                    ..
                }
            )
        },
    );
    assert!(host.current_source().is_none());
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    assert_eq!(
        host.authorize_install(key),
        ControlResult::AlreadyAuthorized
    );
    let event = wait_for(
        || host.try_next_install(),
        |event| matches!(event, HostEvent::Installed { .. }),
    );
    let source = match event {
        HostEvent::Installed { source, .. } => source,
        _ => unreachable!(),
    };
    assert_eq!(host.current_source(), Some(source));
    assert_eq!(commits.get(), 1);
    assert_eq!(drops.get(), 1);
    for _ in 0..4 {
        assert!(matches!(host.try_next_install(), HostEvent::Idle));
    }
    worker.shutdown().unwrap();
}
#[test]
fn real_worker_cancellation_drops_detached_app_resources_without_promotion() {
    let mut worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let commits = Rc::new(Cell::new(0));
    let drops = Rc::new(Cell::new(0));
    let factory = CoreFactory {
        sender: worker.command_sender(),
        work: Rc::default(),
        commits: commits.clone(),
        drops: drops.clone(),
        readiness: Rc::new(Cell::new(ResourceReadiness::Ready)),
        fail_resources: Rc::new(Cell::new(false)),
    };
    let mut host = PlaybackAdapter::new(factory, NonZeroUsize::MIN, Arc::new(Wake::default()));
    let plan = plan(&mut IdentitySequence::default());
    host.replace_plan(plan);
    let (snapshot, clip) = snapshot();
    let key = host.prepare_source(plan, snapshot, clip).unwrap();
    host.try_next_install();
    wait_for(
        || host.try_next_install(),
        |event| {
            matches!(
                event,
                HostEvent::Progress {
                    stage: InstallStage::ReadyToCommit,
                    ..
                }
            )
        },
    );
    host.cancel_install(key, MediaInstallCancellationCause::UserCancelled);
    wait_for(
        || host.try_next_install(),
        |event| matches!(event, HostEvent::Cancelled { .. }),
    );
    assert_eq!(commits.get(), 0);
    assert_eq!(drops.get(), 1);
    assert!(host.current_source().is_none());
    worker.shutdown().unwrap();
}

#[test]
fn real_resource_preflight_failure_waits_for_owner_cancel_and_never_promotes() {
    let mut worker = PlayerWorker::spawn(PlayerWorkerConfig::default()).unwrap();
    let commits = Rc::new(Cell::new(0));
    let drops = Rc::new(Cell::new(0));
    let factory = CoreFactory {
        sender: worker.command_sender(),
        work: Rc::default(),
        commits: commits.clone(),
        drops: drops.clone(),
        readiness: Rc::new(Cell::new(ResourceReadiness::Ready)),
        fail_resources: Rc::new(Cell::new(true)),
    };
    let mut host = PlaybackAdapter::new(factory, NonZeroUsize::MIN, Arc::new(Wake::default()));
    let plan = plan(&mut IdentitySequence::default());
    host.replace_plan(plan);
    let (snapshot, clip) = snapshot();
    host.prepare_source(plan, snapshot, clip).unwrap();
    host.try_next_install();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if matches!(
            host.try_next_install(),
            HostEvent::Failed {
                error: InstallError::AbsentResource,
                ..
            }
        ) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(host.candidate_count(), 0);
    assert_eq!(commits.get(), 0);
    assert_eq!(drops.get(), 1);
    assert!(host.current_source().is_none());
    worker.shutdown().unwrap();
}
