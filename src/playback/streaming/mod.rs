//! Выбор continuous frames по общим часам. Здесь нет UI, decode или GPU submit.
//! Payload удерживается до явного возврата исходному owner; consumer наблюдает
//! заимствованный кадр. GPU presentation добавит отдельные submit/lease границы.
mod selection;
use crate::{
    media::FrameOrigin,
    model::ids::ClipId,
    playback::{
        adapter::{
            ExternalClockObserver, SourceFactory, SourcePoll,
            lifecycle::{FrameReturn, RetirementOwner},
        },
        audio::{CommonAudioOutput, SourceAudioInputs},
        clock::{ClockSnapshot, ClockState, MonotonicTime, PresentationDeadline},
        plan::track::PlaybackClip,
        protocol::{
            stream::{EventAcceptance, RejectReason},
            *,
        },
        scheduler::{InstanceFactories, ProjectScheduler, SchedulerError, SchedulerEvent},
        seek::{SeekAcceptance, SeekError, SeekRefusal, SeekTarget},
        time::{ClipTimeMapping, FrameTimestamp, ProjectTime, SourceTime},
    },
};
use selection::RouteTarget;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

/// Происхождение сообщает producer payload, а не выбранный renderer/backend.
pub trait PresentationPayload {
    fn origin(&self) -> FrameOrigin;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMetadata {
    pub identity: StreamIdentity,
    pub sequence: FrameSequence,
    pub origin: FrameOrigin,
    pub actual_source: SourceTime,
    pub shown_project: ProjectTime,
}
pub struct PresentedFrame<F> {
    pub metadata: FrameMetadata,
    pub payload: F,
}
/// Borrow не передаёт GPU ownership и не означает фактический render/submit.
pub trait PresentationConsumer<F> {
    fn present(&mut self, frame: &PresentedFrame<F>);
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceState {
    NoFrame,
    PendingSeek(SeekTarget),
    Retained(FrameMetadata),
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekState {
    Pending(SeekTarget),
    Settled,
    Failed,
}
#[derive(Debug, Clone, PartialEq)]
pub enum DropReason {
    Late,
    UnknownTimestamp,
    MissingCoverage,
    InconsistentCoverage,
    Superseded,
    StaleTarget,
    Protocol(RejectReason),
    Seek(crate::playback::seek::IgnoredFrame),
    InvalidTime,
}
/// Возврат UnknownOwner содержит сам payload: caller обязан сохранить/исправить
/// release route. Returned(Err) уже принят executor-ом, повторного возврата нет.
pub enum PresentationEvent<F> {
    Error(StreamingError),
    Dropped {
        clip: ClipId,
        reason: DropReason,
    },
    Returned {
        source: SourceIdentity,
        outcome: FrameReturn<F>,
    },
    Source {
        clip: ClipId,
        event: SourcePoll<F>,
    },
    SeekSubmit {
        clip: ClipId,
        outcome: SubmitOutcome,
    },
    SeekFailed {
        clip: ClipId,
        reason: SeekRefusal,
    },
}
pub struct PlaybackTurn<E: RetirementOwner> {
    pub clock: ClockSnapshot,
    /// Gap относится к текущему плану; retained поверхность может существовать отдельно.
    pub gap: bool,
    pub surfaces: Vec<(ClipId, SurfaceState)>,
    /// Последний payload может оставаться на поверхности во время нового seek,
    /// failure или gap. Это независимое наблюдение, а не успешный новый frame.
    pub retained: Vec<FrameMetadata>,
    /// Control intent каждого source, включая audio без видеоповерхности.
    pub seeks: Vec<(ClipId, SeekState)>,
    pub deadline: Option<PresentationDeadline>,
    pub scheduler: Vec<SchedulerEvent<E>>,
    pub presentation: Vec<PresentationEvent<E::Frame>>,
}
#[derive(Debug)]
pub enum StreamingError {
    Scheduler(SchedulerError),
    Seek(SeekError),
}
impl From<SchedulerError> for StreamingError {
    fn from(error: SchedulerError) -> Self {
        Self::Scheduler(error)
    }
}
type Executor<B> = <<B as InstanceFactories>::Factory as SourceFactory>::Executor;
type Payload<B> = <Executor<B> as PlaybackExecutor>::Frame;
struct SourceTurn {
    clip: PlaybackClip,
    source: Option<SourceIdentity>,
    failure: Option<crate::playback::adapter::InstallError>,
}
struct Queued<F> {
    identity: StreamIdentity,
    frame: StreamFrame<F>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum SurfaceKind {
    Visual,
    Audio,
}
struct Surface<F> {
    kind: SurfaceKind,
    mapping: ClipTimeMapping,
    source: Option<SourceIdentity>,
    seek: SeekAcceptance,
    epoch: SeekEpoch,
    submit: bool,
    failed: bool,
    future: Option<Queued<F>>,
    last: Option<PresentedFrame<F>>,
}
impl<F> Surface<F> {
    fn new(clip: &PlaybackClip) -> Self {
        Self {
            kind: if clip.selected_stream()
                == crate::playback::plan::track::SelectedStream::Media(
                    crate::model::media::MediaKind::Audio,
                ) {
                SurfaceKind::Audio
            } else {
                SurfaceKind::Visual
            },
            mapping: clip.time_mapping(),
            source: None,
            seek: SeekAcceptance::default(),
            epoch: SeekEpoch::Initial,
            submit: false,
            failed: false,
            future: None,
            last: None,
        }
    }
    fn request(&mut self, clip: &PlaybackClip, at: ProjectTime) -> Result<(), SeekError> {
        let target = self.seek.request(clip, at)?;
        self.epoch = SeekEpoch::Seek(target.key);
        self.submit = true;
        self.failed = false;
        Ok(())
    }
    fn state(&self) -> SurfaceState {
        if let Some(target) = self.seek.pending() {
            SurfaceState::PendingSeek(target)
        } else if self.failed {
            SurfaceState::Failed
        } else if let Some(frame) = &self.last {
            SurfaceState::Retained(frame.metadata)
        } else {
            SurfaceState::NoFrame
        }
    }
}
/// Fixed-plan transport/presentation root. Clock и source lifecycle доступны
/// только через intent APIs scheduler. Один future и один last payload на clip;
/// bounded poll budget задаёт host. Частота UI не создаёт seek generation.
pub struct StreamingPlayback<B: InstanceFactories, T: MonotonicTime + Send + 'static>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
    Payload<B>: PresentationPayload,
{
    scheduler: ProjectScheduler<B, T>,
    surfaces: BTreeMap<ClipId, Surface<Payload<B>>>,
    polls_per_source: NonZeroUsize,
    /// События, возникшие вне turn (ошибки частичного seek); уходят в ближайший turn.
    deferred_events: Vec<PresentationEvent<Payload<B>>>,
}
impl<B: InstanceFactories, T: MonotonicTime + Send + 'static> StreamingPlayback<B, T>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
    Payload<B>: PresentationPayload,
{
    pub fn new(scheduler: ProjectScheduler<B, T>, polls_per_source: NonZeroUsize) -> Self {
        Self {
            scheduler,
            surfaces: BTreeMap::new(),
            polls_per_source,
            deferred_events: Vec::new(),
        }
    }
    pub fn play(
        &mut self,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, StreamingError> {
        Ok(self.scheduler.play(audio)?)
    }
    pub fn pause(
        &mut self,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, StreamingError> {
        Ok(self.scheduler.pause(audio)?)
    }
    pub fn notify_capacity_available(&mut self) {
        self.scheduler.notify_capacity_available();
    }
    pub fn seek(
        &mut self,
        at: ProjectTime,
        audio: &mut impl CommonAudioOutput,
    ) -> Result<ClockSnapshot, StreamingError> {
        let snapshot = self.scheduler.seek_position(at, audio)?;
        let schedule = self.scheduler.schedule()?;
        // Часы уже сдвинуты, поэтому ошибка одного clip не должна оставить остальные
        // без pending seek: обходим все, а ошибки отдаём событиями следующего turn.
        for contribution in schedule.visual.iter().chain(&schedule.audio) {
            let clip = contribution.instance.clip();
            let requested = self
                .surfaces
                .entry(clip.id())
                .or_insert_with(|| Surface::new(clip))
                .request(clip, snapshot.position);
            if let Err(error) = requested {
                self.deferred_events
                    .push(PresentationEvent::Error(StreamingError::Seek(error)));
            }
        }
        Ok(snapshot)
    }
    /// Тестовый хук: следующий seek этого clip завершится `SeekError::GenerationExhausted`.
    #[cfg(test)]
    pub(crate) fn exhaust_seek_generation_for_tests(&mut self, clip_id: ClipId) {
        let Ok(schedule) = self.scheduler.schedule() else {
            return;
        };
        for contribution in schedule.visual.iter().chain(&schedule.audio) {
            let clip = contribution.instance.clip();
            if clip.id() == clip_id {
                self.surfaces
                    .entry(clip_id)
                    .or_insert_with(|| Surface::new(clip))
                    .seek
                    .exhaust_generation_for_tests();
            }
        }
    }
    /// Явный clear возвращает last/future до lifecycle shutdown. После retire
    /// root сохраняют и вызывают turn до is_drained; Drop не является proof.
    pub fn clear(&mut self) -> Vec<PresentationEvent<Payload<B>>> {
        let mut events = std::mem::take(&mut self.deferred_events);
        for (clip, mut surface) in std::mem::take(&mut self.surfaces) {
            self.release_surface(clip, &mut surface, &mut events);
            if let Some(target) = surface.seek.pending() {
                // Ключ взят из самого pending, поэтому исход всегда Cleared.
                let _cleared_by_construction =
                    surface.seek.refuse(target.key, SeekRefusal::Cancelled);
            }
            surface.submit = false;
            surface.failed = false;
            // Счётчик seek живёт до конца root, даже после clear. Старый ответ
            // не может совпасть с новым target в той же session.
            self.surfaces.insert(clip, surface);
        }
        events
    }
    pub fn retire(&mut self) -> Vec<PresentationEvent<Payload<B>>> {
        let events = self.clear();
        self.scheduler.retire_all_sources();
        events
    }
    pub fn is_drained(&self) -> bool {
        self.surfaces
            .values()
            .all(|s| s.last.is_none() && s.future.is_none())
            && self.scheduler.is_drained()
    }
    /// Ошибка clock/audio не отменяет обязанности release/shutdown. Этот путь
    /// не читает часы и доступен после retire даже при неуспешном обычном turn.
    pub fn poll_cleanup(
        &mut self,
        audio: &mut impl SourceAudioInputs,
    ) -> Result<Vec<SchedulerEvent<Executor<B>>>, StreamingError> {
        Ok(self.scheduler.poll_cleanup(audio)?)
    }
    pub fn turn(
        &mut self,
        audio: &mut (impl CommonAudioOutput + SourceAudioInputs),
        consumer: &mut impl PresentationConsumer<Payload<B>>,
    ) -> Result<PlaybackTurn<Executor<B>>, StreamingError> {
        let scheduler = self.scheduler.tick(audio)?;
        let schedule = self.scheduler.schedule()?;
        let clock = schedule.clock;
        let visual_ids: BTreeSet<_> = schedule
            .visual
            .iter()
            .map(|c| c.instance.clip().id())
            .collect();
        let active: Vec<_> = schedule
            .visual
            .iter()
            .chain(&schedule.audio)
            .map(|c| SourceTurn {
                clip: c.instance.clip().clone(),
                source: c.source,
                failure: c.failure.cloned(),
            })
            .collect();
        let active_ids: BTreeSet<_> = active.iter().map(|c| c.clip.id()).collect();
        let mut events = std::mem::take(&mut self.deferred_events);
        // Сохраняем last на EOF/gap, но future вне clip уже не может быть показан.
        // Его owner ещё удерживается lifecycle outstanding leases до возврата.
        let inactive: Vec<_> = self
            .surfaces
            .keys()
            .filter(|id| !active_ids.contains(id))
            .copied()
            .collect();
        for clip in inactive {
            // Ключ взят из self.surfaces строкой выше; отсутствие — пропуск, не panic.
            let Some(mut surface) = self.surfaces.remove(&clip) else {
                continue;
            };
            if let Some(queued) = surface.future.take() {
                self.release(queued.identity.source, queued.frame.payload, &mut events);
            }
            if surface.seek.pending().is_some() {
                self.fail_seek(clip, &mut surface, SeekRefusal::Cancelled, &mut events);
            }
            self.surfaces.insert(clip, surface);
        }
        let mut deadline = None;
        for contribution in active {
            let id = contribution.clip.id();
            let source = contribution.source;
            let mut surface = self
                .surfaces
                .remove(&id)
                .unwrap_or_else(|| Surface::new(&contribution.clip));
            if let Err(error) =
                self.prepare_surface(&contribution, &mut surface, clock, &scheduler, &mut events)
            {
                self.surfaces.insert(id, surface);
                events.push(PresentationEvent::Error(error));
                continue;
            }
            if let Some(queued) = surface.future.take() {
                self.select(id, &mut surface, queued, clock, consumer, &mut events);
            }
            for _ in 0..self.polls_per_source.get() {
                let event = match self.scheduler.poll_source(id) {
                    Ok(event) => event,
                    Err(error) => {
                        events.push(PresentationEvent::Error(error.into()));
                        break;
                    }
                };
                if matches!(event, SourcePoll::Idle) {
                    break;
                }
                self.route(
                    RouteTarget {
                        clip: id,
                        source,
                        clock,
                    },
                    &mut surface,
                    event,
                    consumer,
                    &mut events,
                );
            }
            let future_pts = surface.future.as_ref().map(|queued| queued.frame.timestamp);
            if let Some(FrameTimestamp::Known(pts)) = future_pts {
                match surface.mapping.project_at(pts) {
                    Ok(at) => {
                        let next = match self.scheduler.presentation_deadline(at) {
                            Ok(next) => next,
                            Err(error) => {
                                self.surfaces.insert(id, surface);
                                events.push(PresentationEvent::Error(error.into()));
                                continue;
                            }
                        };
                        deadline = Some(match (deadline, next) {
                            (Some(PresentationDeadline::Due), _)
                            | (_, PresentationDeadline::Due) => PresentationDeadline::Due,
                            (
                                Some(PresentationDeadline::After(old)),
                                PresentationDeadline::After(new),
                            ) => PresentationDeadline::After(old.min(new)),
                            (Some(PresentationDeadline::After(old)), _) => {
                                PresentationDeadline::After(old)
                            }
                            (_, next) => next,
                        });
                    }
                    // PTS не проецируется в project time, значит кадр никогда не станет
                    // Due: молча держать его нельзя. Явный drop возвращает payload owner-у.
                    Err(_) => {
                        if let Some(queued) = surface.future.take() {
                            self.drop_frame(id, queued, DropReason::InvalidTime, &mut events);
                        }
                    }
                }
            }
            self.surfaces.insert(id, surface);
        }
        // После первого кадра нового active набора старые поверхности больше
        // не нужны. Иначе retained lease каждого пройденного clip навсегда
        // занимал бы physical budget и блокировал следующие источники.
        if active_ids.iter().any(|id| {
            self.surfaces.get(id).is_some_and(|s| {
                s.last
                    .as_ref()
                    .is_some_and(|f| Some(f.metadata.identity.source) == s.source)
            })
        }) {
            let inactive: Vec<_> = self
                .surfaces
                .keys()
                .filter(|id| !active_ids.contains(id))
                .copied()
                .collect();
            for clip in inactive {
                let Some(mut surface) = self.surfaces.remove(&clip) else {
                    continue;
                };
                self.release_surface(clip, &mut surface, &mut events);
                self.surfaces.insert(clip, surface);
            }
        }
        Ok(PlaybackTurn {
            clock,
            gap: visual_ids.is_empty(),
            surfaces: self
                .surfaces
                .iter()
                .filter(|(_, s)| s.kind == SurfaceKind::Visual)
                .map(|(&clip, s)| (clip, s.state()))
                .collect(),
            retained: self
                .surfaces
                .values()
                .filter_map(|s| s.last.as_ref().map(|f| f.metadata))
                .collect(),
            seeks: self
                .surfaces
                .iter()
                .map(|(&clip, s)| {
                    (
                        clip,
                        match s.seek.pending() {
                            Some(target) => SeekState::Pending(target),
                            None if s.failed => SeekState::Failed,
                            None => SeekState::Settled,
                        },
                    )
                })
                .collect(),
            deadline,
            scheduler,
            presentation: events,
        })
    }
}
