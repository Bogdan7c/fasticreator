//! Нейтральные фабрики: открытие, decoder и renderer остаются у своих владельцев.
use super::capacity::PhysicalWorkPermit;
use crate::model::ids::ClipId;
use crate::playback::{plan::PlaybackPlan, protocol::*};
use player_core::{
    MediaInstallCancellationCause, MediaInstallCompletion, MediaInstallRequestId, PlayerError,
};
use std::sync::Arc;

/// Полный owned план передаётся фабрике без ссылки на изменяемый документ.
#[derive(Clone)]
pub struct SourceRequest {
    pub plan: PlanIdentity,
    pub snapshot: Arc<PlaybackPlan>,
    pub clip: ClipId,
    pub session: WorkerSession,
    pub install: MediaInstallRequestId,
}
#[derive(Debug, Clone, PartialEq)]
pub enum InstallError {
    AbsentResource,
    QueueFull,
    /// Предыдущий control (authorize/cancel) ещё ждёт outcome: новый не отправляется.
    /// Это не нехватка capacity, поэтому capacity wake тут не поможет.
    ControlPending,
    Disconnected,
    Player(PlayerError),
    MediaInstall(player_core::MediaInstallFailure),
    ControlRejected(player_core::MediaInstallControlOutcome),
    Protocol(&'static str),
}
/// Подготовка может быть отложена; успешный opener ещё не означает установку.
pub enum PreparationPoll<E: PlaybackExecutor> {
    Pending,
    Cancelled(MediaInstallCancellationCause),
    Prepared(Box<dyn PreparedSource<E>>),
    Failed(InstallError),
}
/// Request-owned handle: каждый poll/cancel — неблокирующий шаг.
/// Он сохраняет ресурсы отменяемой работы до её фактического terminal.
pub trait SourcePreparation<E: PlaybackExecutor> {
    fn try_prepare(&mut self) -> PreparationPoll<E>;
    /// Запрашивает отмену. Pending после cancel сохраняет handle и accounting;
    /// Cancelled/Prepared/Failed подтверждает завершение внешней подготовки.
    fn cancel(&mut self, cause: MediaInstallCancellationCause);
}
/// Одна worker identity на prepared source. Фабрика получает все source/clip
/// metadata через snapshot; не читает controller, selection или UI clock.
/// `work` удерживается физическим owner до join/cleanup, включая ошибки и cancel.
/// Если работа переживает handle, owner сохраняет клон permit и освобождает его
/// только после фактического завершения. Один вызов не запускает несколько workers.
/// Метод только принимает работу, не выполняет блокирующий opener на UI thread.
pub trait SourceFactory {
    type Executor: PlaybackExecutor + 'static;
    fn prepare(
        &mut self,
        request: SourceRequest,
        work: PhysicalWorkPermit,
        wake: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<Self::Executor>>, InstallError>;
}
/// Composition root собирает prepared media и detached resource ports здесь,
/// не раскрывая PlaybackPipeline и не привязывая host к WGPU/FFmpeg/VAAPI.
/// Ошибка assembly означает, что команда install НЕ принята. Все линейные
/// prepared resources освобождает factory/assembly owner, current не затрагивается.
pub trait PreparedSource<E: PlaybackExecutor> {
    fn assemble(self: Box<Self>) -> Result<Box<dyn StagedInstall<E>>, InstallError>;
}
#[derive(Debug, Clone, PartialEq)]
pub enum InstallPoll {
    Pending,
    ReadyToCommit,
    Completed(MediaInstallCompletion),
    /// Owner остановлен, все candidate obligations завершены.
    Aborted(InstallError),
    /// Fatal protocol/transport error: ownership остаётся у transaction.
    Failed(InstallError),
}
/// Принятие команды отдельно от receipt фактического owner commit.
/// Ready подтверждает готовность обеих половин, но не их active ownership.
/// authorize/cancel возвращают admission; только Completed — owner terminal.
/// Drop resources не подменяет release установленного player instance: executor
/// и внешний worker owner сохраняют это обязательство до lifecycle cleanup.
pub trait StagedInstall<E: PlaybackExecutor> {
    fn try_next_install(&mut self) -> InstallPoll;
    fn authorize(&mut self) -> Result<(), InstallError>;
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError>;
    /// Только pointer-move уже готовых ресурсов после matching Installed.
    /// Нельзя выполнять allocation/startup или вводить новый fallible шаг.
    fn into_executor(self: Box<Self>, source: SourceIdentity) -> E;
}

/// External clock update не является seek/transport command и не сбрасывает decode.
/// Реальный executor использует dedicated notify_presentation_clock_changed sender.
/// Full требует нового capacity notification; standalone master здесь недопустим.
pub trait ExternalClockObserver: PlaybackExecutor {
    fn notify_clock_changed(&mut self) -> ClockNotification;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockNotification {
    Accepted,
    Absent,
    Full,
    Disconnected,
}
