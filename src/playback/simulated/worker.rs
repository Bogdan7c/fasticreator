//! Один simulated worker следует external clock; своих transport-часов нет.
use super::{
    image::{coverage, error, frame},
    *,
};
use crate::{
    media::{FrameImage, FrameOrigin},
    model::time::{TICKS_PER_SECOND, Time},
    playback::{
        adapter::{
            capacity::PhysicalWorkPermit,
            lifecycle::{ReleasePoll, RetirementOwner},
            *,
        },
        plan::PlaybackPlan,
        protocol::*,
        streaming::PresentationPayload,
        time::{ClipTimeMapping, FrameCoverage, FrameTimestamp, SourceTime},
    },
};
use player_core::{ExternalPresentationClock, *};
use std::{
    collections::VecDeque,
    num::NonZeroU64,
    time::{Duration, Instant},
};

pub struct SyntheticFrame(pub FrameImage);
impl PresentationPayload for SyntheticFrame {
    fn origin(&self) -> FrameOrigin {
        self.0.origin()
    }
}
pub struct Worker {
    source: SourceIdentity,
    plan: Arc<PlaybackPlan>,
    mapping: ClipTimeMapping,
    project_start: Time,
    visual: bool,
    clock: Arc<dyn ExternalPresentationClock>,
    control: SimulationControl,
    epoch: SeekEpoch,
    sequences: IdentitySequence<FrameSequence>,
    events: VecDeque<PlaybackEvent<SyntheticFrame>>,
    last: Option<(SeekEpoch, Time)>,
    leases: usize,
    stopped: bool,
    _work: PhysicalWorkPermit,
    command_capacity: NonZeroUsize,
    capacity_waiter: bool,
}
impl Worker {
    pub(super) fn new(
        source: SourceIdentity,
        plan: Arc<PlaybackPlan>,
        clock: Arc<dyn ExternalPresentationClock>,
        control: SimulationControl,
        work: PhysicalWorkPermit,
        command_capacity: NonZeroUsize,
    ) -> Self {
        let clip = plan
            .visual()
            .tracks()
            .iter()
            .chain(plan.audio().tracks())
            .flat_map(|t| t.clips())
            .find(|c| c.id() == source.clip)
            .expect("factory received plan clip");
        let mapping = clip.time_mapping();
        let project_start = clip.timeline().start();
        let visual = plan
            .visual()
            .tracks()
            .iter()
            .flat_map(|t| t.clips())
            .any(|c| c.id() == source.clip);
        Self {
            source,
            plan,
            mapping,
            project_start,
            visual,
            clock,
            control,
            epoch: SeekEpoch::Initial,
            sequences: IdentitySequence::default(),
            events: VecDeque::new(),
            last: None,
            leases: 0,
            stopped: false,
            _work: work,
            command_capacity,
            capacity_waiter: false,
        }
    }
    fn produce(&mut self) -> Result<Option<PlaybackEvent<SyntheticFrame>>, PlayerError> {
        if self.stopped || !self.visual || self.control.scenario() == Scenario::Pending {
            return Ok(None);
        }
        if matches!(
            self.control.scenario(),
            Scenario::Failed | Scenario::Unsupported
        ) {
            return Err(error(self.control.scenario()));
        }
        let unavailable = {
            let controls = self.control.0.lock().expect("simulation control");
            self.plan
                .visual()
                .tracks()
                .iter()
                .chain(self.plan.audio().tracks())
                .flat_map(|t| t.clips())
                .find(|c| c.id() == self.source.clip)
                .is_some_and(|c| match c.content() {
                    crate::model::project::ClipContent::Media(media) => {
                        controls.offline.contains(media)
                    }
                    _ => false,
                })
        };
        if unavailable {
            return Err(error("offline source"));
        }
        let position = self.clock.position_at(Instant::now())?.source_position;
        // Duration потерял долю наносекунды при bridge conversion; ближайший тик
        // восстанавливает CFR boundary без ложного предыдущего кадра.
        let ticks = i64::try_from(
            (position.as_nanos() * TICKS_PER_SECOND as u128 + 500_000_000) / 1_000_000_000,
        )
        .map_err(error)?;
        let (start, end) = coverage(&self.plan, Time::from_ticks(ticks))?;
        if self.last == Some((self.epoch, start)) {
            return Ok(None);
        }
        let source_at = SourceTime::new(start);
        let shown = self.mapping.project_at(source_at).map_err(error)?;
        // CFR PTS может предшествовать trim. Синтетическая composition берётся
        // не раньше входа клипа; metadata всё равно сохраняет actual PTS/preroll.
        let sampling =
            crate::playback::time::ProjectTime::new(shown.time().max(self.project_start));
        let payload = SyntheticFrame(frame(&self.plan, sampling)?);
        let sequence = self.sequences.issue().map_err(error)?;
        self.last = Some((self.epoch, start));
        self.leases = self
            .leases
            .checked_add(1)
            .ok_or_else(|| error("lease overflow"))?;
        self.control.0.lock().expect("simulation control").frames += 1;
        Ok(Some(PlaybackEvent {
            identity: StreamIdentity {
                source: self.source,
                seek: self.epoch,
            },
            body: EventBody::Frame(StreamFrame {
                sequence,
                timestamp: FrameTimestamp::Known(source_at),
                coverage: Some(FrameCoverage::new(source_at, SourceTime::new(end)).map_err(error)?),
                payload,
            }),
        }))
    }
}
impl PlaybackExecutor for Worker {
    type Frame = SyntheticFrame;
    fn set_wake_hook(&mut self, _: WakeHook) {}
    fn try_submit(&mut self, command: CommandEnvelope) -> SubmitOutcome {
        if self.events.len() >= self.command_capacity.get() {
            self.capacity_waiter = true;
            return SubmitOutcome::QueueFull(command);
        }
        self.control.0.lock().expect("simulation control").commands += 1;
        let outcome = match command.command {
            PlaybackCommand::Seek { source, target } if source == self.source => {
                // Сначала валидация цели: отвергнутый seek не должен менять эпоху worker-а,
                // иначе его кадры получили бы identity seek, которого adapter не принимал.
                let ticks = target.source.time().ticks();
                if ticks < 0 {
                    return SubmitOutcome::Fatal {
                        command,
                        error: error("negative simulated seek"),
                    };
                }
                let nanos = ticks as u128 * 1_000_000_000 / TICKS_PER_SECOND as u128;
                let Ok(nanos) = u64::try_from(nanos) else {
                    return SubmitOutcome::Fatal {
                        command,
                        error: error("seek overflow"),
                    };
                };
                self.epoch = SeekEpoch::Seek(target.key);
                CommandOutcome::Seek(ExactTimelineSeekOutcome::Applied {
                    request_id: TimelineSeekRequestId::new(NonZeroU64::MIN),
                    media_instance_id: self.source.media,
                    position: media_core::MediaTime::from_duration(Duration::from_nanos(nanos)),
                })
            }
            PlaybackCommand::Transport { source, .. } if source == self.source => {
                CommandOutcome::Transport(ExactMediaTransportOutcome::Applied {
                    media_instance_id: self.source.media,
                })
            }
            _ => return SubmitOutcome::Absent,
        };
        self.events.push_back(PlaybackEvent {
            identity: StreamIdentity {
                source: self.source,
                seek: self.epoch,
            },
            body: EventBody::Ack {
                command: command.id,
                outcome,
            },
        });
        SubmitOutcome::Accepted
    }
    fn try_next_event(&mut self) -> PollEvent<SyntheticFrame> {
        if self.capacity_waiter && self.events.len() < self.command_capacity.get() {
            self.capacity_waiter = false;
            return PollEvent::Worker(WorkerEvent {
                plan: self.source.plan,
                session: self.source.session,
                body: WorkerEventBody::CapacityAvailable,
            });
        }
        if let Some(event) = self.events.pop_front() {
            return PollEvent::Event(event);
        }
        match self.produce() {
            Ok(Some(event)) => PollEvent::Event(event),
            Ok(None) => PollEvent::Idle,
            Err(error) => {
                self.stopped = true;
                PollEvent::Fatal(error)
            }
        }
    }
}
impl ExternalClockObserver for Worker {
    fn notify_clock_changed(&mut self) -> ClockNotification {
        ClockNotification::Accepted
    }
}
impl RetirementOwner for Worker {
    fn poll_release(&mut self, release: InstalledMediaRelease) -> ReleasePoll {
        #[cfg(test)]
        {
            let inject = {
                let mut control = self.control.0.lock().expect("simulation control");
                self.visual && std::mem::take(&mut control.late_on_release)
            };
            if inject {
                // Настоящий payload старого owner приходит после clear/retire.
                // Счётчик leases проходит обычный produce/discard, без подделки.
                self.last = None;
                if let Some(event) = self.produce().expect("late test frame") {
                    self.events.push_back(event);
                    self.control
                        .0
                        .lock()
                        .expect("simulation control")
                        .late_queued += 1;
                }
            }
        }
        self.stopped = true;
        ReleasePoll::Outcome(InstalledMediaReleaseOutcome::Applied {
            media_instance_id: release.media_instance_id,
        })
    }
    fn poll_shutdown(&mut self) -> PlayerWorkerShutdownOutcome {
        self.stopped = true;
        PlayerWorkerShutdownOutcome::Completed {
            request: PlayerWorkerShutdownRequestOutcome::CommandAndCancellationAccepted,
        }
    }
    fn outstanding_leases(&self) -> usize {
        self.leases
    }
    fn discard_frame(&mut self, _: SyntheticFrame) -> Result<(), PlayerError> {
        self.leases = self
            .leases
            .checked_sub(1)
            .ok_or_else(|| error("unissued lease"))?;
        #[cfg(test)]
        {
            self.control.0.lock().expect("simulation control").returned += 1;
        }
        Ok(())
    }
}
