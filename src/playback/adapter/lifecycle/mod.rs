//! Lifecycle живёт независимо от transport requests. Retiring owner остаётся
//! здесь до physical shutdown и возврата всех выданных им leases.
mod core;
mod retry;
#[allow(unused_imports)] // Реальные factories подключат этот building block позже.
pub use core::CoreWorkerLifecycle;
use retry::{DesiredSource, LatestCommands, RetryGate};

use super::*;
use crate::playback::{
    audio::{AudioError, CommonAudioOutput, OutputTransport},
    clock::{ClockError, ClockState, MonotonicTime, ProjectClock},
};
use player_core::{
    InstalledMediaRelease, InstalledMediaReleaseOutcome, InstalledMediaReleaseReceiptError,
    PlayerError, PlayerWorkerSendError, PlayerWorkerShutdownOutcome,
};

/// Отдельный контракт исходного worker/resource owner. Реализация сохраняет
/// release receipt между poll; timeout/channel drop не являются shutdown proof.
/// Release/reset/join не уничтожают release owner выданных leases: executor
/// сохраняет его до outstanding_leases == 0. Ошибка discard_frame означает,
/// что executor принял payload и удерживает его cleanup obligation до recovery.
/// Один executor владеет одной worker session, не общим worker нового install.
pub trait RetirementOwner: PlaybackExecutor {
    fn poll_release(&mut self, release: InstalledMediaRelease) -> ReleasePoll;
    fn poll_shutdown(&mut self) -> PlayerWorkerShutdownOutcome;
    /// Количество ресурсов, всё ещё выданных presentation. Ledger добавит S22;
    /// здесь запрещено считать отсутствие frame requests отсутствием leases.
    fn outstanding_leases(&self) -> usize;
    /// Кадр retiring session никогда не показывается, а возвращается тому же owner.
    fn discard_frame(&mut self, frame: Self::Frame) -> Result<(), PlayerError>;
}

