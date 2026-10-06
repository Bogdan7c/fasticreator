//! Latest intent хранится отдельно от admitted работы. QueueFull не теряет цель;
//! fatal/disconnect завершают retry, acknowledgement не возвращает старую цель.
use super::*;

pub(super) struct DesiredSource {
    pub plan: PlanIdentity,
    pub snapshot: Arc<PlaybackPlan>,
    pub clip: ClipId,
    pub occupied_when_full: usize,
}
#[derive(Default)]
pub(super) struct LatestCommands {
    transport: Option<CommandEnvelope>,
    seek: Option<CommandEnvelope>,
    ready: bool,
}
impl LatestCommands {
    pub fn remember(&mut self, command: CommandEnvelope, outcome: &SubmitOutcome) {
        if matches!(
            outcome,
            SubmitOutcome::Disconnected(_) | SubmitOutcome::Fatal { .. }
        ) {
            *self = Self::default();
            return;
        }
        let slot = match command.command {
            PlaybackCommand::Transport { .. } => &mut self.transport,
            PlaybackCommand::Seek { .. } => &mut self.seek,
            _ => return,
        };
        *slot = matches!(outcome, SubmitOutcome::QueueFull(_)).then_some(command);
        if matches!(outcome, SubmitOutcome::QueueFull(_)) {
            self.ready = false;
        }
    }
    pub fn capacity_available(&mut self) {
        self.ready = true;
    }
    pub fn take_ready(&mut self) -> Option<CommandEnvelope> {
        if !self.ready {
            return None;
        }
        let next = self.transport.take().or_else(|| self.seek.take());
        self.ready = self.transport.is_some() || self.seek.is_some();
        next
    }
    pub fn pending_count(&self) -> usize {
        usize::from(self.transport.is_some()) + usize::from(self.seek.is_some())
    }
}
impl<F: SourceFactory> PlaybackLifecycle<F>
where
    F::Executor: RetirementOwner,
{
    /// Poll после wake/drain выполняет bounded retry. Результат виден caller;
    /// никакие clock/document/seek-acceptance состояния здесь не меняются.
    pub(super) fn poll_retry(&mut self) -> Option<LifecycleEvent<F::Executor>> {
        if let Some(command) = self.latest_commands.take_ready() {
            let outcome = self.adapter.try_submit_current(command);
            self.latest_commands.remember(command, &outcome);
            return Some(LifecycleEvent::CommandRetry { command, outcome });
        }
        let desired = self.latest_source.as_ref()?;
        if self.adapter.physical_capacity().occupied() >= desired.occupied_when_full {
            return None;
        }
        let desired = self.latest_source.take().expect("checked above");
        let outcome = self.prepare_source(desired.plan, desired.snapshot, desired.clip);
        Some(LifecycleEvent::SourceRetry(outcome))
    }
    /// Уведомление — разрешение одной попытки, а не обещание свободной очереди.
    pub fn notify_capacity_available(&mut self) {
        self.latest_commands.capacity_available();
        if let Some(desired) = &mut self.latest_source {
            desired.occupied_when_full = usize::MAX;
        }
    }
    pub fn pending_command_count(&self) -> usize {
        self.latest_commands.pending_count()
    }
}
