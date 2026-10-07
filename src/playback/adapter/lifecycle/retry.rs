//! Latest intent хранится отдельно от admitted работы. QueueFull не теряет цель;
//! fatal/disconnect завершают retry, acknowledgement не возвращает старую цель.
use super::*;

/// Когда отложенное намерение установки (после QueueFull) можно пробовать снова.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RetryGate {
    /// Все физические слоты были заняты: ждём, пока занятых станет меньше `limit`.
    UntilSlotFrees { limit: usize },
    /// QueueFull вернула сама factory: слот не при чём, ждём явного capacity event.
    UntilCapacityEvent,
    /// Capacity event получен: следующая попытка разрешена независимо от слотов.
    Open,
}
impl RetryGate {
    /// Снимок занятости берётся ДО admission: так закрыта гонка release/wake.
    pub fn after_queue_full(occupied_before: usize, limit: usize) -> Self {
        if occupied_before >= limit {
            Self::UntilSlotFrees { limit }
        } else {
            Self::UntilCapacityEvent
        }
    }
    pub fn is_open(self, occupied_now: usize) -> bool {
        match self {
            Self::UntilSlotFrees { limit } => occupied_now < limit,
            Self::UntilCapacityEvent => false,
            Self::Open => true,
        }
    }
}
pub(super) struct DesiredSource {
    pub plan: PlanIdentity,
    pub snapshot: Arc<PlaybackPlan>,
    pub clip: ClipId,
    pub gate: RetryGate,
}
/// Удержанная команда и её порядковый номер: retry повторяет порядок отправки.
struct Stored {
    order: u64,
    command: CommandEnvelope,
}
#[derive(Default)]
pub(super) struct LatestCommands {
    transport: Option<Stored>,
    seek: Option<Stored>,
    /// Следующий порядковый номер удерживаемой команды.
    next_order: u64,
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
        if matches!(outcome, SubmitOutcome::QueueFull(_)) {
            *slot = Some(Stored {
                order: self.next_order,
                command,
            });
            self.next_order += 1;
            self.ready = false;
        } else {
            *slot = None;
        }
    }
    pub fn capacity_available(&mut self) {
        self.ready = true;
    }
    pub fn take_ready(&mut self) -> Option<CommandEnvelope> {
        if !self.ready {
            return None;
        }
        // Порядок отправки сохраняется: Seek(QueueFull) затем Play(QueueFull) повторяются
        // как seek -> play, иначе воспроизведение возобновилось бы со старой позиции.
        let transport_first = match (&self.transport, &self.seek) {
            (Some(transport), Some(seek)) => transport.order < seek.order,
            (Some(_), None) => true,
            _ => false,
        };
        let next = if transport_first {
            self.transport.take()
        } else {
            self.seek.take().or_else(|| self.transport.take())
        }
        .map(|stored| stored.command);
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
        if !desired
            .gate
            .is_open(self.adapter.physical_capacity().occupied())
        {
            return None;
        }
        let desired = self.latest_source.take()?;
        let outcome = self.prepare_source(desired.plan, desired.snapshot, desired.clip);
        Some(LifecycleEvent::SourceRetry(outcome))
    }
    /// Уведомление — разрешение одной попытки, а не обещание свободной очереди.
    pub fn notify_capacity_available(&mut self) {
        self.latest_commands.capacity_available();
        if let Some(desired) = &mut self.latest_source {
            desired.gate = RetryGate::Open;
        }
    }
    pub fn pending_command_count(&self) -> usize {
        self.latest_commands.pending_count()
    }
}