/// UnknownOwner возвращает payload вызывающему: отсутствие маршрута не разрешает
/// уничтожить чужой lease. Returned означает принятую executor-ом обязанность
/// cleanup даже при ошибке; повторно отдавать этот payload запрещено.
pub enum FrameReturn<F> {
    Returned(Result<(), PlayerError>),
    UnknownOwner(F),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReleasePoll {
    Pending,
    Outcome(InstalledMediaReleaseOutcome),
    SendError(PlayerWorkerSendError),
    ReceiptError(InstalledMediaReleaseReceiptError),
    IdentityMismatch {
        original: InstalledMediaRelease,
        requested: InstalledMediaRelease,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetirementStage {
    Releasing,
    ShuttingDown,
    WaitingForLeases,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleSnapshot {
    pub active: usize,
    pub cancelling: usize,
    pub retiring: usize,
    pub physical_occupied: usize,
    pub physical_limit: usize,
    pub shutdown_requested: bool,
    pub stop_pending: bool,
    pub terminal: bool,
}
/// Ошибки обеих границ видны; failure аудио не мешает запросить worker shutdown.
#[derive(Debug, Clone, PartialEq)]
pub struct StopReport {
    pub clock: Result<(), ClockError>,
    pub audio: Result<(), AudioError>,
    pub consumption: Result<(), ClockError>,
}
impl StopReport {
    /// Stop не завершён, пока clock, выход или финальное consumption ещё в ошибке.
    /// Отсутствие выхода (`Absent`) — не сбой: останавливать нечего.
    fn is_incomplete(&self) -> bool {
        let consumption_failed = !matches!(
            self.consumption,
            Ok(()) | Err(ClockError::Audio(AudioError::Absent))
        );
        self.clock.is_err()
            || !matches!(self.audio, Ok(()) | Err(AudioError::Absent))
            || consumption_failed
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum SourceFailure {
    Disconnected,
    Fatal(PlayerError),
}
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectEndError {
    StalePlan,
    Clock(ClockError),
    NotEnded,
}
pub enum LifecycleEvent<E: RetirementOwner> {
    Install(HostEvent<E>),
    SourceRetry(Result<InstallKey, InstallError>),
    CommandRetry {
        command: CommandEnvelope,
        outcome: SubmitOutcome,
    },
    Release {
        source: SourceIdentity,
        outcome: ReleasePoll,
    },
    Shutdown {
        source: SourceIdentity,
        outcome: PlayerWorkerShutdownOutcome,
    },
    DiscardedFrame {
        source: SourceIdentity,
        result: Result<(), PlayerError>,
    },
    SourceFault {
        source: SourceIdentity,
        failure: SourceFailure,
    },
    Retired(SourceIdentity),
    Idle,
}
struct Retiring<E: RetirementOwner> {
    source: InstalledSource<E>,
    stage: RetirementStage,
    fault_reported: bool,
    drain_turn: bool,
    release_finished: bool,
    shutdown_finished: bool,
}
/// Единственный маршрут runtime lifecycle: callers не получают unchecked
/// replaced owners. Старый S11 adapter остаётся низкоуровневой install границей.
pub struct PlaybackLifecycle<F: SourceFactory>
where
    F::Executor: RetirementOwner,
{
    adapter: PlaybackAdapter<F>,
    retiring: Vec<Retiring<F::Executor>>,
    cursor: usize,
    shutting_down: bool,
    retire_turn: bool,
    stop_pending: bool,
    latest_source: Option<DesiredSource>,
    latest_commands: LatestCommands,
}
/// Staged replacement требует одновременно old и new source-work slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityConfigError {
    StagedReplacementNeedsTwoSlots,
}
impl<F: SourceFactory> PlaybackLifecycle<F>
where
    F::Executor: RetirementOwner,
{
    pub fn new(adapter: PlaybackAdapter<F>) -> Result<Self, CapacityConfigError> {
        if adapter.physical_capacity().limit() < 2 {
            return Err(CapacityConfigError::StagedReplacementNeedsTwoSlots);
        }
        Ok(Self {
            adapter,
            retiring: Vec::new(),
            cursor: 0,
            shutting_down: false,
            retire_turn: false,
            stop_pending: false,
            latest_source: None,
            latest_commands: LatestCommands::default(),
        })
    }
    pub fn snapshot(&self) -> LifecycleSnapshot {
        LifecycleSnapshot {
            active: usize::from(self.adapter.current_source().is_some())
                + self.adapter.candidate_count()
                - self.adapter.cancelling_count(),
            cancelling: self.adapter.cancelling_count(),
            retiring: self.retiring.len(),
            physical_occupied: self.adapter.physical_capacity().occupied(),
            physical_limit: self.adapter.physical_capacity().limit(),
            shutdown_requested: self.shutting_down,
            stop_pending: self.stop_pending,
            terminal: self.shutting_down
                && !self.stop_pending
                && self.adapter.candidate_count() == 0
                && self.retiring.is_empty()
                && self.adapter.current_source().is_none()
                && self.adapter.physical_capacity().occupied() == 0,
        }
    }
    pub fn physical_capacity(&self) -> PhysicalCapacity {
        self.adapter.physical_capacity()
    }
    /// Presentation возвращает кадр по полной identity, включая retiring session.
    pub fn return_frame(
        &mut self,
        source: SourceIdentity,
        frame: <F::Executor as PlaybackExecutor>::Frame,
    ) -> FrameReturn<<F::Executor as PlaybackExecutor>::Frame> {
        let frame = match self.adapter.return_frame(source, frame) {
            FrameReturn::Returned(result) => return FrameReturn::Returned(result),
            FrameReturn::UnknownOwner(frame) => frame,
        };
        if let Some(owner) = self
            .retiring
            .iter_mut()
            .find(|o| o.source.identity() == source)
        {
            return FrameReturn::Returned(owner.source.discard_frame(frame));
        }
        FrameReturn::UnknownOwner(frame)
    }
    /// Dedicated wake относится только к current owner; retirement не оживает.
    pub fn notify_clock_changed(&mut self) -> ClockNotification
    where
        F::Executor: ExternalClockObserver,
    {
        self.adapter.notify_clock_changed()
    }
    pub fn current_source(&self) -> Option<SourceIdentity> {
        self.adapter.current_source()
    }
    pub fn retirement_stage(&self, source: SourceIdentity) -> Option<RetirementStage> {
        self.retiring
            .iter()
            .find(|r| r.source.identity() == source)
            .map(|r| r.stage)
    }
    pub fn prepare_source(
        &mut self,
        plan: PlanIdentity,
        snapshot: Arc<PlaybackPlan>,
        clip: ClipId,
    ) -> Result<InstallKey, InstallError> {
        if self.shutting_down {
            return Err(InstallError::Protocol("lifecycle is shutting down"));
        }
        // Ошибочное намерение не отменяет работающий candidate.
        if !self.adapter.is_selected_plan(plan) {
            return Err(InstallError::Protocol("plan is not selected"));
        }
        if !snapshot
            .visual()
            .tracks()
            .iter()
            .chain(snapshot.audio().tracks())
            .flat_map(|track| track.clips())
            .any(|item| item.id() == clip)
        {
            return Err(InstallError::AbsentResource);
        }
        self.adapter
            .cancel_pending_installs(MediaInstallCancellationCause::Superseded);
        self.latest_source = None;
        // Только этот owner резервирует слоты; внешние owners могут лишь
        // освобождать их. Снимок ДО admission закрывает race release/wake.
        let capacity = self.adapter.physical_capacity();
        let occupied_before = capacity.occupied();
        let outcome = self.adapter.prepare_source(plan, snapshot.clone(), clip);
        if outcome == Err(InstallError::QueueFull) {
            self.latest_source = Some(DesiredSource {
                plan,
                snapshot,
                clip,
                // Если слоты не заняты, QueueFull вернула factory: ждём её capacity event.
                gate: RetryGate::after_queue_full(occupied_before, capacity.limit()),
            });
        }
        outcome
    }
    pub fn authorize_install(&mut self, key: InstallKey) -> ControlResult {
        if self.shutting_down {
            return ControlResult::StaleRequest;
        }
        self.adapter.authorize_install(key)
    }
    pub fn try_submit_current(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        let matching_source = match command.command {
            PlaybackCommand::Transport { source, .. } | PlaybackCommand::Seek { source, .. } => {
                self.current_source() == Some(source)
            }
            _ => false,
        };
        let outcome = self.adapter.try_submit_current(command);
        if matching_source {
            self.latest_commands.remember(command, &outcome);
        }
        outcome
    }
    pub fn try_next_source_event(
        &mut self,
    ) -> SourcePoll<<F::Executor as PlaybackExecutor>::Frame> {
        let event = self.adapter.try_next_source_event();
        match &event {
            SourcePoll::Worker(WorkerEvent {
                body: WorkerEventBody::CapacityAvailable,
                ..
            }) => self.notify_capacity_available(),
            SourcePoll::Disconnected
            | SourcePoll::Fatal(_)
            | SourcePoll::Worker(WorkerEvent {
                body: WorkerEventBody::Terminal(StreamTerminal::Failed(_)),
                ..
            })
            | SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
                body: EventBody::Terminal(StreamTerminal::Failed(_)),
                ..
            })) => self.latest_commands = LatestCommands::default(),
            _ => {}
        }
        event
    }
    /// New/Open/rebuild, включая Empty. Никаких pending frame requests не требуется.
    /// Новый clock duration/snapshot создаёт project owner после этой остановки.
    pub fn replace_project<T: MonotonicTime>(
        &mut self,
        plan: PlanIdentity,
        clock: &mut ProjectClock<T>,
        output: &mut impl CommonAudioOutput,
    ) -> StopReport {
        let report = self.retry_stop(clock, output);
        if !self.shutting_down && !self.adapter.is_selected_plan(plan) {
            self.latest_source = None;
            self.release_installed();
            self.adapter.replace_plan(plan);
        }
        report
    }
    /// Отделяет installed session немедленно; physical release делает drain.
    /// Повторный вызов при absent source не создаёт новую cleanup операцию.
    pub fn release_installed(&mut self) -> Option<SourceIdentity> {
        self.latest_commands = LatestCommands::default();
        let source = self.adapter.detach_current_for_retirement()?;
        let identity = source.identity();
        self.retire(source);
        Some(identity)
    }
    /// Retire одного instance не останавливает общие часы и соседние источники.
    /// Cancellation не освобождает physical permit; poll продолжает cleanup.
    pub fn retire_sources(&mut self) {
        self.shutting_down = true;
        self.latest_source = None;
        self.latest_commands = LatestCommands::default();
        self.adapter
            .cancel_pending_installs(MediaInstallCancellationCause::LifecycleShutdown);
        self.release_installed();
    }
    pub fn shutdown<T: MonotonicTime>(
        &mut self,
        clock: &mut ProjectClock<T>,
        output: &mut impl CommonAudioOutput,
    ) -> StopReport {
        self.shutting_down = true;
        self.latest_source = None;
        self.latest_commands = LatestCommands::default();
        self.adapter
            .cancel_pending_installs(MediaInstallCancellationCause::LifecycleShutdown);
        self.release_installed();
        self.retry_stop(clock, output)
    }
    /// Только общий clock может объявить project EOF. SourceEof сюда не попадает.
    /// Чужой/старый plan и Playing clock не меняют output или current session.
    pub fn project_ended<T: MonotonicTime>(
        &mut self,
        ended: ProjectEnded,
        clock: &mut ProjectClock<T>,
        output: &mut impl CommonAudioOutput,
    ) -> Result<StopReport, ProjectEndError> {
        if !self.adapter.is_selected_plan(ended.plan) {
            return Err(ProjectEndError::StalePlan);
        }
        let snapshot = clock.snapshot().map_err(ProjectEndError::Clock)?;
        if snapshot.state != ClockState::Ended || snapshot.position != ended.position {
            return Err(ProjectEndError::NotEnded);
        }
        // Отложенная установка (QueueFull) относится к плану, который закончился:
        // после capacity wake она не должна создать source для завершённого проекта.
        self.latest_source = None;
        self.adapter
            .cancel_pending_installs(MediaInstallCancellationCause::TransportStop);
        self.release_installed();
        Ok(self.retry_stop(clock, output))
    }
    /// Ошибка consumer/clock сохраняет незавершённую Stop obligation. Caller
    /// повторяет её после recovery независимо от наличия media requests.
    pub fn retry_stop<T: MonotonicTime>(
        &mut self,
        clock: &mut ProjectClock<T>,
        output: &mut impl CommonAudioOutput,
    ) -> StopReport {
        let report = Self::stop_output(clock, output);
        self.stop_pending = report.is_incomplete();
        report
    }
    fn stop_output<T: MonotonicTime>(
        clock: &mut ProjectClock<T>,
        output: &mut impl CommonAudioOutput,
    ) -> StopReport {
        // Stop consumer до final consumption: образцы между poll и Stop сохраняются.
        let audio = output.set_transport(OutputTransport::Stopped);
        let observation = if clock.audio_epoch().is_some() {
            clock.poll_audio(output).map(|_| ())
        } else {
            Ok(())
        };
        let paused = clock.pause().map(|_| ());
        StopReport {
            audio,
            clock: paused,
            consumption: observation,
        }
    }
    fn retire(&mut self, source: InstalledSource<F::Executor>) {
        self.retiring.push(Retiring {
            source,
            stage: RetirementStage::Releasing,
            fault_reported: false,
            drain_turn: true,
            release_finished: false,
            shutdown_finished: false,
        });
    }
    /// Install и retiring получают чередующиеся bounded turns. Отдельное
    /// чередование event/control drain защищает cleanup от непрерывных кадров.
    pub fn poll(&mut self) -> LifecycleEvent<F::Executor> {
        if let Some(event) = self.poll_retry() {
            return event;
        }
        let install_signal = if self.retire_turn && !self.retiring.is_empty() {
            HostEvent::Idle
        } else {
            self.adapter.try_next_install()
        };
        self.retire_turn = !self.retire_turn;
        let install = match install_signal {
            HostEvent::Installed { source, replaced } => {
                self.latest_commands = LatestCommands::default();
                if let Some(old) = replaced {
                    self.retire(old);
                }
                Some(HostEvent::Installed {
                    source,
                    replaced: None,
                })
            }
            HostEvent::RetiredInstalled(source) => {
                self.retire(source);
                None
            }
            HostEvent::Idle => None,
            event => Some(event),
        };
        // Следующий retiring turn гарантирован даже при повторных Ready/Error;
        // ни install signals, ни delayed receipts не вытесняют physical shutdown.
        if let Some(event) = install {
            return LifecycleEvent::Install(event);
        }
        if self.retiring.is_empty() {
            return LifecycleEvent::Idle;
        }
        let index = self.cursor % self.retiring.len();
        self.cursor = index + 1;
        let retired = &mut self.retiring[index];
        let identity = retired.source.identity();
        // После physical join очередь можно дочитать; owner сохраняется до Idle.
        let mut drained = false;
        let event = if retired.drain_turn || retired.stage == RetirementStage::WaitingForLeases {
            retired.source.try_next_event()
        } else {
            SourcePoll::Idle
        };
        retired.drain_turn = !retired.drain_turn;
        match event {
            SourcePoll::Stream(acceptance) => {
                let event = match acceptance {
                    EventAcceptance::Accepted(event) | EventAcceptance::Rejected { event, .. } => {
                        event
                    }
                };
                if let EventBody::Frame(frame) = event.body {
                    let result = retired.source.discard_frame(frame.payload);
                    return LifecycleEvent::DiscardedFrame {
                        source: identity,
                        result,
                    };
                }
                // Ack/EOF/Shutdown event не заменяет physical join proof.
            }
            SourcePoll::Disconnected if !retired.fault_reported => {
                // Ошибка видна, но release/shutdown drain продолжится следующим poll.
                retired.fault_reported = true;
                return LifecycleEvent::SourceFault {
                    source: identity,
                    failure: SourceFailure::Disconnected,
                };
            }
            SourcePoll::Fatal(error) if !retired.fault_reported => {
                retired.fault_reported = true;
                return LifecycleEvent::SourceFault {
                    source: identity,
                    failure: SourceFailure::Fatal(error),
                };
            }
            SourcePoll::Idle | SourcePoll::Disconnected | SourcePoll::Fatal(_) => drained = true,
            _ => {}
        }
        match retired.stage {
            RetirementStage::Releasing => {
                let outcome = retired.source.poll_release();
                retired.release_finished = !matches!(
                    outcome,
                    ReleasePoll::Pending | ReleasePoll::SendError(PlayerWorkerSendError::Full)
                );
                // Shutdown не ждёт release receipt: иначе потерянный ответ снова
                // привязал бы lifecycle к request. После join receipt дочитывается.
                retired.stage = if retired.shutdown_finished {
                    if retired.release_finished {
                        RetirementStage::WaitingForLeases
                    } else {
                        RetirementStage::Releasing
                    }
                } else {
                    RetirementStage::ShuttingDown
                };
                if outcome == ReleasePoll::Pending {
                    return LifecycleEvent::Idle;
                }
                LifecycleEvent::Release {
                    source: identity,
                    outcome,
                }
            }
            RetirementStage::ShuttingDown => {
                let outcome = retired.source.poll_shutdown();
                match outcome {
                    PlayerWorkerShutdownOutcome::TimedOut { .. } => {
                        if !retired.release_finished {
                            retired.stage = RetirementStage::Releasing;
                        }
                        return LifecycleEvent::Idle;
                    }
                    _ => {
                        retired.shutdown_finished = true;
                        retired.stage = if retired.release_finished {
                            RetirementStage::WaitingForLeases
                        } else {
                            RetirementStage::Releasing
                        };
                    }
                }
                LifecycleEvent::Shutdown {
                    source: identity,
                    outcome,
                }
            }
            RetirementStage::WaitingForLeases => {
                if !drained || retired.source.outstanding_leases() != 0 {
                    return LifecycleEvent::Idle;
                }
                // Последний poll ещё может содержать поздний frame. Его возврат
                // выше откладывает retirement; только пустой drain завершает owner.
                self.retiring.remove(index);
                LifecycleEvent::Retired(identity)
            }
        }
    }
}
