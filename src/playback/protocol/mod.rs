//! Continuous playback — отдельная граница, не terminal FrameReady MediaService.
//! Enqueue, owner outcome, snapshot и presentation frame имеют разные смыслы.
pub mod fake;
pub mod identity;
pub mod receipts;
pub mod stream;
use crate::playback::{
    seek::{SeekRefusal, SeekTarget},
    time::{FrameCoverage, FrameTimestamp, ProjectTime},
};
pub use identity::*;
use player_core::{
    ExactMediaTransportAction, ExactMediaTransportOutcome, ExactTimelineSeekOutcome, PlayerError,
};
use std::sync::Arc;

/// Wake вызывается после публикации события/освобождения capacity; callback не блокирует.
pub trait PlaybackWake: Send + Sync {
    fn wake(&self);
}
pub type WakeHook = Arc<dyn PlaybackWake>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandEnvelope {
    pub id: CommandId,
    pub command: PlaybackCommand,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackCommand {
    Transport {
        source: SourceIdentity,
        action: ExactMediaTransportAction,
    },
    Seek {
        source: SourceIdentity,
        target: SeekTarget,
    },
    ReleaseInstalled {
        source: SourceIdentity,
    },
    /// Shutdown доступен до install и при отсутствии pending-запросов.
    Shutdown {
        plan: PlanIdentity,
        session: WorkerSession,
    },
}
/// Ошибка admission сохраняет команду для retry; отсутствие ресурса и no-op явные.
#[derive(Debug, Clone, PartialEq)]
pub enum SubmitOutcome {
    Accepted,
    NoOp,
    Absent,
    QueueFull(CommandEnvelope),
    Disconnected(CommandEnvelope),
    Fatal {
        command: CommandEnvelope,
        error: PlayerError,
    },
}
#[derive(Debug, Clone, PartialEq)]
pub enum PollEvent<Frame> {
    Event(PlaybackEvent<Frame>),
    Worker(WorkerEvent),
    Idle,
    Disconnected,
    Fatal(PlayerError),
}
/// Ни submit, ни drain не ждут worker/GPU. Реальные factories добавляет host S11.
pub trait PlaybackExecutor {
    type Frame;
    fn set_wake_hook(&mut self, wake: WakeHook);
    fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome;
    fn try_next_event(&mut self) -> PollEvent<Self::Frame>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum CommandOutcome {
    Transport(ExactMediaTransportOutcome),
    Seek(ExactTimelineSeekOutcome),
    Released,
    Shutdown,
    NoOp,
    Absent,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourcePlaybackState {
    Paused,
    Playing,
    Buffering,
}
/// Позиция snapshot — наблюдение worker, не master clock проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackSnapshot {
    pub sequence: SnapshotSequence,
    pub state: SourcePlaybackState,
    pub source_position: FrameTimestamp,
}
#[derive(Debug, Clone, PartialEq)]
pub struct StreamFrame<Frame> {
    pub sequence: FrameSequence,
    pub timestamp: FrameTimestamp,
    pub coverage: Option<FrameCoverage>,
    pub payload: Frame,
}
/// Source EOF не означает EOF проекта. Последний кадр остаётся у presentation owner.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamTerminal {
    SourceEof,
    Failed(PlayerError),
    Released,
    Shutdown,
}
#[derive(Debug, Clone, PartialEq)]
pub enum EventBody<Frame> {
    Ack {
        command: CommandId,
        outcome: CommandOutcome,
    },
    Snapshot(PlaybackSnapshot),
    Frame(StreamFrame<Frame>),
    SeekRefused(SeekRefusal),
    Terminal(StreamTerminal),
}
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackEvent<Frame> {
    pub identity: StreamIdentity,
    pub body: EventBody<Frame>,
}
/// Lifecycle/capacity не требуют установленного media или открытого frame stream.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkerEvent {
    pub plan: PlanIdentity,
    pub session: WorkerSession,
    pub body: WorkerEventBody,
}
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerEventBody {
    /// Уведомление разрешает retry, но не обещает успешный enqueue.
    CapacityAvailable,
    Ack {
        command: CommandId,
        outcome: CommandOutcome,
    },
    Terminal(StreamTerminal),
}
/// Отдельное событие host: окончание проекта нельзя вывести из одного SourceEof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectEnded {
    pub plan: PlanIdentity,
    pub position: ProjectTime,
}

#[cfg(test)]
mod tests;
