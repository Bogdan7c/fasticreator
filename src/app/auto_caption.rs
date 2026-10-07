//! Очередь synthetic auto-caption задач поверх общего `MediaService`.
//!
//! Она не содержит speech model и не выдаёт текст за результат до `TaskFinished`. Снимок позиции
//! захватывается при запуске; UI рисует эту работу тем же task-row, что import и export.

use crate::editor::DocumentRevision;
use crate::media::{
    CancelError, MediaClock, MediaEvent, MediaFailure, MediaIntent, MediaService, RequestId,
    SubmitError, TaskWork,
};
use crate::model::time::Time;

/// Объём условной synthetic работы, который mock преобразует в честные progress events.
const AUTO_CAPTION_MOCK_WORK_UNITS: u32 = 100;

/// Стабильный адрес caption job в одной сессии приложения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AutoCaptionJobId(u64);

impl AutoCaptionJobId {
    pub(crate) const fn value(self) -> u64 {
        self.0
    }
}

/// Наблюдаемая фаза caption job, совпадающая по семантике с export task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoCaptionPhase {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed(MediaFailure),
    Cancelled,
}

/// Неизменяемый контекст, на который попадёт synthetic text после подтверждённого completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AutoCaptionSnapshot {
    at: Time,
    revision: DocumentRevision,
}

impl AutoCaptionSnapshot {
    pub(crate) const fn at(self) -> Time {
        self.at
    }

    pub(crate) const fn revision(self) -> DocumentRevision {
        self.revision
    }
}

/// Состояние одной auto-caption работы и её request mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutoCaptionJob {
    id: AutoCaptionJobId,
    snapshot: AutoCaptionSnapshot,
    phase: AutoCaptionPhase,
    request: Option<RequestId>,
    progress: Option<(u32, u32)>,
}

impl AutoCaptionJob {
    pub(crate) const fn id(&self) -> AutoCaptionJobId {
        self.id
    }

    pub(crate) const fn snapshot(&self) -> AutoCaptionSnapshot {
        self.snapshot
    }

    pub(crate) const fn phase(&self) -> AutoCaptionPhase {
        self.phase
    }

    pub(crate) const fn progress(&self) -> Option<(u32, u32)> {
        self.progress
    }
}

/// Единственный side effect очереди: приложение вставит текст только после completion event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoCaptionCompletion {
    InsertSyntheticCaption { at: Time },
}

/// Очередь synthetic caption jobs, отдельная от document и UI draft.
#[derive(Debug, Clone, Default)]
pub(crate) struct AutoCaptionQueue {
    jobs: Vec<AutoCaptionJob>,
    next_id: u64,
}

impl AutoCaptionQueue {
    /// Все job для общего task center; UI не читает request ID.
    pub(crate) fn jobs(&self) -> &[AutoCaptionJob] {
        &self.jobs
    }

