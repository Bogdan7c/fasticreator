//! Staged install simulation сохраняет те же Ready/authorize/Installed границы.
use super::*;
use crate::playback::{
    adapter::{capacity::PhysicalWorkPermit, *},
    protocol::*,
};
use player_core::{
    MediaInstallCancellationCause, MediaInstallCompletion, PlaybackIntent, PlaybackIntentRevision,
};
use std::num::NonZeroU64;
pub struct Factory {
    pub(super) clip: ClipId,
    pub(super) clock: Arc<dyn ExternalPresentationClock>,
    pub(super) control: SimulationControl,
    pub(super) command_capacity: NonZeroUsize,
}
struct Candidate {
    factory: Factory,
    request: SourceRequest,
    work: PhysicalWorkPermit,
    authorized: bool,
    ready: bool,
    cancellation: Option<MediaInstallCancellationCause>,
}
impl SourceFactory for Factory {
    type Executor = Worker;
    fn prepare(
        &mut self,
        request: SourceRequest,
        work: PhysicalWorkPermit,
        _: WakeHook,
    ) -> Result<Box<dyn SourcePreparation<Worker>>, InstallError> {
        if self.control.scenario() == Scenario::Offline {
            return Err(InstallError::AbsentResource);
        }
        Ok(Box::new(Candidate {
            factory: Factory {
                clip: self.clip,
                clock: self.clock.clone(),
                control: self.control.clone(),
                command_capacity: self.command_capacity,
            },
            request,
            work,
            authorized: false,
            ready: false,
            cancellation: None,
        }))
    }
}
impl SourcePreparation<Worker> for Candidate {
    fn try_prepare(&mut self) -> PreparationPoll<Worker> {
        if let Some(cause) = self.cancellation {
            return PreparationPoll::Cancelled(cause);
        }
        PreparationPoll::Prepared(Box::new(Candidate {
            factory: Factory {
                clip: self.factory.clip,
                clock: self.factory.clock.clone(),
                control: self.factory.control.clone(),
                command_capacity: self.factory.command_capacity,
            },
            request: self.request.clone(),
            work: self.work.clone(),
            authorized: false,
            ready: false,
            cancellation: None,
        }))
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) {
        self.cancellation = Some(cause);
    }
}
impl PreparedSource<Worker> for Candidate {
    fn assemble(self: Box<Self>) -> Result<Box<dyn StagedInstall<Worker>>, InstallError> {
        Ok(self)
    }
}
impl StagedInstall<Worker> for Candidate {
    fn try_next_install(&mut self) -> InstallPoll {
        if let Some(cause) = self.cancellation {
            return InstallPoll::Completed(MediaInstallCompletion::Cancelled {
                request_id: self.request.install,
                cause,
            });
        }
        if !self.authorized {
            if self.ready {
                return InstallPoll::Pending;
            }
            self.ready = true;
            return InstallPoll::ReadyToCommit;
        }
        InstallPoll::Completed(MediaInstallCompletion::Installed {
            request_id: self.request.install,
            media_instance_id: MediaInstanceId::from_non_zero(NonZeroU64::new(1).unwrap()),
            applied_intent_revision: PlaybackIntentRevision::INITIAL,
            applied_intent: PlaybackIntent::StartPaused,
        })
    }
    fn authorize(&mut self) -> Result<(), InstallError> {
        self.authorized = true;
        Ok(())
    }
    fn cancel(&mut self, cause: MediaInstallCancellationCause) -> Result<(), InstallError> {
        self.cancellation = Some(cause);
        Ok(())
    }
    fn into_executor(self: Box<Self>, source: SourceIdentity) -> Worker {
        Worker::new(
            source,
            self.request.snapshot,
            self.factory.clock,
            self.factory.control,
            self.work,
            self.factory.command_capacity,
        )
    }
}
