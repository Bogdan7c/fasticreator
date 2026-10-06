//! Выбор основан на source coverage, а не на частоте polling или равенстве PTS.
use super::*;
use crate::playback::{seek::FrameAcceptance, time::FrameTimestamp};

fn seek_refusal<F>(event: &SourcePoll<F>, epoch: SeekEpoch) -> Option<SeekRefusal> {
    match event {
        SourcePoll::Stream(EventAcceptance::Accepted(event)) if event.identity.seek != epoch => {
            None
        }
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body:
                EventBody::Ack {
                    outcome: CommandOutcome::Seek(outcome),
                    ..
                },
            ..
        })) => match outcome {
            player_core::ExactTimelineSeekOutcome::Applied { .. } => None,
            player_core::ExactTimelineSeekOutcome::BeyondEnd { .. } => {
                Some(SeekRefusal::EndOfStream)
            }
            player_core::ExactTimelineSeekOutcome::Failed { error, .. } => {
                Some(SeekRefusal::Failed(error.to_string()))
            }
            _ => Some(SeekRefusal::SourceUnavailable),
        },
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::SeekRefused(reason),
            ..
        })) => Some(reason.clone()),
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::Terminal(_),
            ..
        }))
        | SourcePoll::Worker(WorkerEvent {
            body: WorkerEventBody::Terminal(_),
            ..
        }) => Some(SeekRefusal::EndOfStream),
        SourcePoll::Disconnected => Some(SeekRefusal::SourceUnavailable),
        SourcePoll::Fatal(error) => Some(SeekRefusal::Failed(format!("{error:?}"))),
        _ => None,
    }
}

