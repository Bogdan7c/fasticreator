//! Полный host -> resource bridge -> frame consumer при разрыве control receipt.
use super::*;
use crate::playback::{
    protocol::stream::EventAcceptance,
    time::{FrameTimestamp, SourceTime},
};
use crate::{
    editor::DocumentRevision,
    model::{
        fixtures::{Fixture, FixtureId},
        time::Time,
    },
};
use player_core::MediaInstanceId;
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU64,
    rc::Rc,
};

#[derive(Clone, Copy)]
enum Race {
    ControlDisconnected,
    TerminalWrittenDuringControl,
    AcceptedWithoutTerminal,
    /// Authorization отвергнута до commit; terminal Failed записан вместе с control outcome.
    RejectedTerminalDuringControl,
    /// Нарушение контракта donor: Rejected без terminal record.
    RejectedWithoutTerminal,
}
struct Owner {
    request: MediaInstallRequestId,
    race: Race,
    authorized: bool,
    control_drained: bool,
    terminal_drained: bool,
}
impl Owner {
    fn completion(&self) -> MediaInstallCompletion {
        if matches!(self.race, Race::RejectedTerminalDuringControl) {
            return MediaInstallCompletion::Failed {
                request_id: self.request,
                failure: player_core::MediaInstallFailure::new(
                    player_core::MediaInstallFailureStage::OpenTransition,
                    player_core::PlayerError::new(
                        player_core::PlayerErrorKind::RuntimeError,
                        "authorization rejected before commit",
                    ),
                ),
            };
        }
        MediaInstallCompletion::Installed {
            request_id: self.request,
            media_instance_id: MediaInstanceId::from_non_zero(NonZeroU64::new(88).unwrap()),
            applied_intent_revision: PlaybackIntentRevision::INITIAL,
            applied_intent: PlaybackIntent::StartPaused,
        }
    }
}
impl InstallOwner for Owner {
    fn request(&self) -> MediaInstallRequestId {
        self.request
    }
    fn take_phase(&mut self) -> Option<MediaInstallPhase> {
        Some(MediaInstallPhase::ReadyToCommit {
            request_id: self.request,
        })
    }
    fn take_completion(&mut self) -> Option<MediaInstallCompletion> {
        if !self.authorized
            || self.terminal_drained
            || matches!(
                self.race,
                Race::AcceptedWithoutTerminal | Race::RejectedWithoutTerminal
            )
        {
            return None;
        }
        if matches!(
            self.race,
            Race::TerminalWrittenDuringControl | Race::RejectedTerminalDuringControl
        ) && !self.control_drained
        {
            return None;
        }
        self.terminal_drained = true;
        Some(self.completion())
    }
    fn take_control(&mut self) -> ControlPoll {
        if !self.authorized || self.control_drained {
            return ControlPoll::Absent;
        }
        self.control_drained = true;
        match self.race {
            Race::ControlDisconnected => ControlPoll::Failed(InstallError::Disconnected),
            Race::RejectedTerminalDuringControl | Race::RejectedWithoutTerminal => {
                ControlPoll::Outcome(MediaInstallControlOutcome::AuthorizationRejectedBeforeCommit)
            }
            _ => ControlPoll::Outcome(MediaInstallControlOutcome::AuthorizationAccepted),
        }
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        self.authorized = true;
        Ok(())
    }
    fn cancel(&mut self, _: MediaInstallCancellationCause) -> Result<(), InstallError> {
        Ok(())
    }
}
struct RecordingExecutor(Option<PlaybackEvent<u8>>);
impl PlaybackExecutor for RecordingExecutor {
    type Frame = u8;
    fn set_wake_hook(&mut self, _: WakeHook) {}
    fn try_submit(&mut self, _: CommandEnvelope) -> SubmitOutcome {
        SubmitOutcome::Absent
    }
    fn try_next_event(&mut self) -> PollEvent<u8> {
        self.0.take().map_or(PollEvent::Idle, PollEvent::Event)
    }
}
struct Resources {
    commits: Rc<Cell<usize>>,
    valid: Rc<Cell<bool>>,
}
impl CandidateResourceOwner<RecordingExecutor> for Resources {
    fn try_prepare_commit(
        &mut self,
        _: MediaInstallRequestId,
    ) -> Result<ResourceReadiness, InstallError> {
        if self.valid.get() {
            Ok(ResourceReadiness::Ready)
        } else {
            Err(InstallError::AbsentResource)
        }
    }
    fn commit(self: Box<Self>, source: SourceIdentity) -> RecordingExecutor {
        self.commits.set(self.commits.get() + 1);
        RecordingExecutor(Some(PlaybackEvent {
            identity: StreamIdentity {
                source,
                seek: SeekEpoch::Initial,
            },
            body: EventBody::Frame(StreamFrame {
                sequence: IdentitySequence::<FrameSequence>::default()
                    .issue()
                    .unwrap(),
                timestamp: FrameTimestamp::Known(SourceTime::new(Time::from_ticks(42))),
                coverage: None,
                payload: 42,
            }),
        }))
    }
}
struct ControlledFactory {
    race: Race,
    commits: Rc<Cell<usize>>,
    valid: Rc<Cell<bool>>,
}
struct Preparation(RefCell<Option<Prepared>>);
struct Prepared {
    request: MediaInstallRequestId,
    race: Race,
    commits: Rc<Cell<usize>>,
    valid: Rc<Cell<bool>>,
}
impl SourceFactory for ControlledFactory {
    type Executor = RecordingExecutor;
    fn prepare(
        &mut self,
        request: SourceRequest,
        _: PhysicalWorkPermit,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<RecordingExecutor>>, InstallError> {
        Ok(Box::new(Preparation(RefCell::new(Some(Prepared {
            request: request.install,
            race: self.race,
            commits: self.commits.clone(),
            valid: self.valid.clone(),
        })))))
    }
}
impl SourcePreparation<RecordingExecutor> for Preparation {
    fn try_prepare(&mut self) -> PreparationPoll<RecordingExecutor> {
        self.0
            .borrow_mut()
            .take()
            .map_or(PreparationPoll::Pending, |prepared| {
                PreparationPoll::Prepared(Box::new(prepared))
            })
    }
    fn cancel(&mut self, _: MediaInstallCancellationCause) {
        self.0.borrow_mut().take();
    }
}
impl PreparedSource<RecordingExecutor> for Prepared {
    fn assemble(
        self: Box<Self>,
    ) -> Result<Box<dyn StagedInstall<RecordingExecutor>>, InstallError> {
        Ok(Box::new(CoreStagedInstall::new(
            Box::new(Owner {
                request: self.request,
                race: self.race,
                authorized: false,
                control_drained: false,
                terminal_drained: false,
            }),
            Box::new(Resources {
                commits: self.commits.clone(),
                valid: self.valid.clone(),
            }),
        )))
    }
}
struct NoWake;
impl PlaybackWake for NoWake {
    fn wake(&self) {}
}
/// Host, ключ candidate, счётчик commit и флаг валидности resource generation.
type RaceSetup = (
    PlaybackAdapter<ControlledFactory>,
    InstallKey,
    Rc<Cell<usize>>,
    Rc<Cell<bool>>,
);
fn setup(race: Race) -> RaceSetup {
    let commits = Rc::new(Cell::new(0));
    let valid = Rc::new(Cell::new(true));
    let mut host = PlaybackAdapter::new(
        ControlledFactory {
            race,
            commits: commits.clone(),
            valid: valid.clone(),
        },
        NonZeroUsize::MIN,
        Arc::new(NoWake),
    );
    let plan = PlanIdentity {
        document: IdentitySequence::<DocumentIdentity>::default()
            .issue()
            .unwrap(),
        revision: DocumentRevision::INITIAL,
        generation: IdentitySequence::<PlanGeneration>::default()
            .issue()
            .unwrap(),
    };
    let snapshot =
        Arc::new(PlaybackPlan::snapshot(&Fixture::load(FixtureId::Demo).into_project()).unwrap());
    let clip = snapshot
        .visual()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .next()
        .unwrap()
        .id();
    host.replace_plan(plan);
    let key = host.prepare_source(plan, snapshot, clip).unwrap();
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Progress {
            stage: InstallStage::AwaitingReady,
            ..
        }
    ));
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Progress {
            stage: InstallStage::ReadyToCommit,
            ..
        }
    ));
    (host, key, commits, valid)
}
#[test]
fn control_disconnect_cannot_hide_written_installed_or_usable_frame() {
    let (mut host, key, commits, _) = setup(Race::ControlDisconnected);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Error {
            error: InstallError::Disconnected,
            ..
        }
    ));
    assert_eq!(commits.get(), 0);
    assert_eq!(host.candidate_count(), 1);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Installed { .. }
    ));
    assert_eq!(commits.get(), 1);
    let presented = match host.try_next_source_event() {
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::Frame(frame),
            ..
        })) => frame.payload,
        _ => panic!("installed frame must reach consumer"),
    };
    assert_eq!(presented, 42);
}
#[test]
fn accepted_authorization_rechecks_terminal_written_between_receipt_polls() {
    let (mut host, key, commits, _) = setup(Race::TerminalWrittenDuringControl);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Installed { .. }
    ));
    assert_eq!(commits.get(), 1);
}
#[test]
fn accepted_authorization_without_terminal_is_fatal_and_retains_candidate() {
    let (mut host, key, commits, _) = setup(Race::AcceptedWithoutTerminal);
    host.authorize_install(key);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Error {
            error: InstallError::Protocol(_),
            ..
        }
    ));
    assert_eq!(commits.get(), 0);
    assert_eq!(host.candidate_count(), 1);
    assert!(host.current_source().is_none());
}
#[test]
fn resource_generation_invalidation_between_ready_and_authorize_blocks_commit() {
    let (mut host, key, commits, valid) = setup(Race::TerminalWrittenDuringControl);
    valid.set(false);
    assert_eq!(
        host.authorize_install(key),
        ControlResult::Error(InstallError::AbsentResource)
    );
    assert_eq!(commits.get(), 0);
    assert!(host.current_source().is_none());
    assert_eq!(host.stage(key), Some(InstallStage::ReadyToCommit));
}
#[test]
fn rejected_authorization_delivers_its_terminal_in_the_same_poll() {
    let (mut host, key, commits, _) = setup(Race::RejectedTerminalDuringControl);
    assert_eq!(host.authorize_install(key), ControlResult::Accepted);
    // Terminal Failed записан вместе с outcome: ждать второго poll не нужно.
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Failed {
            error: InstallError::MediaInstall(_),
            ..
        }
    ));
    assert_eq!(commits.get(), 0);
    assert_eq!(host.candidate_count(), 0);
    assert!(host.current_source().is_none());
}
#[test]
fn rejected_authorization_without_terminal_is_a_visible_protocol_error() {
    let (mut host, key, commits, _) = setup(Race::RejectedWithoutTerminal);
    host.authorize_install(key);
    assert!(matches!(
        host.try_next_install(),
        HostEvent::Error {
            error: InstallError::Protocol("control outcome without terminal record"),
            ..
        }
    ));
    assert_eq!(commits.get(), 0);
    assert_eq!(host.candidate_count(), 1);
}
