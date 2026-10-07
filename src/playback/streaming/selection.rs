//! Выбор основан на source coverage, а не на частоте polling или равенстве PTS.
use super::*;
use crate::playback::{seek::FrameAcceptance, time::FrameTimestamp};

/// Причина, по которой pending seek больше не может завершиться кадром.
/// `SourceEof` отделён от сбоя: конец источника не делает последующие кадры устаревшими.
enum SeekEnd {
    /// Источник закончился до цели: ожидание снимается, поверхность не помечается failed.
    SourceEof,
    /// Отказ/сбой: ожидание снимается, кадры этой эпохи больше не принимаются.
    Refused(SeekRefusal),
}

/// `source` — текущая identity instance: terminal чужой session/плана не имеет права
/// завершать seek этого clip.
fn seek_end<F>(
    event: &SourcePoll<F>,
    epoch: SeekEpoch,
    source: Option<SourceIdentity>,
) -> Option<SeekEnd> {
    let terminal_end = |terminal: &StreamTerminal| match terminal {
        StreamTerminal::SourceEof => SeekEnd::SourceEof,
        // Прочие terminal по-прежнему завершают seek как EndOfStream (прежний контракт).
        StreamTerminal::Failed(_) | StreamTerminal::Released | StreamTerminal::Shutdown => {
            SeekEnd::Refused(SeekRefusal::EndOfStream)
        }
    };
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
                Some(SeekEnd::Refused(SeekRefusal::EndOfStream))
            }
            player_core::ExactTimelineSeekOutcome::Failed { error, .. } => {
                Some(SeekEnd::Refused(SeekRefusal::Failed(error.to_string())))
            }
            _ => Some(SeekEnd::Refused(SeekRefusal::SourceUnavailable)),
        },
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            body: EventBody::SeekRefused(reason),
            ..
        })) => Some(SeekEnd::Refused(reason.clone())),
        SourcePoll::Stream(EventAcceptance::Accepted(PlaybackEvent {
            identity,
            body: EventBody::Terminal(terminal),
        })) => (Some(identity.source) == source).then(|| terminal_end(terminal)),
        SourcePoll::Worker(WorkerEvent {
            plan,
            session,
            body: WorkerEventBody::Terminal(terminal),
        }) => source
            .is_some_and(|source| source.plan == *plan && source.session == *session)
            .then(|| terminal_end(terminal)),
        SourcePoll::Disconnected => Some(SeekEnd::Refused(SeekRefusal::SourceUnavailable)),
        SourcePoll::Fatal(error) => {
            Some(SeekEnd::Refused(SeekRefusal::Failed(format!("{error:?}"))))
        }
        _ => None,
    }
}

