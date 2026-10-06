//! Orchestration монтажных instances. Здесь нет decoder queues, mixer или compositor.
//! Каждый clip получает отдельный lifecycle; повторное использование workers запрещено.
mod orchestration;
mod transport;
use crate::playback::adapter::{ClockNotification, ExternalClockObserver};
use crate::{
    model::ids::ClipId,
    playback::{
        adapter::{
            HostEvent, InstallError, InstallStage, PlaybackAdapter, SourceFactory, SourcePoll,
            WorkerSessions,
            capacity::PhysicalCapacity,
            lifecycle::{LifecycleEvent, PlaybackLifecycle, RetirementOwner},
        },
        audio::{AudioError, CommonAudioOutput, InputPort, OutputTransport, SourceAudioInputs},
        clock::{ClockError, ClockSnapshot, ClockState, MonotonicTime, ProjectClock},
        plan::{PlaybackPlan, active::ActiveInstance},
        protocol::*,
        source_clock::SourceClockBridge,
    },
};
use player_core::{ExactMediaTransportAction, ExternalPresentationClock, PlaybackIntent};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

/// Composition root обязан подключить переданный clock к worker в External mode.
/// create собирает только factory: физическая работа начинается в prepare с permit.
/// Initial source target берётся из bridge при install, а не из нулевого local clock.
/// Полный owned план фабрика получает позднее через SourceRequest; port — вход
/// общего выхода, а не разрешение создавать самостоятельный audio master.
pub trait InstanceFactories {
    type Factory: SourceFactory;
    fn create(
        &mut self,
        clip: ClipId,
        clock: Arc<dyn ExternalPresentationClock>,
        audio: Option<InputPort>,
    ) -> Result<Self::Factory, InstallError>;
}
type Executor<B> = <<B as InstanceFactories>::Factory as SourceFactory>::Executor;
struct Instance<F: SourceFactory>
where
    F::Executor: RetirementOwner,
{
    lifecycle: PlaybackLifecycle<F>,
    retiring: bool,
    audio: Option<InputPort>,
    transport: Option<ClockState>,
    eof: bool,
    authorization: Option<crate::playback::adapter::InstallKey>,
    authorization_blocked: bool,
    observed_clock: Option<ClockSnapshot>,
    clock_blocked: Option<ClockNotification>,
}
/// Один bounded poll на instance за turn; caller видит все ошибки admission/control.
pub enum SchedulerEvent<E: RetirementOwner> {
    Admission {
        clip: ClipId,
        result: Result<(), InstallError>,
    },
    Lifecycle {
        clip: ClipId,
        event: LifecycleEvent<E>,
    },
    Control {
        clip: ClipId,
        outcome: crate::playback::adapter::ControlResult,
    },
    Transport {
        clip: ClipId,
        outcome: SubmitOutcome,
    },
    Audio {
        clip: ClipId,
        error: AudioError,
    },
    Output(Result<(), AudioError>),
    ClockWake {
        clip: ClipId,
        outcome: ClockNotification,
    },
}
#[derive(Debug)]
pub enum SchedulerError {
    Clock(ClockError),
    PoisonedClock,
    InvalidCapacity,
    IdentityExhausted,
}
/// Ordered descriptors сохраняют весь creative plan на следующей границе.
/// Отсутствие source означает ожидание capacity/installation либо явную ошибку,
/// а не молчаливый пропуск элемента из композиции.
pub struct Contribution<'a> {
    pub instance: ActiveInstance<'a>,
    pub source: Option<SourceIdentity>,
    pub audio: Option<InputPort>,
    pub source_eof: bool,
    pub failure: Option<&'a InstallError>,
}
pub struct Schedule<'a> {
    pub plan: &'a PlaybackPlan,
    pub clock: ClockSnapshot,
    pub visual: Vec<Contribution<'a>>,
    pub audio: Vec<Contribution<'a>>,
}
pub struct ProjectScheduler<B: InstanceFactories, T: MonotonicTime>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
{
    factories: B,
    identity: PlanIdentity,
    plan: Arc<PlaybackPlan>,
    clock: Arc<Mutex<ProjectClock<T>>>,
    capacity: PhysicalCapacity,
    sessions: WorkerSessions,
    wake: WakeHook,
    commands: IdentitySequence<CommandId>,
    instances: BTreeMap<ClipId, Instance<B::Factory>>,
    failures: BTreeMap<ClipId, InstallError>,
    closing_ports: BTreeMap<ClipId, InputPort>,
    output_stopped: bool,
    retire_requested: bool,
    audio_epoch: Option<crate::playback::audio::AudioEpoch>,
    pending_audio_reset: Option<transport::AudioReset>,
}
impl<B: InstanceFactories, T: MonotonicTime + Send + 'static> ProjectScheduler<B, T>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
{
    pub fn new(
        factories: B,
        identity: PlanIdentity,
        plan: Arc<PlaybackPlan>,
        clock: Arc<Mutex<ProjectClock<T>>>,
        limit: NonZeroUsize,
        wake: WakeHook,
    ) -> Result<Self, SchedulerError> {
        if limit.get() < 2 {
            return Err(SchedulerError::InvalidCapacity);
        }
        Ok(Self {
            factories,
            identity,
            plan,
            clock,
            capacity: PhysicalCapacity::new(limit, wake.clone()),
            sessions: WorkerSessions::default(),
            wake,
            commands: IdentitySequence::default(),
            instances: BTreeMap::new(),
            failures: BTreeMap::new(),
            closing_ports: BTreeMap::new(),
            output_stopped: false,
            retire_requested: false,
            audio_epoch: None,
            pending_audio_reset: None,
        })
    }
    /// Остановка instances при замене fixed plan/shutdown. Общие часы и output
    /// останавливает project owner; этот метод не меняет соседний master clock.
    /// Caller сохраняет scheduler и вызывает tick/poll_cleanup до is_drained.
    pub fn retire_all_sources(&mut self) {
        self.retire_requested = true;
        // Retired scheduler не должен восстановить Playing выход отложенным reset.
        // Общий stop по-прежнему выполняет project owner.
        self.pending_audio_reset = None;
        let clips: Vec<_> = self.instances.keys().copied().collect();
        for clip in clips {
            self.retire_instance(clip);
        }
    }
    pub fn is_drained(&self) -> bool {
        self.retire_requested
            && self.instances.is_empty()
            && self.closing_ports.is_empty()
            && self.capacity.occupied() == 0
    }
    pub fn physical_capacity(&self) -> PhysicalCapacity {
        self.capacity.clone()
    }
    fn snapshot(&self) -> Result<ClockSnapshot, SchedulerError> {
        self.clock
            .lock()
            .map_err(|_| SchedulerError::PoisonedClock)?
            .snapshot()
            .map_err(SchedulerError::Clock)
    }
    /// Не делает seek на UI tick. Bridge каждого worker читает один ProjectClock.
    /// EOF отдельного source остаётся локальным до конца clip interval.
    pub fn tick(
        &mut self,
        audio: &mut (impl SourceAudioInputs + CommonAudioOutput),
    ) -> Result<Vec<SchedulerEvent<Executor<B>>>, SchedulerError> {
        self.reset_audio_if_needed(audio)?;
        let (snapshot, audio_epoch) = {
            let mut clock = self
                .clock
                .lock()
                .map_err(|_| SchedulerError::PoisonedClock)?;
            let epoch = clock.audio_epoch();
            let snapshot = if epoch.is_some() {
                clock.poll_audio(audio).map_err(SchedulerError::Clock)?
            } else {
                clock.snapshot().map_err(SchedulerError::Clock)?
            };
            (snapshot, epoch)
        };
        // start_epoch очищает все старые input ports. Без явного rebind contract
        // безопаснее retire старые instances и открыть новые, чем переиспользовать
        // worker с недействительным audio input. Physical budget сохраняется.
        if self.audio_epoch != audio_epoch {
            let clips: Vec<_> = self.instances.keys().copied().collect();
            for clip in clips {
                self.retire_instance(clip);
            }
            self.audio_epoch = audio_epoch;
        }
        let mut visual: Vec<_> = self
            .plan
            .active_visual_at(snapshot.position.time())
            .map(|i| i.clip().id())
            .collect();
        let mut sound: Vec<_> = self
            .plan
            .active_audio_at(snapshot.position.time())
            .map(|i| i.clip().id())
            .collect();
        if self.retire_requested {
            visual.clear();
            sound.clear();
        }
        let desired: BTreeSet<_> = visual.iter().chain(&sound).copied().collect();
        let mut events = Vec::new();
        self.reconcile(&desired, audio, &mut events);
        if snapshot.state == ClockState::Ended && !self.output_stopped {
            let result = audio.set_transport(OutputTransport::Stopped);
            self.output_stopped = matches!(result, Ok(()) | Err(AudioError::Absent));
            events.push(SchedulerEvent::Output(result));
        } else if snapshot.state != ClockState::Ended {
            self.output_stopped = false;
        }
        self.admit(visual, &sound, audio, &mut events);
        self.poll_instances(Some(snapshot.state), &mut events)?;
        let audio_clock = audio_epoch.is_some();
        for (&clip, instance) in &mut self.instances {
            let changed = instance.observed_clock.is_none_or(|old| {
                old.state != snapshot.state || (audio_clock && old.position != snapshot.position)
            });
            if !instance.retiring
                && instance.clock_blocked.is_none()
                && changed
                && instance.lifecycle.current_source().is_some()
            {
                let outcome = instance.lifecycle.notify_clock_changed();
                match outcome {
                    ClockNotification::Accepted => instance.observed_clock = Some(snapshot),
                    ClockNotification::Full | ClockNotification::Disconnected => {
                        instance.clock_blocked = Some(outcome)
                    }
                    ClockNotification::Absent => {}
                }
                events.push(SchedulerEvent::ClockWake { clip, outcome });
            }
        }
        Ok(events)
    }
    /// Frame routing только для ещё активного instance. Retired late events
    /// drain-ятся lifecycle и не могут заменить поверхность нового clip.
    pub fn poll_source(
        &mut self,
        clip: ClipId,
    ) -> Result<SourcePoll<<Executor<B> as PlaybackExecutor>::Frame>, SchedulerError> {
        let snapshot = self.snapshot()?;
        let active = self
            .plan
            .active_visual_at(snapshot.position.time())
            .chain(self.plan.active_audio_at(snapshot.position.time()))
            .any(|i| i.clip().id() == clip);
        if self.retire_requested || !active {
            self.retire_instance(clip);
            return Ok(SourcePoll::Idle);
        }
        let Some(instance) = self.instances.get_mut(&clip).filter(|i| !i.retiring) else {
            return Ok(SourcePoll::Idle);
        };
        let event = instance.lifecycle.try_next_source_event();
        if matches!(
            &event,
            SourcePoll::Worker(WorkerEvent {
                body: WorkerEventBody::CapacityAvailable,
                ..
            })
        ) {
            if instance.clock_blocked == Some(ClockNotification::Full) {
                instance.clock_blocked = None;
            }
        }
        if matches!(
            &event,
            SourcePoll::Stream(
                crate::playback::protocol::stream::EventAcceptance::Accepted(PlaybackEvent {
                    body: EventBody::Terminal(StreamTerminal::SourceEof),
                    ..
                })
            ) | SourcePoll::Worker(WorkerEvent {
                body: WorkerEventBody::Terminal(StreamTerminal::SourceEof),
                ..
            })
        ) {
            instance.eof = true;
        }
        Ok(event)
    }
    /// Cleanup продолжает работать при ошибке clock и без новых media requests.
    pub fn poll_cleanup(
        &mut self,
        audio: &mut impl SourceAudioInputs,
    ) -> Result<Vec<SchedulerEvent<Executor<B>>>, SchedulerError> {
        let mut events = Vec::new();
        self.close_ports(audio, &mut events);
        self.poll_instances(None, &mut events)?;
        Ok(events)
    }
    /// Явное capacity событие разрешает повторить factory admission; fatal не retry-ится.
    pub fn notify_capacity_available(&mut self) {
        self.failures
            .retain(|_, error| *error != InstallError::QueueFull);
        for instance in self.instances.values_mut().filter(|i| !i.retiring) {
            instance.lifecycle.notify_capacity_available();
            instance.authorization_blocked = false;
            if instance.clock_blocked == Some(ClockNotification::Full) {
                instance.clock_blocked = None;
            }
        }
    }
    /// Owner вызывает при Seek/смене audio epoch, даже если transport state прежний.
    /// Обычное monotonic продвижение будится deadline-ами worker-а, не UI ticks.
    pub fn notify_clock_changed(&mut self) {
        for instance in self.instances.values_mut().filter(|i| !i.retiring) {
            instance.observed_clock = None;
        }
    }
    fn contribution<'a>(&'a self, instance: ActiveInstance<'a>) -> Contribution<'a> {
        let clip = instance.clip().id();
        let runtime = self.instances.get(&clip).filter(|i| !i.retiring);
        Contribution {
            instance,
            source: runtime.and_then(|i| i.lifecycle.current_source()),
            audio: runtime.and_then(|i| i.audio),
            source_eof: runtime.is_some_and(|i| i.eof),
            failure: self.failures.get(&clip),
        }
    }
    pub fn schedule(&self) -> Result<Schedule<'_>, SchedulerError> {
        let clock = self.snapshot()?;
        Ok(Schedule {
            plan: &self.plan,
            clock,
            visual: self
                .plan
                .active_visual_at(clock.position.time())
                .filter(|_| !self.retire_requested)
                .map(|instance| self.contribution(instance))
                .collect(),
            audio: self
                .plan
                .active_audio_at(clock.position.time())
                .filter(|_| !self.retire_requested)
                .map(|instance| self.contribution(instance))
                .collect(),
        })
    }
}
#[cfg(test)]
mod tests;