impl<B: InstanceFactories, T: MonotonicTime + Send + 'static> StreamingPlayback<B, T>
where
    Executor<B>: RetirementOwner + ExternalClockObserver,
    Payload<B>: PresentationPayload,
{
    /// Сессии, latest retry и приёмка seek меняются до frame selection. Ошибка
    /// не забирает surface у caller: его retained payload остаётся у владельца.
    pub(super) fn prepare_surface(
        &mut self,
        contribution: &SourceTurn,
        surface: &mut Surface<Payload<B>>,
        clock: ClockSnapshot,
        scheduler: &[SchedulerEvent<Executor<B>>],
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) -> Result<(), StreamingError> {
        let id = contribution.clip.id();
        let source = contribution.source;
        // Reentry того же clip ждёт retirement старой session. Возвращаем
        // last до admission: иначе один map-slot и его lease ждали бы друг
        // друга бесконечно. На gap/EOF без active reentry last сохраняется.
        if source.is_none() && surface.source.is_some() {
            self.release_surface(id, surface, events);
            surface.source = None;
            if surface.seek.pending().is_none() {
                surface.epoch = SeekEpoch::Initial;
                surface.failed = false;
            }
        }
        if source.is_some() && source != surface.source {
            if surface.source.is_some() && surface.seek.pending().is_none() {
                surface.epoch = SeekEpoch::Initial;
                surface.failed = false;
                if clock.state == ClockState::Paused {
                    if let Err(error) = surface.request(&contribution.clip, clock.position) {
                        events.push(PresentationEvent::Error(StreamingError::Seek(error)));
                    }
                }
            }
            surface.source = source;
            surface.submit = surface.seek.pending().is_some();
        }
        // Initial paused display тоже подтверждается coverage, а не ack install.
        if surface.kind == SurfaceKind::Visual
            && surface.epoch == SeekEpoch::Initial
            && clock.state == ClockState::Paused
            && surface.last.is_none()
            && !surface.failed
        {
            if let Err(error) = surface.request(&contribution.clip, clock.position) {
                events.push(PresentationEvent::Error(StreamingError::Seek(error)));
            }
        }
        for event in scheduler {
            if let SchedulerEvent::Lifecycle {
                clip: owner,
                event:
                    crate::playback::adapter::lifecycle::LifecycleEvent::CommandRetry {
                        command,
                        outcome,
                    },
            } = event
            {
                if let PlaybackCommand::Seek { target, .. } = command.command {
                    if *owner == id
                        && surface
                            .seek
                            .pending()
                            .is_some_and(|pending| pending.key == target.key)
                        && matches!(
                            outcome,
                            SubmitOutcome::Disconnected(_)
                                | SubmitOutcome::Fatal { .. }
                                | SubmitOutcome::Absent
                                | SubmitOutcome::NoOp
                        )
                    {
                        self.fail_seek(id, surface, SeekRefusal::SourceUnavailable, events);
                    }
                }
            }
        }
        if contribution.failure.is_some() {
            self.fail_seek(id, surface, SeekRefusal::SourceUnavailable, events);
        }
        if surface.submit && source.is_some() {
            if let Some(target) = surface.seek.pending() {
                let outcome = self.scheduler.seek_source(target)?;
                surface.submit = matches!(outcome, SubmitOutcome::Absent);
                if matches!(
                    outcome,
                    SubmitOutcome::Disconnected(_)
                        | SubmitOutcome::Fatal { .. }
                        | SubmitOutcome::NoOp
                ) {
                    self.fail_seek(id, surface, SeekRefusal::SourceUnavailable, events);
                }
                events.push(PresentationEvent::SeekSubmit { clip: id, outcome });
            }
        }
        Ok(())
    }
    pub(super) fn release(
        &mut self,
        source: SourceIdentity,
        frame: Payload<B>,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        let outcome = self.scheduler.return_frame(source, frame);
        events.push(PresentationEvent::Returned { source, outcome });
    }
    pub(super) fn release_surface(
        &mut self,
        _clip: ClipId,
        surface: &mut Surface<Payload<B>>,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        if let Some(queued) = surface.future.take() {
            self.release(queued.identity.source, queued.frame.payload, events);
        }
        if let Some(frame) = surface.last.take() {
            self.release(frame.metadata.identity.source, frame.payload, events);
        }
    }
    pub(super) fn fail_seek(
        &mut self,
        clip: ClipId,
        surface: &mut Surface<Payload<B>>,
        reason: SeekRefusal,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        if let Some(target) = surface.seek.pending() {
            surface.seek.refuse(target.key, reason.clone());
        }
        surface.submit = false;
        surface.failed = true;
        events.push(PresentationEvent::SeekFailed { clip, reason });
    }
    fn drop_frame(
        &mut self,
        clip: ClipId,
        queued: Queued<Payload<B>>,
        reason: DropReason,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        events.push(PresentationEvent::Dropped { clip, reason });
        self.release(queued.identity.source, queued.frame.payload, events);
    }
    pub(super) fn route(
        &mut self,
        clip: ClipId,
        source: Option<SourceIdentity>,
        surface: &mut Surface<Payload<B>>,
        event: SourcePoll<Payload<B>>,
        clock: ClockSnapshot,
        consumer: &mut impl PresentationConsumer<Payload<B>>,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        if surface.kind == SurfaceKind::Audio {
            match event {
                SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
                    identity,
                    body: EventBody::Frame(frame),
                }))
                | SourcePoll::Stream(EventAcceptance::Rejected {
                    event:
                        PlaybackEvent {
                            identity,
                            body: EventBody::Frame(frame),
                        },
                    ..
                }) => {
                    if let Some(owner) = source {
                        self.release(owner, frame.payload, events);
                    } else {
                        events.push(PresentationEvent::Returned {
                            source: identity.source,
                            outcome: FrameReturn::UnknownOwner(frame.payload),
                        });
                    }
                }
                event => {
                    if let SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
                        identity,
                        body:
                            EventBody::Ack {
                                outcome:
                                    CommandOutcome::Seek(
                                        player_core::ExactTimelineSeekOutcome::Applied { .. },
                                    ),
                                ..
                            },
                    })) = &event
                    {
                        if identity.seek == surface.epoch {
                            if let SeekEpoch::Seek(key) = identity.seek {
                                surface.seek.acknowledge_audio(key);
                            }
                        }
                    }
                    if let Some(reason) = seek_refusal(&event, surface.epoch) {
                        if surface.seek.pending().is_some()
                            || matches!(event, SourcePoll::Disconnected | SourcePoll::Fatal(_))
                        {
                            self.fail_seek(clip, surface, reason, events);
                        }
                    }
                    events.push(PresentationEvent::Source { clip, event });
                }
            }
            return;
        }
        match event {
            SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
                identity,
                body: EventBody::Frame(frame),
            })) => {
                self.select(
                    clip,
                    surface,
                    Queued { identity, frame },
                    clock,
                    consumer,
                    events,
                );
            }
            SourcePoll::Stream(EventAcceptance::Rejected {
                event:
                    PlaybackEvent {
                        identity,
                        body: EventBody::Frame(frame),
                    },
                reason,
            }) => {
                // Rejected metadata может быть чужим. Payload пришёл из polled
                // executor, поэтому release идёт к нему, а не к заявленному source.
                let identity = StreamIdentity {
                    source: source.unwrap_or(identity.source),
                    seek: identity.seek,
                };
                self.drop_frame(
                    clip,
                    Queued { identity, frame },
                    DropReason::Protocol(reason),
                    events,
                );
            }
            event => {
                let refusal = seek_refusal(&event, surface.epoch);
                if let Some(reason) = refusal {
                    if surface.seek.pending().is_some()
                        || matches!(event, SourcePoll::Disconnected | SourcePoll::Fatal(_))
                    {
                        self.fail_seek(clip, surface, reason, events);
                    }
                }
                events.push(PresentationEvent::Source { clip, event });
            }
        }
    }
    pub(super) fn select(
        &mut self,
        clip: ClipId,
        surface: &mut Surface<Payload<B>>,
        mut queued: Queued<Payload<B>>,
        clock: ClockSnapshot,
        consumer: &mut impl PresentationConsumer<Payload<B>>,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        if surface.failed {
            self.drop_frame(clip, queued, DropReason::StaleTarget, events);
            return;
        }
        if queued.identity.seek != surface.epoch || surface.source != Some(queued.identity.source) {
            self.drop_frame(clip, queued, DropReason::StaleTarget, events);
            return;
        }
        let FrameTimestamp::Known(actual_source) = queued.frame.timestamp else {
            self.drop_frame(clip, queued, DropReason::UnknownTimestamp, events);
            return;
        };
        let Some(coverage) = queued.frame.coverage else {
            self.drop_frame(clip, queued, DropReason::MissingCoverage, events);
            return;
        };
        if coverage.start() != actual_source {
            self.drop_frame(clip, queued, DropReason::InconsistentCoverage, events);
            return;
        }
        let Ok(shown_project) = surface.mapping.project_at(actual_source) else {
            self.drop_frame(clip, queued, DropReason::InvalidTime, events);
            return;
        };
        let seek_completed = if let Some(target) = surface.seek.pending() {
            match surface.seek.accept(
                target.key,
                queued.frame.timestamp,
                queued.frame.coverage,
                queued.frame.payload,
            ) {
                FrameAcceptance::Ready(accepted) => {
                    queued.frame.payload = accepted.frame;
                    true
                }
                FrameAcceptance::Ignored { reason, frame } => {
                    queued.frame.payload = frame;
                    self.drop_frame(clip, queued, DropReason::Seek(reason), events);
                    return;
                }
                FrameAcceptance::Failed { frame, .. } => {
                    queued.frame.payload = frame;
                    self.fail_seek(
                        clip,
                        surface,
                        SeekRefusal::Failed("time projection".into()),
                        events,
                    );
                    self.drop_frame(clip, queued, DropReason::InvalidTime, events);
                    return;
                }
            }
        } else {
            false
        };
        // Paused seek показывает подходящий frame даже при preroll PTS. При Play
        // уже истёкшее coverage пропускается, хотя оно могло завершить seek.
        let Ok(now_source) = surface.mapping.source_at(clock.position) else {
            self.drop_frame(clip, queued, DropReason::InvalidTime, events);
            return;
        };
        if !(seek_completed && clock.state == ClockState::Paused) {
            if coverage.end() <= now_source {
                self.drop_frame(clip, queued, DropReason::Late, events);
                return;
            }
            if coverage.start() > now_source {
                // Оставляем ближайший future, иначе быстрый producer постоянно
                // заменял бы его более далёким и presentation голодала бы.
                if surface.future.as_ref().is_some_and(|old| matches!(old.frame.timestamp, FrameTimestamp::Known(pts) if pts <= actual_source)) {
                    self.drop_frame(clip, queued, DropReason::Superseded, events);
                } else {
                    if let Some(old) = surface.future.replace(queued) { self.drop_frame(clip, old, DropReason::Superseded, events); }
                }
                return;
            }
        }
        let frame = PresentedFrame {
            metadata: FrameMetadata {
                identity: queued.identity,
                sequence: queued.frame.sequence,
                origin: queued.frame.payload.origin(),
                actual_source,
                shown_project,
            },
            payload: queued.frame.payload,
        };
        // Consumer увидит только actual timestamps; общие часы здесь не меняются.
        consumer.present(&frame);
        if let Some(old) = surface.last.replace(frame) {
            self.release(old.metadata.identity.source, old.payload, events);
        }
    }
}
