use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

#[derive(Default)]
pub(super) struct Controls {
    pub requests: Vec<SourceRequest>,
    pub prepare: VecDeque<PreparationAction>,
    pub signals: VecDeque<InstallPoll>,
    pub authorize_error: Option<InstallError>,
    pub prepare_error: Option<InstallError>,
    pub cancel_error: Option<InstallError>,
    pub assembly_error: Option<InstallError>,
    pub cancelled: usize,
    pub authorized: usize,
    pub drops: usize,
    pub delay_cancel: bool,
    pub events: VecDeque<PollEvent<u8>>,
    pub commands: Vec<CommandEnvelope>,
    pub submit_outcomes: VecDeque<SubmitOutcome>,
    pub retain_work: bool,
    pub physical_owners: Vec<PhysicalWorkPermit>,
    pub releases: Vec<player_core::InstalledMediaRelease>,
    pub release_polls: VecDeque<super::super::lifecycle::ReleasePoll>,
    pub shutdown_ready: bool,
    pub shutdown_requests: usize,
    pub leases: usize,
    pub discarded: Vec<u8>,
    pub playing: bool,
}
pub(super) enum PreparationAction {
    Pending,
    Prepared,
    Failed(InstallError),
    Cancelled(MediaInstallCancellationCause),
}
pub(super) type Shared = Rc<RefCell<Controls>>;
pub(super) struct Factory(pub Shared);
struct Preparation {
    shared: Shared,
    request: SourceRequest,
}
struct Prepared {
    shared: Shared,
    request: SourceRequest,
    guard: Guard,
}
struct Transaction {
    shared: Shared,
    request: SourceRequest,
    guard: Guard,
}
struct Guard(Shared);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.borrow_mut().drops += 1;
    }
}
pub(super) struct Executor {
    shared: Shared,
    _guard: Guard,
}
impl PlaybackExecutor for Executor {
    type Frame = u8;
    fn set_wake_hook(&mut self, _: WakeHook) {}
    fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        if let Some(outcome) = self.shared.borrow_mut().submit_outcomes.pop_front() {
            if !matches!(outcome, SubmitOutcome::Accepted) {
                return outcome;
            }
        }
        if self.shared.borrow().commands.last() == Some(&command) {
            return SubmitOutcome::NoOp;
        }
        if matches!(
            command.command,
            PlaybackCommand::Transport {
                action: player_core::ExactMediaTransportAction::SetPlaybackIntent {
                    intent: PlaybackIntent::StartPlaying
                },
                ..
            }
        ) {
            self.shared.borrow_mut().playing = true;
        }
        self.shared.borrow_mut().commands.push(command);
        SubmitOutcome::Accepted
    }
    fn try_next_event(&mut self) -> PollEvent<u8> {
        self.shared
            .borrow_mut()
            .events
            .pop_front()
            .unwrap_or(PollEvent::Idle)
    }
}
impl super::super::lifecycle::RetirementOwner for Executor {
    fn poll_release(
        &mut self,
        release: player_core::InstalledMediaRelease,
    ) -> super::super::lifecycle::ReleasePoll {
        use super::super::lifecycle::ReleasePoll;
        let mut controls = self.shared.borrow_mut();
        controls.releases.push(release);
        let outcome = controls
            .release_polls
            .pop_front()
            .unwrap_or(ReleasePoll::Outcome(
                player_core::InstalledMediaReleaseOutcome::Applied {
                    media_instance_id: release.media_instance_id,
                },
            ));
        if matches!(
            outcome,
            ReleasePoll::Outcome(player_core::InstalledMediaReleaseOutcome::Applied { .. })
        ) {
            controls.playing = false;
        }
        outcome
    }
    fn poll_shutdown(&mut self) -> player_core::PlayerWorkerShutdownOutcome {
        let mut controls = self.shared.borrow_mut();
        controls.shutdown_requests = 1;
        let request =
            player_core::PlayerWorkerShutdownRequestOutcome::CommandAndCancellationAccepted;
        if controls.shutdown_ready {
            controls.playing = false;
            player_core::PlayerWorkerShutdownOutcome::Completed { request }
        } else {
            player_core::PlayerWorkerShutdownOutcome::TimedOut { request }
        }
    }
    fn outstanding_leases(&self) -> usize {
        self.shared.borrow().leases
    }
    fn discard_frame(&mut self, frame: u8) -> Result<(), player_core::PlayerError> {
        self.shared.borrow_mut().discarded.push(frame);
        Ok(())
    }
}
impl SourceFactory for Factory {
    type Executor = Executor;
    fn prepare(
        &mut self,
        request: SourceRequest,
        work: PhysicalWorkPermit,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<Executor>>, InstallError> {
        self.0.borrow_mut().requests.push(request.clone());
        if self.0.borrow().retain_work {
            self.0.borrow_mut().physical_owners.push(work);
        }
        if let Some(error) = self.0.borrow_mut().prepare_error.take() {
            return Err(error);
        }
        Ok(Box::new(Preparation {
            shared: self.0.clone(),
            request,
        }))
    }
}
impl SourcePreparation<Executor> for Preparation {
    fn try_prepare(&mut self) -> PreparationPoll<Executor> {
        let action = self
            .shared
            .borrow_mut()
            .prepare
            .pop_front()
            .unwrap_or(PreparationAction::Pending);
        match action {
            PreparationAction::Pending => PreparationPoll::Pending,
            PreparationAction::Prepared => PreparationPoll::Prepared(Box::new(Prepared {
                shared: self.shared.clone(),
                request: self.request.clone(),
                guard: Guard(self.shared.clone()),
            })),
            PreparationAction::Failed(error) => PreparationPoll::Failed(error),
            PreparationAction::Cancelled(cause) => PreparationPoll::Cancelled(cause),
        }
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) {
        let mut controls = self.shared.borrow_mut();
        controls.cancelled += 1;
        if !controls.delay_cancel {
            controls
                .prepare
                .push_front(PreparationAction::Cancelled(cause));
        }
    }
}
impl PreparedSource<Executor> for Prepared {
    fn assemble(self: Box<Self>) -> Result<Box<dyn StagedInstall<Executor>>, InstallError> {
        let Self {
            shared,
            request,
            guard,
        } = *self;
        let error = shared.borrow_mut().assembly_error.take();
        if let Some(error) = error {
            return Err(error);
        }
        Ok(Box::new(Transaction {
            shared,
            request,
            guard,
        }))
    }
}
impl StagedInstall<Executor> for Transaction {
    fn try_next_install(&mut self) -> InstallPoll {
        self.shared
            .borrow_mut()
            .signals
            .pop_front()
            .unwrap_or(InstallPoll::Pending)
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        let mut controls = self.shared.borrow_mut();
        if let Some(error) = controls.authorize_error.take() {
            return Err(error);
        }
        controls.authorized += 1;
        Ok(())
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError> {
        let mut controls = self.shared.borrow_mut();
        if let Some(error) = controls.cancel_error.take() {
            return Err(error);
        }
        controls.cancelled += 1;
        if !controls.delay_cancel {
            controls
                .signals
                .push_back(InstallPoll::Completed(MediaInstallCompletion::Cancelled {
                    request_id: self.request.install,
                    cause,
                }));
        }
        Ok(())
    }
    fn into_executor(self: Box<Self>, _: SourceIdentity) -> Executor {
        let Self { shared, guard, .. } = *self;
        Executor {
            shared,
            _guard: guard,
        }
    }
}
