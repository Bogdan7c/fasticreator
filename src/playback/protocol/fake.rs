//! Управляемый исполнитель: admission не исполняет команду автоматически.
//! Тест решает когда owner заберёт команду и в каком порядке опубликует события.
use super::*;
use std::{collections::VecDeque, num::NonZeroUsize};

#[derive(Debug, Clone, PartialEq)]
pub enum FakeAvailability {
    Active,
    Absent,
    Disconnected,
    Fatal(PlayerError),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishError {
    QueueFull,
    UnknownScheduledEvent,
}
/// Ошибка публикации возвращает payload: fake тоже не теряет release obligation.
/// Отдаётся в `Box`, чтобы `Err`-ветка `Result` не раздувала возвращаемое значение.
pub struct PublishFailure<Event> {
    pub reason: PublishError,
    pub event: Event,
}
enum Publication<Frame> {
    Stream(PlaybackEvent<Frame>),
    Worker(WorkerEvent),
}
pub struct ControllableExecutor<Frame> {
    capacity: usize,
    commands: VecDeque<CommandEnvelope>,
    scheduled: Vec<Publication<Frame>>,
    ready: VecDeque<Publication<Frame>>,
    availability: FakeAvailability,
    wake: WakeHook,
}
impl<Frame> ControllableExecutor<Frame> {
    pub fn new(capacity: NonZeroUsize, wake: WakeHook) -> Self {
        Self {
            capacity: capacity.get(),
            commands: VecDeque::new(),
            scheduled: Vec::new(),
            ready: VecDeque::new(),
            availability: FakeAvailability::Active,
            wake,
        }
    }
    pub fn set_availability(&mut self, availability: FakeAvailability) {
        self.availability = availability;
        self.wake.wake();
    }
    /// Освобождение command capacity будит host для retry последнего намерения.
    pub fn take_command(&mut self) -> Option<CommandEnvelope> {
        let command = self.commands.pop_front();
        if command.is_some() {
            self.wake.wake();
        }
        command
    }
    pub fn schedule(
        &mut self,
        event: PlaybackEvent<Frame>,
    ) -> Result<(), Box<PublishFailure<PlaybackEvent<Frame>>>> {
        if self.scheduled.len() + self.ready.len() >= self.capacity {
            return Err(Box::new(PublishFailure {
                reason: PublishError::QueueFull,
                event,
            }));
        }
        self.scheduled.push(Publication::Stream(event));
        Ok(())
    }
    /// Worker event сохраняет ту же bounded очередь и возвращается при переполнении.
    pub fn schedule_worker_event(
        &mut self,
        event: WorkerEvent,
    ) -> Result<(), Box<PublishFailure<WorkerEvent>>> {
        if self.scheduled.len() + self.ready.len() >= self.capacity {
            return Err(Box::new(PublishFailure {
                reason: PublishError::QueueFull,
                event,
            }));
        }
        self.scheduled.push(Publication::Worker(event));
        Ok(())
    }
    /// Индекс разрешает delayed/reordered/stale/duplicate публикации без sleep.
    pub fn publish_scheduled(&mut self, index: usize) -> Result<(), PublishError> {
        if index >= self.scheduled.len() {
            return Err(PublishError::UnknownScheduledEvent);
        }
        self.ready.push_back(self.scheduled.remove(index));
        self.wake.wake();
        Ok(())
    }
}
impl<Frame> PlaybackExecutor for ControllableExecutor<Frame> {
    type Frame = Frame;
    fn set_wake_hook(&mut self, wake: WakeHook) {
        self.wake = wake;
        // Новый listener должен увидеть уже готовую работу без следующего внешнего input.
        if !self.ready.is_empty()
            || matches!(
                self.availability,
                FakeAvailability::Disconnected | FakeAvailability::Fatal(_)
            )
        {
            self.wake.wake();
        }
    }
    fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        match &self.availability {
            FakeAvailability::Absent => return SubmitOutcome::Absent,
            FakeAvailability::Disconnected => return SubmitOutcome::Disconnected(command),
            FakeAvailability::Fatal(error) => {
                return SubmitOutcome::Fatal {
                    command,
                    error: error.clone(),
                };
            }
            FakeAvailability::Active => {}
        }
        if self.commands.back() == Some(&command) {
            return SubmitOutcome::NoOp;
        }
        if self.commands.len() >= self.capacity {
            return SubmitOutcome::QueueFull(command);
        }
        self.commands.push_back(command);
        SubmitOutcome::Accepted
    }
    fn try_next_event(&mut self) -> PollEvent<Frame> {
        // Уже опубликованное terminal событие отдаётся до disconnect/fatal transport.
        if let Some(event) = self.ready.pop_front() {
            self.wake.wake();
            return match event {
                Publication::Stream(event) => PollEvent::Event(event),
                Publication::Worker(event) => PollEvent::Worker(event),
            };
        }
        match &self.availability {
            FakeAvailability::Disconnected => PollEvent::Disconnected,
            FakeAvailability::Fatal(error) => PollEvent::Fatal(error.clone()),
            _ => PollEvent::Idle,
        }
    }
}