/// Кому и в каком состоянии часов адресован один polled event.
#[derive(Clone, Copy)]
pub(super) struct RouteTarget {
    pub clip: ClipId,
    /// Текущая identity instance; `None` — worker ещё не установлен.
    pub source: Option<SourceIdentity>,
    pub clock: ClockSnapshot,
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
                if clock.state == ClockState::Paused
                    && let Err(error) = surface.request(&contribution.clip, clock.position)
                {
                    events.push(PresentationEvent::Error(StreamingError::Seek(error)));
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
            && let Err(error) = surface.request(&contribution.clip, clock.position)
        {
            events.push(PresentationEvent::Error(StreamingError::Seek(error)));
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
                && let PlaybackCommand::Seek { target, .. } = command.command
                && *owner == id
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
        if contribution.failure.is_some() {
            self.fail_seek(id, surface, SeekRefusal::SourceUnavailable, events);
        }
        if surface.submit
            && source.is_some()
            && let Some(target) = surface.seek.pending()
        {
            let outcome = self.scheduler.seek_source(target)?;
            surface.submit = matches!(outcome, SubmitOutcome::Absent);
            if matches!(
                outcome,
                SubmitOutcome::Disconnected(_) | SubmitOutcome::Fatal { .. } | SubmitOutcome::NoOp
            ) {
                self.fail_seek(id, surface, SeekRefusal::SourceUnavailable, events);
            }
            events.push(PresentationEvent::SeekSubmit { clip: id, outcome });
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
    /// Применяет `SeekEnd` к поверхности. Disconnected/Fatal фиксируются и без pending
    /// seek (поверхность уже недостоверна); остальные причины нужны только при pending.
    fn end_seek(
        &mut self,
        clip: ClipId,
        surface: &mut Surface<Payload<B>>,
        event: &SourcePoll<Payload<B>>,
        end: SeekEnd,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        let pending = surface.seek.pending();
        let source_lost = matches!(event, SourcePoll::Disconnected | SourcePoll::Fatal(_));
        match end {
            SeekEnd::Refused(reason) if pending.is_some() || source_lost => {
                self.fail_seek(clip, surface, reason, events);
            }
            SeekEnd::SourceEof => {
                // Конец источника снимает ожидание, но не сбой: surface.failed не
                // выставляется, последний кадр остаётся, EOF виден как Source-событие.
                if let Some(target) = pending {
                    let _cleared_by_construction =
                        surface.seek.refuse(target.key, SeekRefusal::EndOfStream);
                    surface.submit = false;
                }
            }
            SeekEnd::Refused(_) => {}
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
            // Ключ взят из самого pending, поэтому исход всегда Cleared.
            let _cleared_by_construction = surface.seek.refuse(target.key, reason.clone());
        }
        surface.submit = false;
        surface.failed = true;
        events.push(PresentationEvent::SeekFailed { clip, reason });
    }
    pub(super) fn drop_frame(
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
        target: RouteTarget,
        surface: &mut Surface<Payload<B>>,
        event: SourcePoll<Payload<B>>,
        consumer: &mut impl PresentationConsumer<Payload<B>>,
        events: &mut Vec<PresentationEvent<Payload<B>>>,
    ) {
        let RouteTarget {
            clip,
            source,
            clock,
        } = target;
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
                        && identity.seek == surface.epoch
                        && let SeekEpoch::Seek(key) = identity.seek
                    {
                        // Не-Completed исходы (уже снят/stale) безвредны: событие
                        // всё равно отдаётся наблюдателю ниже.
                        let _ack_outcome = surface.seek.acknowledge_audio(key);
                    }
                    if let Some(end) = seek_end(&event, surface.epoch, source) {
                        self.end_seek(clip, surface, &event, end, events);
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
                if let Some(end) = seek_end(&event, surface.epoch, source) {
                    self.end_seek(clip, surface, &event, end, events);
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
        // Paused seek показывает подходящий кадр даже с preroll PTS: часы стоят в цели,
        // а кадр может начинаться чуть позже неё, и он обязан завершить seek.
        let pending_paused_seek =
            surface.seek.pending().is_some() && clock.state == ClockState::Paused;
        let Ok(now_source) = surface.mapping.source_at(clock.position) else {
            self.drop_frame(clip, queued, DropReason::InvalidTime, events);
            return;
        };
        // Late/future проверяются ДО приёмки seek: seek завершается только кадром,
        // который реально будет показан. Иначе опоздавший (или будущий) кадр снял бы
        // pending, а поверхность продолжила бы выдавать старый pre-seek кадр как Retained.
        if !pending_paused_seek {
            if coverage.end() <= now_source {
                self.drop_frame(clip, queued, DropReason::Late, events);
                return;
            }
            if coverage.start() > now_source {
                // Оставляем ближайший future, иначе быстрый producer постоянно
                // заменял бы его более далёким и presentation голодала бы.
                if surface.future.as_ref().is_some_and(|old| matches!(old.frame.timestamp, FrameTimestamp::Known(pts) if pts <= actual_source)) {
                    self.drop_frame(clip, queued, DropReason::Superseded, events);
                } else if let Some(old) = surface.future.replace(queued) {
                    self.drop_frame(clip, old, DropReason::Superseded, events);
                }
                return;
            }
        }
        if let Some(target) = surface.seek.pending() {
            match surface.seek.accept(
                target.key,
                queued.frame.timestamp,
                queued.frame.coverage,
                queued.frame.payload,
            ) {
                FrameAcceptance::Ready(accepted) => queued.frame.payload = accepted.frame,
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
