//! Host staged install: current меняется только по разрешённому owner Installed.
//! Clock, документ и presentation не принадлежат этому модулю.
pub mod capacity;
mod contracts;
use capacity::{PhysicalCapacity, PhysicalWorkPermit};
pub mod core_install;
pub mod lifecycle;
pub use contracts::*;

use crate::model::ids::ClipId;
use crate::playback::{
    plan::PlaybackPlan,
    protocol::{
        stream::{EventAcceptance, StreamReceiver},
        *,
    },
};
use player_core::{MediaInstallCancellationCause, MediaInstallCompletion, MediaInstallRequestId};
use std::{
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

/// Общий allocator не допускает повторения worker identity между adapters.
#[derive(Clone, Default)]
pub struct WorkerSessions(Arc<Mutex<IdentitySequence<WorkerSession>>>);
impl WorkerSessions {
    fn issue(&self) -> Result<WorkerSession, InstallError> {
        self.0
            .lock()
            .map_err(|_| InstallError::Protocol("session allocator poisoned"))?
            .issue()
            .map_err(|_| InstallError::Protocol("worker session identity exhausted"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallKey {
    pub plan: PlanIdentity,
    pub session: WorkerSession,
    pub request: MediaInstallRequestId,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStage {
    Preparing,
    AwaitingReady,
    ReadyToCommit,
    AwaitingInstalled,
    Cancelling,
    Faulted,
}
#[derive(Debug, Clone, PartialEq)]
pub enum ControlResult {
    Accepted,
    AlreadyAuthorized,
    StaleRequest,
    NotReady,
    Error(InstallError),
}
/// Переданный retired source сохраняет все обязательства executor/resource owner.
/// Это ownership handoff, а не обещание завершённого shutdown (S12).
pub struct InstalledSource<E: PlaybackExecutor> {
    identity: SourceIdentity,
    install_request: MediaInstallRequestId,
    executor: E,
    receiver: StreamReceiver,
    _work: PhysicalWorkPermit,
}
impl<E: PlaybackExecutor> InstalledSource<E> {
    /// Strong request исходной установки нужен для exact release у её owner.
    pub fn install_request(&self) -> MediaInstallRequestId {
        self.install_request
    }
    pub fn identity(&self) -> SourceIdentity {
        self.identity
    }
    pub fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        let matching = match command.command {
            PlaybackCommand::Transport { source, .. }
            | PlaybackCommand::Seek { source, .. }
            | PlaybackCommand::ReleaseInstalled { source } => source == self.identity,
            PlaybackCommand::Shutdown { plan, session } => {
                plan == self.identity.plan && session == self.identity.session
            }
        };
        if matching {
            let outcome = self.executor.try_submit(command);
            if matches!(outcome, SubmitOutcome::Accepted)
                && let PlaybackCommand::Seek { target, .. } = command.command
            {
                // Только admitted seek меняет эпоху: QueueFull оставляет
                // действующий stream до успешного latest retry.
                self.receiver.replace_stream(StreamIdentity {
                    source: self.identity,
                    seek: SeekEpoch::Seek(target.key),
                });
            }
            outcome
        } else {
            SubmitOutcome::Absent
        }
    }
    /// Никакой смены clock/seek generation по получению кадра. Rejected payload
    /// возвращается caller-у, которому принадлежит release/render решение.
    pub fn try_next_event(&mut self) -> SourcePoll<E::Frame> {
        match self.executor.try_next_event() {
            PollEvent::Event(event) => SourcePoll::Stream(self.receiver.accept(event)),
            PollEvent::Worker(event)
                if event.plan == self.identity.plan && event.session == self.identity.session =>
            {
                SourcePoll::Worker(event)
            }
            PollEvent::Worker(event) => SourcePoll::RejectedWorker(event),
            PollEvent::Idle => SourcePoll::Idle,
            PollEvent::Disconnected => SourcePoll::Disconnected,
            PollEvent::Fatal(error) => SourcePoll::Fatal(error),
        }
    }
}
impl<E: lifecycle::RetirementOwner> InstalledSource<E> {
    /// Retirement сохраняет executor, которому принадлежат release и leases.
    pub(super) fn poll_release(&mut self) -> lifecycle::ReleasePoll {
        self.executor
            .poll_release(player_core::InstalledMediaRelease {
                request_id: self.install_request,
                media_instance_id: self.identity.media,
            })
    }
    pub(super) fn poll_shutdown(&mut self) -> player_core::PlayerWorkerShutdownOutcome {
        self.executor.poll_shutdown()
    }
    pub(super) fn outstanding_leases(&self) -> usize {
        self.executor.outstanding_leases()
    }
    pub(super) fn discard_frame(
        &mut self,
        frame: E::Frame,
    ) -> Result<(), player_core::PlayerError> {
        self.executor.discard_frame(frame)
    }
}
pub enum SourcePoll<F> {
    Stream(EventAcceptance<F>),
    Worker(WorkerEvent),
    RejectedWorker(WorkerEvent),
    Idle,
    Disconnected,
    Fatal(player_core::PlayerError),
}
pub enum HostEvent<E: PlaybackExecutor> {
    Progress {
        key: InstallKey,
        stage: InstallStage,
    },
    Installed {
        source: SourceIdentity,
        replaced: Option<InstalledSource<E>>,
    },
    /// Authorization могла выиграть cancellation. Старый plan не активируется;
    /// exact installed instance передаётся вызывающему для lifecycle release.
    RetiredInstalled(InstalledSource<E>),
    /// Ошибка без terminal: candidate сохраняет outstanding ownership.
    Error {
        key: InstallKey,
        error: InstallError,
    },
    Failed {
        key: InstallKey,
        error: InstallError,
    },
    Cancelled {
        key: InstallKey,
        cause: MediaInstallCancellationCause,
    },
    Idle,
}
enum CandidateState<E: PlaybackExecutor> {
    Preparing(Box<dyn SourcePreparation<E>>),
    Staged(Box<dyn StagedInstall<E>>),
}
struct Candidate<E: PlaybackExecutor> {
    request: SourceRequest,
    state: CandidateState<E>,
    stage: InstallStage,
    authorized: bool,
    cancellation: Option<MediaInstallCancellationCause>,
    cancel_sent: bool,
    work: PhysicalWorkPermit,
}
impl<E: PlaybackExecutor> Candidate<E> {
    fn key(&self) -> InstallKey {
        InstallKey {
            plan: self.request.plan,
            session: self.request.session,
            request: self.request.install,
        }
    }
}
/// Shared physical budget сохраняется во всех ownership handoffs.
/// Внутренний packet budget decoder остаётся обязанностью engine.
pub struct PlaybackAdapter<F: SourceFactory> {
    factory: F,
    wake: WakeHook,
    capacity: PhysicalCapacity,
    sessions: WorkerSessions,
    desired: Option<PlanIdentity>,
    desired_install: Option<InstallKey>,
    candidates: Vec<Candidate<F::Executor>>,
    current: Option<InstalledSource<F::Executor>>,
    poll_cursor: usize,
}
impl<F: SourceFactory> PlaybackAdapter<F> {
    pub(super) fn is_selected_plan(&self, plan: PlanIdentity) -> bool {
        self.desired == Some(plan)
    }
    pub(super) fn cancelling_count(&self) -> usize {
        self.candidates
            .iter()
            .filter(|candidate| candidate.cancellation.is_some())
            .count()
    }
    /// Ownership transfer отключает transport routing до physical retirement.
    pub(super) fn detach_current_for_retirement(&mut self) -> Option<InstalledSource<F::Executor>> {
        self.current.take()
    }
    /// Не освобождает candidate capacity: только terminal drain завершает работу.
    pub(super) fn cancel_pending_installs(&mut self, cause: MediaInstallCancellationCause) {
        self.desired_install = None;
        for candidate in &mut self.candidates {
            candidate.cancellation.get_or_insert(cause);
            candidate.stage = InstallStage::Cancelling;
        }
    }
    /// Budgets задаёт composition root, счётчик sessions живёт вместе с host.
    pub fn new(factory: F, physical_source_capacity: NonZeroUsize, wake: WakeHook) -> Self {
        Self::with_shared_resources(
            factory,
            PhysicalCapacity::new(physical_source_capacity, wake.clone()),
            WorkerSessions::default(),
            wake,
        )
    }
    /// Независимый transport instance, общий physical budget и session allocator.
    /// Клоны capacity считают также отменяемые и retiring owners других adapters.
    pub fn with_shared_resources(
        factory: F,
        capacity: PhysicalCapacity,
        sessions: WorkerSessions,
        wake: WakeHook,
    ) -> Self {
        Self {
            factory,
            capacity,
            wake,
            sessions,
            desired: None,
            desired_install: None,
            candidates: Vec::new(),
            current: None,
            poll_cursor: 0,
        }
    }
    pub(super) fn notify_clock_changed(&mut self) -> ClockNotification
    where
        F::Executor: ExternalClockObserver,
    {
        match &mut self.current {
            Some(source) => source.executor.notify_clock_changed(),
            None => ClockNotification::Absent,
        }
    }
    pub fn physical_capacity(&self) -> PhysicalCapacity {
        self.capacity.clone()
    }
    pub fn current_source(&self) -> Option<SourceIdentity> {
        self.current.as_ref().map(InstalledSource::identity)
    }
    pub fn candidate_count(&self) -> usize {
        self.candidates.len()
    }
    pub fn stage(&self, key: InstallKey) -> Option<InstallStage> {
        self.candidates
            .iter()
            .find(|c| c.key() == key)
            .map(|c| c.stage)
    }
    /// Вызывается и для пустого плана. Текущая installed сессия сохраняется до
    /// отдельного lifecycle release, но кандидат прежнего плана не оживает.
    pub fn replace_plan(&mut self, plan: PlanIdentity) {
        if self.desired != Some(plan) {
            self.desired_install = None;
        }
        self.desired = Some(plan);
        for candidate in &mut self.candidates {
            if candidate.request.plan != plan {
                candidate
                    .cancellation
                    .get_or_insert(MediaInstallCancellationCause::Superseded);
                candidate.stage = InstallStage::Cancelling;
            }
        }
    }
    /// Admission не меняет current и не разрешает commit автоматически.
    pub fn prepare_source(
        &mut self,
        plan: PlanIdentity,
        snapshot: Arc<PlaybackPlan>,
        clip: ClipId,
    ) -> Result<InstallKey, InstallError> {
        if self.desired != Some(plan) {
            return Err(InstallError::Protocol("plan is not selected"));
        }
        let exists = snapshot
            .visual()
            .tracks()
            .iter()
            .chain(snapshot.audio().tracks())
            .flat_map(|track| track.clips())
            .any(|item| item.id() == clip);
        if !exists {
            return Err(InstallError::AbsentResource);
        }
        let work = self.capacity.try_reserve().ok_or(InstallError::QueueFull)?;
        let session = self.sessions.issue()?;
        let request = SourceRequest {
            plan,
            snapshot,
            clip,
            session,
            install: MediaInstallRequestId::new_unique(),
        };
        let state = CandidateState::Preparing(self.factory.prepare(
            request.clone(),
            work.clone(),
            self.wake.clone(),
        )?);
        let candidate = Candidate {
            request,
            state,
            stage: InstallStage::Preparing,
            authorized: false,
            cancellation: None,
            cancel_sent: false,
            work,
        };
        let key = candidate.key();
        // Один host владеет одной current session. Новое admitted намерение
        // заменяет прежний candidate даже внутри того же plan/clip.
        for previous in &mut self.candidates {
            previous
                .cancellation
                .get_or_insert(MediaInstallCancellationCause::Superseded);
            previous.stage = InstallStage::Cancelling;
        }
        self.desired_install = Some(key);
        self.candidates.push(candidate);
        Ok(key)
    }
    /// Явное разрешение адресовано exact latest candidate. Повторное разрешение
    /// не создаёт новую команду; QueueFull сохраняет readiness для retry.
    pub fn authorize_install(&mut self, key: InstallKey) -> ControlResult {
        let Some(candidate) = self.candidates.iter_mut().find(|c| c.key() == key) else {
            return ControlResult::StaleRequest;
        };
        if self.desired != Some(key.plan)
            || self.desired_install != Some(key)
            || candidate.cancellation.is_some()
        {
            return ControlResult::StaleRequest;
        }
        if candidate.authorized {
            return ControlResult::AlreadyAuthorized;
        }
        if candidate.stage != InstallStage::ReadyToCommit {
            return ControlResult::NotReady;
        }
        let CandidateState::Staged(install) = &mut candidate.state else {
            return ControlResult::NotReady;
        };
        match install.authorize() {
            Ok(()) => {
                candidate.authorized = true;
                candidate.stage = InstallStage::AwaitingInstalled;
                ControlResult::Accepted
            }
            Err(error) => ControlResult::Error(error),
        }
    }
    /// Записывает намерение отмены; Accepted ещё не подтверждает остановку.
    /// Authorization-winning terminal передаст retired installed owner caller-у.
    pub fn cancel_install(
        &mut self,
        key: InstallKey,
        cause: MediaInstallCancellationCause,
    ) -> ControlResult {
        let Some(candidate) = self.candidates.iter_mut().find(|c| c.key() == key) else {
            return ControlResult::StaleRequest;
        };
        candidate.cancellation.get_or_insert(cause);
        candidate.stage = InstallStage::Cancelling;
        ControlResult::Accepted
    }
    /// Один bounded owner шаг. Round-robin не позволяет delayed preparation
    /// скрыть готовый ответ другого кандидата. Receipt terminal потребляется один раз.
    pub fn try_next_install(&mut self) -> HostEvent<F::Executor> {
        if self.candidates.is_empty() {
            return HostEvent::Idle;
        }
        let index = self.poll_cursor % self.candidates.len();
        self.poll_cursor = index + 1;
        let mut candidate = self.candidates.remove(index);
        let key = candidate.key();
        if let CandidateState::Preparing(preparation) = &mut candidate.state {
            if let Some(cause) = candidate.cancellation
                && !candidate.cancel_sent
            {
                preparation.cancel(cause);
                candidate.cancel_sent = true;
            }
            match preparation.try_prepare() {
                PreparationPoll::Pending => {
                    self.candidates.insert(index, candidate);
                    return HostEvent::Idle;
                }
                PreparationPoll::Cancelled(cause) => {
                    return HostEvent::Cancelled { key, cause };
                }
                PreparationPoll::Failed(error) => return HostEvent::Failed { key, error },
                PreparationPoll::Prepared(prepared) => {
                    if let Some(cause) = candidate.cancellation {
                        drop(prepared);
                        return HostEvent::Cancelled { key, cause };
                    }
                    match prepared.assemble() {
                        Ok(install) => {
                            candidate.state = CandidateState::Staged(install);
                            candidate.stage = InstallStage::AwaitingReady;
                            self.candidates.insert(index, candidate);
                            return HostEvent::Progress {
                                key,
                                stage: InstallStage::AwaitingReady,
                            };
                        }
                        Err(error) => return HostEvent::Failed { key, error },
                    }
                }
            }
        }
        // Preparing-ветка выше всегда возвращает управление, поэтому здесь Staged.
        // Нарушение инварианта — typed terminal failure, а не panic.
        let CandidateState::Staged(install) = &mut candidate.state else {
            return HostEvent::Failed {
                key,
                error: InstallError::Protocol("candidate is not staged"),
            };
        };
        // Сначала terminal: cancel после accepted authorization уже не может
        // отменить install, а matching Installed должен сохранить ownership.
        match install.try_next_install() {
            InstallPoll::Completed(completion) => self.complete(candidate, completion),
            InstallPoll::Aborted(error) => HostEvent::Failed { key, error },
            InstallPoll::Failed(error) => {
                candidate.stage = InstallStage::Faulted;
                self.candidates.insert(index, candidate);
                HostEvent::Error { key, error }
            }
            signal => {
                if let Some(cause) = candidate.cancellation {
                    if !candidate.cancel_sent {
                        match install.cancel(cause) {
                            Ok(()) => candidate.cancel_sent = true,
                            // Предыдущий control ждёт outcome: это не ошибка, cancel
                            // будет отправлен позже, когда его receipt освободится.
                            Err(InstallError::ControlPending) => {}
                            Err(error) => {
                                self.candidates.insert(index, candidate);
                                return HostEvent::Error { key, error };
                            }
                        }
                    }
                } else if signal == InstallPoll::ReadyToCommit && !candidate.authorized {
                    candidate.stage = InstallStage::ReadyToCommit;
                    self.candidates.insert(index, candidate);
                    return HostEvent::Progress {
                        key,
                        stage: InstallStage::ReadyToCommit,
                    };
                }
                self.candidates.insert(index, candidate);
                HostEvent::Idle
            }
        }
    }
    fn complete(
        &mut self,
        candidate: Candidate<F::Executor>,
        completion: MediaInstallCompletion,
    ) -> HostEvent<F::Executor> {
        let key = candidate.key();
        if completion.request_id() != key.request {
            // Transport обязан сохранять receipt identity. Не теряем candidate
            // при чужом terminal: он ещё владеет настоящей незавершённой операцией.
            self.candidates.push(candidate);
            return HostEvent::Error {
                key,
                error: InstallError::Protocol("wrong install receipt identity"),
            };
        }
        match completion {
            MediaInstallCompletion::Installed {
                media_instance_id, ..
            } => {
                if !candidate.authorized {
                    self.candidates.push(candidate);
                    return HostEvent::Error {
                        key,
                        error: InstallError::Protocol("Installed without explicit authorization"),
                    };
                }
                let source = SourceIdentity {
                    plan: key.plan,
                    session: key.session,
                    clip: candidate.request.clip,
                    media: media_instance_id,
                };
                let CandidateState::Staged(install) = candidate.state else {
                    return HostEvent::Failed {
                        key,
                        error: InstallError::Protocol("installed candidate is not staged"),
                    };
                };
                let installed = InstalledSource {
                    identity: source,
                    install_request: key.request,
                    executor: install.into_executor(source),
                    _work: candidate.work,
                    receiver: StreamReceiver::new(StreamIdentity {
                        source,
                        seek: SeekEpoch::Initial,
                    }),
                };
                if self.desired != Some(key.plan)
                    || self.desired_install != Some(key)
                    || candidate.cancellation.is_some()
                {
                    HostEvent::RetiredInstalled(installed)
                } else {
                    HostEvent::Installed {
                        source,
                        replaced: self.current.replace(installed),
                    }
                }
            }
            MediaInstallCompletion::Failed { failure, .. } => HostEvent::Failed {
                key,
                error: InstallError::MediaInstall(failure),
            },
            MediaInstallCompletion::Cancelled { cause, .. } => HostEvent::Cancelled { key, cause },
        }
    }
    pub fn try_submit_current(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        self.current
            .as_mut()
            .map_or(SubmitOutcome::Absent, |source| source.try_submit(command))
    }
    /// Возврат только установленному исходному owner; отсутствие сохраняет payload.
    pub(super) fn return_frame(
        &mut self,
        identity: SourceIdentity,
        frame: <F::Executor as PlaybackExecutor>::Frame,
    ) -> lifecycle::FrameReturn<<F::Executor as PlaybackExecutor>::Frame>
    where
        F::Executor: lifecycle::RetirementOwner,
    {
        match self
            .current
            .as_mut()
            .filter(|owner| owner.identity() == identity)
        {
            Some(owner) => lifecycle::FrameReturn::Returned(owner.discard_frame(frame)),
            None => lifecycle::FrameReturn::UnknownOwner(frame),
        }
    }
    pub fn try_next_source_event(
        &mut self,
    ) -> SourcePoll<<F::Executor as PlaybackExecutor>::Frame> {
        self.current
            .as_mut()
            .map_or(SourcePoll::Idle, InstalledSource::try_next_event)
    }
}
#[cfg(test)]
mod tests;