    /// Захватываем позицию и revision, затем просим существующий long-task executor начать работу.
    pub(crate) fn start(
        &mut self,
        at: Time,
        revision: DocumentRevision,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<AutoCaptionJobId, SubmitError> {
        let id = AutoCaptionJobId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.jobs.push(AutoCaptionJob {
            id,
            snapshot: AutoCaptionSnapshot { at, revision },
            phase: AutoCaptionPhase::Queued,
            request: None,
            progress: None,
        });
        // Service отказала до запуска: не оставляем строку, которая ошибочно выглядит queued.
        if let Err(error) = self.dispatch_next(media, now) {
            self.jobs.retain(|job| job.id != id);
            return Err(error);
        }
        Ok(id)
    }

    /// Повторяем terminal caption job с тем же captured playhead, а не с текущим UI playhead.
    pub(crate) fn retry(
        &mut self,
        id: AutoCaptionJobId,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), SubmitError> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Ok(());
        };
        if !matches!(
            job.phase,
            AutoCaptionPhase::Failed(_) | AutoCaptionPhase::Cancelled
        ) {
            return Ok(());
        }
        let previous_phase = job.phase;
        job.phase = AutoCaptionPhase::Queued;
        job.request = None;
        job.progress = None;
        if let Err(error) = self.dispatch_next(media, now) {
            if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                job.phase = previous_phase;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Отмена остаётся ожиданием executor confirmation, как у export и import.
    pub(crate) fn request_cancel(
        &mut self,
        id: AutoCaptionJobId,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), CancelError> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Err(CancelError::UnknownRequest);
        };
        let Some(request) = job.request else {
            return Err(CancelError::UnknownRequest);
        };
        if !matches!(job.phase, AutoCaptionPhase::Running) {
            return Err(CancelError::UnknownRequest);
        }
        media.cancel(request, now)?;
        job.phase = AutoCaptionPhase::Cancelling;
        Ok(())
    }

    /// Принимаем только event active job и отдаём side effect ровно один раз на TaskFinished.
    pub(crate) fn follow_event(
        &mut self,
        event: &MediaEvent,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Option<AutoCaptionCompletion> {
        let request = event.request();
        let position = self
            .jobs
            .iter()
            .position(|job| job.request == Some(request))?;
        let job = &mut self.jobs[position];
        let mut completion = None;
        let closed = match event {
            MediaEvent::Progress { done, total, .. }
                if matches!(job.phase, AutoCaptionPhase::Running) =>
            {
                job.progress = Some((*done, *total));
                false
            }
            MediaEvent::TaskFinished { .. } if matches!(job.phase, AutoCaptionPhase::Running) => {
                job.phase = AutoCaptionPhase::Succeeded;
                job.request = None;
                completion = Some(AutoCaptionCompletion::InsertSyntheticCaption {
                    at: job.snapshot.at,
                });
                true
            }
            MediaEvent::Failed { error, .. }
                if matches!(
                    job.phase,
                    AutoCaptionPhase::Running | AutoCaptionPhase::Cancelling
                ) =>
            {
                job.phase = AutoCaptionPhase::Failed(*error);
                job.request = None;
                true
            }
            MediaEvent::Cancelled { .. }
                if matches!(
                    job.phase,
                    AutoCaptionPhase::Running | AutoCaptionPhase::Cancelling
                ) =>
            {
                job.phase = AutoCaptionPhase::Cancelled;
                job.request = None;
                true
            }
            // Поздний progress после terminal state не оживляет и не завершает работу повторно.
            _ => false,
        };
        if closed && self.dispatch_next(media, now).is_err() {
            // Executor отказал следующей queued работе (очередь полна/раздел недоступен).
            // Оставить её Queued нельзя: без request она бы никогда не продвинулась,
            // а `has_work()` держал бы перерисовку бесконечно. Failed виден в task row
            // и повторяется кнопкой Retry.
            self.fail_next_queued(MediaFailure::ProviderUnavailable);
        }
        completion
    }

    pub(crate) fn has_work(&self) -> bool {
        self.jobs.iter().any(|job| {
            matches!(
                job.phase,
                AutoCaptionPhase::Queued | AutoCaptionPhase::Running | AutoCaptionPhase::Cancelling
            )
        })
    }

    // Полная замена проекта отменяет старые tasks внутри MediaService без fresh terminal event.
    pub(crate) fn cancel_for_session_replacement(&mut self) {
        for job in &mut self.jobs {
            if matches!(
                job.phase,
                AutoCaptionPhase::Queued | AutoCaptionPhase::Running | AutoCaptionPhase::Cancelling
            ) {
                job.phase = AutoCaptionPhase::Cancelled;
                job.request = None;
            }
        }
    }

    /// Переводит первую queued работу в Failed: её отправка была отклонена сервисом.
    fn fail_next_queued(&mut self, failure: MediaFailure) {
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| matches!(job.phase, AutoCaptionPhase::Queued))
        {
            job.phase = AutoCaptionPhase::Failed(failure);
        }
    }

    fn dispatch_next(
        &mut self,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), SubmitError> {
        if self.jobs.iter().any(|job| {
            matches!(
                job.phase,
                AutoCaptionPhase::Running | AutoCaptionPhase::Cancelling
            )
        }) {
            return Ok(());
        }
        let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| matches!(job.phase, AutoCaptionPhase::Queued))
        else {
            return Ok(());
        };
        let request = media.submit(
            MediaIntent::LongTask {
                work: TaskWork::of_units(AUTO_CAPTION_MOCK_WORK_UNITS),
            },
            now,
        )?;
        job.request = Some(request);
        job.phase = AutoCaptionPhase::Running;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::media::{MediaClock, MediaService, MockMediaProvider, MockScenario};
    use crate::model::time::Time;

    use super::*;

    /// Отказ сервиса на отправке следующей queued работы не должен оставлять её вечно Queued.
    #[test]
    fn refused_next_job_fails_visibly_instead_of_staying_queued_forever() {
        let mut service =
            MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default())));
        let mut captions = AutoCaptionQueue::default();
        let revision = DocumentRevision::INITIAL;
        captions
            .start(Time::ZERO, revision, &mut service, MediaClock::ZERO)
            .unwrap();
        // Вторая работа ждёт в очереди, пока первая Running.
        captions
            .start(
                Time::from_ticks(1),
                revision,
                &mut service,
                MediaClock::ZERO,
            )
            .unwrap();
        assert_eq!(captions.jobs()[1].phase(), AutoCaptionPhase::Queued);
        // Забиваем очередь сервиса посторонней работой до QueueFull.
        while service
            .submit(
                MediaIntent::LongTask {
                    work: TaskWork::of_units(1),
                },
                MediaClock::ZERO,
            )
            .is_ok()
        {}
        let request = captions.jobs()[0].request.unwrap();
        captions.follow_event(
            &MediaEvent::TaskFinished { request },
            &mut service,
            MediaClock::ZERO,
        );
        assert_eq!(
            captions.jobs()[1].phase(),
            AutoCaptionPhase::Failed(MediaFailure::ProviderUnavailable)
        );
        assert!(
            !captions.has_work(),
            "refused job must not keep repaint loop alive"
        );
    }

    #[test]
    fn completion_is_emitted_once_and_late_progress_is_ignored() {
        let mut service =
            MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default())));
        let mut captions = AutoCaptionQueue::default();
        let id = captions
            .start(
                Time::from_ticks(42),
                DocumentRevision::INITIAL,
                &mut service,
                MediaClock::ZERO,
            )
            .unwrap();
        let request = captions.jobs()[0].request.unwrap();
        assert_eq!(
            captions.follow_event(
                &MediaEvent::TaskFinished { request },
                &mut service,
                MediaClock::ZERO
            ),
            Some(AutoCaptionCompletion::InsertSyntheticCaption {
                at: Time::from_ticks(42)
            })
        );
        assert_eq!(
            captions.jobs()[0].phase(),
            AutoCaptionPhase::Succeeded,
            "id={id:?}"
        );
        assert_eq!(
            captions.follow_event(
                &MediaEvent::Progress {
                    request,
                    done: 100,
                    total: 100
                },
                &mut service,
                MediaClock::ZERO,
            ),
            None
        );
    }
}
