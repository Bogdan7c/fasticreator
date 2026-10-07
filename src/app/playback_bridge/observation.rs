//! Проекция runtime observations. Отображение позиции никогда не создаёт seek.
use super::*;
use crate::playback::{
    adapter::{
        HostEvent, SourcePoll,
        lifecycle::{FrameReturn, LifecycleEvent, ReleasePoll},
    },
    scheduler::SchedulerEvent,
};
struct Consumer<'a> {
    context: &'a egui::Context,
    frames: &'a mut FramePresentation,
    stamp: DocumentStamp,
    preferred: Option<crate::model::ids::ClipId>,
    presented: &'a mut Option<FrameMetadata>,
}
impl PresentationConsumer<SyntheticFrame> for Consumer<'_> {
    fn present(&mut self, frame: &PresentedFrame<SyntheticFrame>) {
        // Каждый fake payload изображает полную synthetic composition. Выбираем
        // верхний visual instance, не выдавая эту заливку за layered compositor.
        if self.preferred != Some(frame.metadata.identity.source.clip) {
            return;
        }
        if self.presented.is_some_and(|shown| {
            shown.identity == frame.metadata.identity
                && shown.actual_source == frame.metadata.actual_source
        }) {
            return;
        }
        self.frames.present_borrowed(
            self.context,
            frame.metadata.shown_project.time(),
            self.stamp,
            &frame.payload.0,
        );
        *self.presented = Some(frame.metadata);
    }
}
impl PlaybackBridge {
    pub(super) fn turn(
        &mut self,
        context: &egui::Context,
        frames: &mut FramePresentation,
        player: &mut PlayerState,
    ) {
        // Mock публикует Ready/Installed синхронно, но каждый poll остаётся bounded.
        // Drain не зависит от будущего пользовательского input и не создаёт seek.
        let turns = if let Some(active) = self.active.as_mut() {
            if active.warmed {
                self.config.turns_per_frame.get()
            } else {
                active.warmed = true;
                1
            }
        } else {
            1
        };
        for _ in 0..turns {
            self.turn_once(context, frames, player);
        }
    }
    fn turn_once(
        &mut self,
        context: &egui::Context,
        frames: &mut FramePresentation,
        player: &mut PlayerState,
    ) {
        self.consume_audio();
        let Some(active) = self.active.as_mut() else {
            if self.retiring.is_empty() {
                player.mark_preview_failed();
            } else {
                player.mark_preview_pending(if frames.current().is_some() {
                    PreviewFramePresence::Retained
                } else {
                    PreviewFramePresence::Missing
                });
            }
            self.cleanup();
            return;
        };
        let preferred = match active
            .clock
            .lock()
            .map_err(|_| "clock poisoned")
            .and_then(|mut c| c.snapshot().map_err(|_| "clock unavailable"))
        {
            Ok(snapshot) => active
                .plan
                .active_visual_at(snapshot.position.time())
                .last()
                .map(|i| i.clip().id()),
            Err(error) => {
                player.mark_preview_failed();
                self.fail(error);
                self.cleanup();
                return;
            }
        };
        let mut consumer = Consumer {
            context,
            frames,
            stamp: active.stamp,
            preferred,
            presented: &mut active.presented,
        };
        match active.runtime.turn(&mut active.audio, &mut consumer) {
            Ok(turn) => {
                player.observe_clock(turn.clock);
                active.observed = turn.clock.state;
                let scenario = self.control.scenario();
                let active_offline = active.plan.active_visual_at(turn.clock.position.time()).any(|i| matches!(i.clip().content(), crate::model::project::ClipContent::Media(media) if self.control.is_offline(*media)));
                let observed_status = if turn.gap {
                    PreviewStatus::NoFrame
                } else if scenario == Scenario::Offline || active_offline {
                    PreviewStatus::Offline
                } else if scenario == Scenario::Unsupported {
                    PreviewStatus::Unsupported
                } else if scenario == Scenario::Failed
                    || turn
                        .surfaces
                        .iter()
                        .any(|(_, s)| matches!(s, SurfaceState::Failed))
                {
                    PreviewStatus::Failed
                } else if turn.clock.state == ClockState::Buffering {
                    PreviewStatus::Buffering
                } else if turn
                    .seeks
                    .iter()
                    .any(|(_, s)| matches!(s, SeekState::Pending(_)))
                {
                    player.pending_status(if consumer.frames.current().is_some() {
                        PreviewFramePresence::Retained
                    } else {
                        PreviewFramePresence::Missing
                    })
                } else if turn.retained.iter().any(|metadata| {
                    Some(metadata.identity.source.clip) == preferred
                        && *consumer.presented == Some(*metadata)
                }) {
                    PreviewStatus::Ready
                } else {
                    player.pending_status(if consumer.frames.current().is_some() {
                        PreviewFramePresence::Retained
                    } else {
                        PreviewFramePresence::Missing
                    })
                };
                player.observe_preview_status(observed_status);
                active.pending = matches!(
                    player.preview_status(),
                    PreviewStatus::Loading | PreviewStatus::Seeking | PreviewStatus::Stale
                );
                if let Some(PresentationDeadline::After(delay)) = turn.deadline {
                    context.request_repaint_after(delay);
                }
                self.accept_scheduler_events(turn.scheduler);
                self.accept_presentation_events(turn.presentation);
            }
            Err(error) => {
                player.mark_preview_failed();
                self.fail(error);
            }
        }
        self.cleanup();
    }
    pub(super) fn cleanup(&mut self) {
        let mut events = Vec::new();
        let mut failures = Vec::new();
        for active in &mut self.retiring {
            match active.runtime.poll_cleanup(&mut active.audio) {
                Ok(next) => events.extend(next),
                Err(error) => failures.push(error),
            }
        }
        for error in failures {
            self.fail(error);
        }
        self.retiring.retain(|a| !a.runtime.is_drained());
        self.accept_scheduler_events(events);
    }
    pub(super) fn accept_presentation_events(
        &mut self,
        events: Vec<PresentationEvent<SyntheticFrame>>,
    ) {
        for event in events {
            match event {
                PresentationEvent::Error(error) => self.fail(error),
                PresentationEvent::Returned {
                    outcome: FrameReturn::Returned(Err(error)),
                    ..
                } => self.fail(error),
                PresentationEvent::Returned {
                    outcome: FrameReturn::UnknownOwner(frame),
                    source,
                } => {
                    self.orphans.push((source, frame));
                    self.fail("unknown frame owner; payload retained");
                }
                PresentationEvent::Source {
                    event: SourcePoll::Fatal(error),
                    ..
                } => self.fail(error),
                PresentationEvent::Source {
                    event: SourcePoll::Disconnected,
                    ..
                } => self.fail("source disconnected"),
                PresentationEvent::SeekSubmit { outcome, .. } => self.accept_submit(outcome),
                PresentationEvent::SeekFailed { reason, .. } => self.fail(reason),
                // Dropped/stale frames и idle — штатные observations, а не скрытые ошибки.
                _ => {}
            }
        }
    }
    fn accept_submit(&mut self, outcome: SubmitOutcome) {
        match outcome {
            SubmitOutcome::Fatal { error, .. } => self.fail(error),
            SubmitOutcome::Disconnected(_) => self.fail("command disconnected"),
            _ => {}
        }
    }
    fn accept_scheduler_events(&mut self, events: Vec<SchedulerEvent<Worker>>) {
        for event in events {
            match event {
                SchedulerEvent::Admission {
                    result: Err(error), ..
                } => self.fail(error),
                SchedulerEvent::Audio { error, .. } | SchedulerEvent::Output(Err(error)) => {
                    self.fail(error)
                }
                SchedulerEvent::Transport { outcome, .. } => self.accept_submit(outcome),
                SchedulerEvent::Lifecycle { event, .. } => match event {
                    LifecycleEvent::Install(
                        HostEvent::Error { error, .. } | HostEvent::Failed { error, .. },
                    ) => self.fail(error),
                    LifecycleEvent::SourceRetry(Err(error)) => self.fail(error),
                    LifecycleEvent::SourceFault { failure, .. } => self.fail(failure),
                    LifecycleEvent::DiscardedFrame {
                        result: Err(error), ..
                    } => self.fail(error),
                    LifecycleEvent::CommandRetry { outcome, .. } => self.accept_submit(outcome),
                    LifecycleEvent::Release {
                        outcome: ReleasePoll::SendError(error),
                        ..
                    } => self.fail(error),
                    LifecycleEvent::Release {
                        outcome: ReleasePoll::ReceiptError(error),
                        ..
                    } => self.fail(error),
                    _ => {}
                },
                SchedulerEvent::ClockWake {
                    outcome: crate::playback::adapter::ClockNotification::Disconnected,
                    ..
                } => self.fail("clock wake disconnected"),
                _ => {}
            }
        }
    }
}
