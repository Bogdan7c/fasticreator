//! Ревизия — сигнал проверить документ, но не причина остановить playback.
//! Снимок создаётся только на переходе документа; pending rebuild повторно
//! использует тот же owned plan и ждёт physical drain исходных владельцев.
use super::*;

#[derive(Default)]
pub(super) struct PlanInvalidation {
    observed: Option<DocumentRevision>,
    semantic: Option<Arc<PlaybackPlan>>,
    pending: Option<PlanRequest>,
}

struct PlanRequest {
    plan: Arc<PlaybackPlan>,
    revision: DocumentRevision,
    at: Time,
}

impl PlaybackBridge {
    /// Маркеры, lock, selection и savepoint не входят в PlaybackPlan.
    /// Поэтому общий TrackStateChanged не требует ненадёжного списка команд:
    /// visible/mute сравниваются по содержимому, lock вообще не копируется.
    pub(super) fn sync(
        &mut self,
        project: &Project,
        revision: DocumentRevision,
        player: &mut PlayerState,
    ) {
        if self.invalidation.observed != Some(revision) {
            self.invalidation.observed = Some(revision);
            match PlaybackPlan::snapshot(project) {
                Ok(plan) => {
                    if !self
                        .invalidation
                        .semantic
                        .as_ref()
                        .is_some_and(|previous| previous.has_same_playback_as(&plan))
                    {
                        self.invalidate(player);
                        let plan = Arc::new(plan);
                        self.invalidation.semantic = Some(plan.clone());
                        self.invalidation.pending = Some(PlanRequest {
                            at: player.playhead().max(Time::ZERO).min(plan.duration()),
                            plan,
                            revision,
                        });
                    }
                }
                Err(error) => {
                    // Нельзя продолжить старый output после нестроящегося документа.
                    // Ошибка кешируется ревизией и не засыпает UI каждым redraw.
                    self.invalidate(player);
                    self.invalidation.semantic = None;
                    self.invalidation.pending = None;
                    player.mark_preview_failed();
                    self.fail(error);
                }
            }
        }
        self.install_pending(player);
    }

    fn invalidate(&mut self, player: &mut PlayerState) {
        // Учитываем consumption до паузы: позиция не берётся из cadence UI.
        let had_active = self.active.is_some();
        self.consume_audio();
        self.retire();
        if let Some(retired) = self.retiring.last().filter(|_| had_active) {
            let snapshot = retired
                .clock
                .lock()
                .map_err(|_| "clock poisoned")
                .and_then(|mut clock| clock.snapshot().map_err(|_| "clock unavailable"));
            match snapshot {
                Ok(snapshot) => player.observe_clock(snapshot),
                Err(error) => self.fail(error),
            }
        }
        // Старый deferred Play/Seek не принадлежит новой монтажной версии.
        self.deferred.clear();
        player.mark_preview_pending(PreviewFramePresence::Retained);
    }

    fn install_pending(&mut self, player: &mut PlayerState) {
        self.cleanup();
        // Между поколениями всего один graph; cancelling work занимает budget
        // до физического завершения, а не только до получения cancel receipt.
        if !self.retiring.is_empty() {
            return;
        }
        let Some(request) = self.invalidation.pending.take() else {
            return;
        };
        let monitor = if player.monitor_audio {
            Monitor::Audible
        } else {
            Monitor::Off
        };
        let stamp = DocumentStamp::of(request.revision.value());
        match self.build(request.plan, request.revision, stamp, request.at, monitor) {
            Ok(mut active) => {
                // Даже до первого frame UI наблюдает новые paused clock/range.
                match active.clock.lock() {
                    Ok(mut clock) => match clock.snapshot() {
                        Ok(snapshot) => {
                            active.observed = snapshot.state;
                            player.observe_clock(snapshot);
                        }
                        Err(error) => self.fail(error),
                    },
                    Err(error) => self.fail(error),
                }
                self.active = Some(active);
            }
            Err(error) => {
                // Runtime не появился: отложенные интенты некому исполнять.
                self.deferred.clear();
                player.mark_preview_failed();
                self.fail(error);
            }
        }
        if self.active.is_some() {
            // Replay в порядке поступления; view-часть уже применена при первом приёме.
            while let Some(action) = self.deferred.pop_front() {
                self.route_transport(action, player);
            }
        }
    }
}
