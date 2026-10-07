//! Production bridge к strong staged install скопированного player-core.
//! Реальных opener/decode/audio factories здесь нет: composition root передаёт
//! PreparedMedia, neutral video port и уже подготовленного resource owner-а.
use super::*;
use player_core::{
    AuthorizeInstallCommit, CancelMediaInstall, MediaInstallControlOutcome,
    MediaInstallControlReceipt, MediaInstallPhase, MediaInstallReceipt,
    MediaInstallVideoResourcePort, PlaybackIntent, PlaybackIntentRevision, PlayerCommandSender,
    PlayerWorkerSendError, PreparedMedia,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceReadiness {
    Pending,
    Ready,
}
/// Владелец renderer half обслуживает detached port и сверяет exact request,
/// backend, renderer generation и StreamConfigured до разрешения commit.
/// После Ready promotion не может fail, allocate или стартовать backend.
pub trait CandidateResourceOwner<E: PlaybackExecutor> {
    fn try_prepare_commit(
        &mut self,
        request: MediaInstallRequestId,
    ) -> Result<ResourceReadiness, InstallError>;
    fn commit(self: Box<Self>, source: SourceIdentity) -> E;
}
/// Assembly bundle переносит decoder half через neutral port, renderer half
/// остаётся здесь до matching Installed/Failed/Cancelled.
pub struct CorePreparedSource<E: PlaybackExecutor> {
    pub request: MediaInstallRequestId,
    pub sender: PlayerCommandSender,
    pub media: PreparedMedia,
    pub initial_intent: PlaybackIntent,
    pub initial_intent_revision: PlaybackIntentRevision,
    pub video_port: MediaInstallVideoResourcePort,
    pub resources: Box<dyn CandidateResourceOwner<E>>,
}
impl<E: PlaybackExecutor + 'static> PreparedSource<E> for CorePreparedSource<E> {
    fn assemble(self: Box<Self>) -> Result<Box<dyn StagedInstall<E>>, InstallError> {
        let Self {
            request,
            sender,
            media,
            initial_intent,
            initial_intent_revision,
            video_port,
            resources,
        } = *self;
        let receipt = sender
            .stage_prepared_media_install(
                request,
                media,
                initial_intent,
                initial_intent_revision,
                video_port,
            )
            .map_err(send_error)?;
        Ok(Box::new(CoreStagedInstall::new(
            Box::new(CoreInstallOwner {
                sender,
                receipt,
                control: None,
            }),
            resources,
        )))
    }
}
fn send_error(error: PlayerWorkerSendError) -> InstallError {
    match error {
        PlayerWorkerSendError::Full => InstallError::QueueFull,
        PlayerWorkerSendError::Disconnected => InstallError::Disconnected,
    }
}
/// Receipt owner скрывает transport, сохраняя отдельные ready/terminal/control.
/// Отдельный контракт позволяет управляемому owner-у воспроизвести disconnect
/// после commit, который нельзя надёжно создать thread timing-ом.
trait InstallOwner {
    fn request(&self) -> MediaInstallRequestId;
    fn take_phase(&mut self) -> Option<MediaInstallPhase>;
    fn take_completion(&mut self) -> Option<MediaInstallCompletion>;
    fn take_control(&mut self) -> ControlPoll;
    fn authorize(&mut self) -> Result<(), InstallError>;
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError>;
}
enum ControlPoll {
    Absent,
    Pending,
    Outcome(MediaInstallControlOutcome),
    Failed(InstallError),
}
struct CoreInstallOwner {
    sender: PlayerCommandSender,
    receipt: MediaInstallReceipt,
    control: Option<MediaInstallControlReceipt>,
}
impl InstallOwner for CoreInstallOwner {
    fn request(&self) -> MediaInstallRequestId {
        self.receipt.request_id()
    }
    fn take_phase(&mut self) -> Option<MediaInstallPhase> {
        self.receipt.try_take_ready_to_commit()
    }
    fn take_completion(&mut self) -> Option<MediaInstallCompletion> {
        self.receipt.try_take_completion()
    }
    fn take_control(&mut self) -> ControlPoll {
        let Some(control) = &self.control else {
            return ControlPoll::Absent;
        };
        let signal = match control.try_take_outcome() {
            Ok(None) => return ControlPoll::Pending,
            Ok(Some(outcome)) => ControlPoll::Outcome(outcome),
            Err(_) => ControlPoll::Failed(InstallError::Protocol(
                "missing install control owner outcome",
            )),
        };
        self.control = None;
        signal
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        if self.control.is_some() {
            return Err(InstallError::ControlPending);
        }
        self.control = Some(
            self.sender
                .authorize_install_commit(AuthorizeInstallCommit {
                    request_id: self.request(),
                })
                .map_err(send_error)?,
        );
        Ok(())
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError> {
        if self.control.is_some() {
            return Err(InstallError::ControlPending);
        }
        self.control = Some(
            self.sender
                .cancel_media_install(CancelMediaInstall {
                    request_id: self.request(),
                    cause,
                })
                .map_err(send_error)?,
        );
        Ok(())
    }
}
struct CoreStagedInstall<E: PlaybackExecutor> {
    owner: Box<dyn InstallOwner>,
    resources: Box<dyn CandidateResourceOwner<E>>,
    ready: bool,
    player_ready: bool,
    authorization_sent: bool,
    authorization_accepted: bool,
    terminal: Option<MediaInstallCompletion>,
    resource_failure: Option<InstallError>,
    failure_cancel_sent: bool,
}
impl<E: PlaybackExecutor> CoreStagedInstall<E> {
    fn new(owner: Box<dyn InstallOwner>, resources: Box<dyn CandidateResourceOwner<E>>) -> Self {
        Self {
            owner,
            resources,
            ready: false,
            player_ready: false,
            authorization_sent: false,
            authorization_accepted: false,
            terminal: None,
            resource_failure: None,
            failure_cancel_sent: false,
        }
    }
}
impl<E: PlaybackExecutor> StagedInstall<E> for CoreStagedInstall<E> {
    fn try_next_install(&mut self) -> InstallPoll {
        // Сначала сохраняем terminal: control transport может оборваться ПОСЛЕ
        // owner commit. Диагностика не должна скрыть уже установленный instance.
        if self.terminal.is_none() {
            self.terminal = self.owner.take_completion();
        }
        // Donor записывает terminal record ДО возврата этих outcome: после них terminal
        // обязан быть доступен, и ждать следующего poll нельзя.
        let mut control_wrote_terminal = false;
        match self.owner.take_control() {
            ControlPoll::Failed(error) => return InstallPoll::Failed(error),
            ControlPoll::Outcome(MediaInstallControlOutcome::AuthorizationAccepted) => {
                self.authorization_accepted = true;
                control_wrote_terminal = true;
            }
            // Candidate отвергнут до commit (Failed) либо cancellation выиграла (Cancelled):
            // terminal тоже уже записан. AlreadyTerminal — дубликат control без эффекта.
            ControlPoll::Outcome(
                MediaInstallControlOutcome::AuthorizationRejectedBeforeCommit
                | MediaInstallControlOutcome::CancellationAccepted
                | MediaInstallControlOutcome::AlreadyTerminal,
            ) => control_wrote_terminal = true,
            ControlPoll::Outcome(
                outcome @ (MediaInstallControlOutcome::NotReady
                | MediaInstallControlOutcome::StaleRequest),
            ) => return InstallPoll::Failed(InstallError::ControlRejected(outcome)),
            ControlPoll::Absent | ControlPoll::Pending => {}
        }
        // Terminal мог появиться между первым poll и control poll.
        if control_wrote_terminal && self.terminal.is_none() {
            self.terminal = self.owner.take_completion();
        }
        // Rejected/Cancelled/AlreadyTerminal без terminal нарушают контракт donor:
        // молча ждать нельзя (candidate завис бы), ошибка видна caller-у.
        if control_wrote_terminal && !self.authorization_accepted && self.terminal.is_none() {
            return InstallPoll::Failed(InstallError::Protocol(
                "control outcome without terminal record",
            ));
        }
        if self.authorization_accepted
            && !matches!(
                self.terminal,
                Some(MediaInstallCompletion::Installed { .. })
            )
        {
            return InstallPoll::Failed(InstallError::Protocol(
                "accepted authorization without Installed",
            ));
        }
        if let Some(completion) = self.terminal.take() {
            if let Some(error) = self.resource_failure.take() {
                // Resource failure была ДО authorization; terminal cancellation
                // подтверждает, что decoder half больше не работает.
                if matches!(completion, MediaInstallCompletion::Installed { .. }) {
                    self.terminal = Some(completion);
                    return InstallPoll::Failed(InstallError::Protocol(
                        "resource failure after Installed",
                    ));
                }
                return InstallPoll::Aborted(error);
            }
            return InstallPoll::Completed(completion);
        }
        if let Some(error) = &self.resource_failure {
            let saved_error = error.clone();
            if !self.failure_cancel_sent {
                match self.cancel(MediaInstallCancellationCause::LifecycleSuspended) {
                    Ok(()) => self.failure_cancel_sent = true,
                    Err(InstallError::QueueFull | InstallError::ControlPending) => {
                        return InstallPoll::Pending;
                    }
                    Err(_) => return InstallPoll::Failed(saved_error),
                }
            }
            return InstallPoll::Pending;
        }
        // Enqueue authorization закрепляет app resource bundle. Его дальнейшая
        // судьба определяется owner terminal, а не повторной preparation.
        if self.authorization_sent {
            return InstallPoll::Pending;
        }
        if let Some(phase) = self.owner.take_phase() {
            match phase {
                MediaInstallPhase::ReadyToCommit { request_id }
                    if request_id == self.owner.request() =>
                {
                    self.player_ready = true
                }
                _ => {
                    return InstallPoll::Failed(InstallError::Protocol(
                        "unexpected position preparation phase",
                    ));
                }
            }
        }
        // Resource owner может обслуживать app half, пока worker готовит свой.
        match self.resources.try_prepare_commit(self.owner.request()) {
            Ok(ResourceReadiness::Ready) if self.player_ready && !self.ready => {
                self.ready = true;
                InstallPoll::ReadyToCommit
            }
            Ok(_) => InstallPoll::Pending,
            Err(error) => {
                self.resource_failure = Some(error);
                InstallPoll::Pending
            }
        }
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        if !self.ready || self.resource_failure.is_some() {
            return Err(InstallError::Protocol("resources are not ready for commit"));
        }
        // Между Ready и нажатием commit renderer generation могла измениться.
        // Повторная валидация принадлежит resource owner, а не host fields.
        match self.resources.try_prepare_commit(self.owner.request())? {
            ResourceReadiness::Pending => {
                return Err(InstallError::Protocol("resources lost commit readiness"));
            }
            ResourceReadiness::Ready => {}
        }
        self.owner.authorize()?;
        self.authorization_sent = true;
        Ok(())
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError> {
        self.owner.cancel(cause)
    }
    fn into_executor(self: Box<Self>, source: SourceIdentity) -> E {
        self.resources.commit(source)
    }
}

#[cfg(test)]
#[path = "tests/receipt_race.rs"]
mod receipt_race;
