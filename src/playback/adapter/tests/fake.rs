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
impl SourceFactory for Factory {
    type Executor = Executor;
    fn prepare(
        &mut self,
        request: SourceRequest,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<Executor>>, InstallError> {
        self.0.borrow_mut().requests.push(request.clone());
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
