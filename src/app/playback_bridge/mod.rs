//! App связывает UI intentions с runtime. Только ProjectClock владеет позицией.
//! Legacy finite preview никогда не пишет в эту поверхность.
#[cfg(test)]
mod deferred_tests;
mod invalidation;
mod observation;
mod shutdown;
mod time;
use super::{EditorApp, presentation::FramePresentation};
use crate::{
    editor::DocumentRevision,
    media::DocumentStamp,
    model::{project::Project, time::Time},
    playback::{
        audio::{fake::FakeAudioOutput, *},
        clock::*,
        plan::PlaybackPlan,
        protocol::*,
        scheduler::ProjectScheduler,
        simulated::*,
        streaming::*,
        time::ProjectTime,
    },
    state::player::{PlayerState, PreviewFramePresence, PreviewStatus, TransportAction},
};
pub(super) use shutdown::ShutdownProgress;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use time::HostTime;
/// Верхняя граница очереди интентов на время смены runtime. Смена занимает считанные кадры,
/// а человек за это время успевает нажать несколько кнопок; 32 с запасом покрывает drag-скраббинг
/// по кадрам, но не даёт очереди расти без предела. Переполнение — видимая ошибка.
pub(super) const MAX_DEFERRED_TRANSPORT_INTENTS: usize = 32;
type Runtime = StreamingPlayback<Factories, HostTime>;
struct Wake;
impl PlaybackWake for Wake {
    fn wake(&self) {}
}
struct Active {
    runtime: Runtime,
    clock: Arc<Mutex<ProjectClock<HostTime>>>,
    audio: FakeAudioOutput,
    stamp: DocumentStamp,
    plan: Arc<PlaybackPlan>,
    last_audio_time: Duration,
    sample_remainder: u128,
    warmed: bool,
    observed: ClockState,
    presented: Option<FrameMetadata>,
    pending: bool,
}
/// Этот root сохраняет retiring runtime до physical drain, даже без UI requests.
pub(super) struct PlaybackBridge {
    config: PlaybackConfig,
    time: HostTime,
    control: SimulationControl,
    documents: IdentitySequence<DocumentIdentity>,
    generations: IdentitySequence<PlanGeneration>,
    document: Option<DocumentIdentity>,
    invalidation: invalidation::PlanInvalidation,
    /// Интенты, пришедшие пока старый owner физически освобождается (нового active ещё нет).
    /// Порядок сохраняется: Seek, затем Play не должны слиться в один слот.
    deferred: VecDeque<TransportAction>,
    active: Option<Active>,
    retiring: Vec<Active>,
    errors: Vec<String>,
    orphans: Vec<(SourceIdentity, SyntheticFrame)>,
}
impl PlaybackBridge {
    pub(super) fn new(config: PlaybackConfig) -> Self {
        Self {
            config,
            time: HostTime::default(),
            control: SimulationControl::default(),
            documents: IdentitySequence::default(),
            generations: IdentitySequence::default(),
            document: None,
            invalidation: invalidation::PlanInvalidation::default(),
            deferred: VecDeque::new(),
            active: None,
            retiring: Vec::new(),
            errors: Vec::new(),
            orphans: Vec::new(),
        }
    }
    pub(super) fn has_pending(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.pending)
    }
    #[cfg(test)]
    pub(super) fn simulation(&self) -> &SimulationControl {
        &self.control
    }
    #[cfg(test)]
    pub(super) fn set_buffering(&mut self, buffering: bool) {
        let active = self.active.as_mut().expect("active test playback");
        if buffering {
            active.audio.underrun().unwrap();
        } else {
            active.audio.resume().unwrap();
        }
    }
    #[cfg(test)]
    pub(super) fn retiring_count(&self) -> usize {
        self.retiring.len()
    }
    #[cfg(test)]
    pub(super) fn output_monitor(&self) -> Monitor {
        self.active
            .as_ref()
            .expect("active playback")
            .audio
            .monitor()
    }
    pub(super) fn has_work(&self) -> bool {
        !self.retiring.is_empty()
            || self
                .active
                .as_ref()
                .is_some_and(|a| matches!(a.observed, ClockState::Playing | ClockState::Buffering))
    }
    fn fail(&mut self, error: impl std::fmt::Debug) {
        self.errors.push(format!("Playback: {error:?}"));
    }
    fn retire(&mut self) {
        if let Some(mut active) = self.active.take() {
            if let Err(error) = active.runtime.pause(&mut active.audio) {
                self.fail(error);
            }
            if let Err(error) = active.audio.set_transport(OutputTransport::Stopped) {
                self.fail(error);
            }
            self.accept_presentation_events(active.runtime.clear());
            active.runtime.retire();
            self.retiring.push(active);
        }
    }
    pub(super) fn replace_document(&mut self) {
        self.retire();
        self.document = None;
        self.invalidation = invalidation::PlanInvalidation::default();
        self.deferred.clear();
    }
    fn build(
        &mut self,
        plan: Arc<PlaybackPlan>,
        revision: DocumentRevision,
        stamp: DocumentStamp,
        at: Time,
        monitor: Monitor,
    ) -> Result<Active, String> {
        let document = match self.document {
            Some(id) => id,
            None => {
                let id = self.documents.issue().map_err(|e| format!("{e:?}"))?;
                self.document = Some(id);
                id
            }
        };
        let identity = PlanIdentity {
            document,
            revision,
            generation: self.generations.issue().map_err(|e| format!("{e:?}"))?,
        };
        let mut clock =
            ProjectClock::new(plan.duration(), self.time.clone()).map_err(|e| format!("{e:?}"))?;
        let settings = plan.settings().audio();
        let layout = match settings.channels() {
            1 => ChannelLayout::Mono,
            2 => ChannelLayout::Stereo,
            _ => return Err("Unsupported audio channel layout".into()),
        };
        let format = AudioFormat {
            sample_rate: std::num::NonZeroU32::new(settings.sample_rate_hz())
                .ok_or("zero sample rate")?,
            layout,
        };
        let mut audio = FakeAudioOutput::new(format, self.config.audio_capacity_frames);
        audio.set_monitor(monitor).map_err(|e| format!("{e:?}"))?;
        // Fake consumer общего выхода имитирует потреблённую тишину; это не PCM/mixer.
        if plan
            .audio()
            .tracks()
            .iter()
            .any(|t| t.contributes_to_output() && !t.clips().is_empty())
        {
            let epoch = clock.use_audio(format).map_err(|e| format!("{e:?}"))?;
            audio
                .start_epoch(epoch, format)
                .map_err(|e| format!("{e:?}"))?;
        }
        let clock = Arc::new(Mutex::new(clock));
        let scheduler = ProjectScheduler::new(
            Factories::new(self.control.clone(), self.config.command_capacity),
            identity,
            plan.clone(),
            clock.clone(),
            self.config.source_limit,
            Arc::new(Wake),
        )
        .map_err(|e| format!("{e:?}"))?;
        let mut runtime = StreamingPlayback::new(scheduler, self.config.polls_per_source);
        if at != Time::ZERO {
            runtime
                .seek(
                    ProjectTime::new(at.min(plan.duration()).max(Time::ZERO)),
                    &mut audio,
                )
                .map_err(|e| format!("{e:?}"))?;
        }
        let observed = if plan.duration() == Time::ZERO {
            ClockState::Ended
        } else {
            ClockState::Paused
        };
        Ok(Active {
            runtime,
            clock,
            audio,
            stamp,
            plan,
            last_audio_time: self.time.now().map_err(|e| format!("{e:?}"))?,
            sample_remainder: 0,
            warmed: false,
            observed,
            presented: None,
            pending: true,
        })
    }
    fn consume_audio(&mut self) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let result = (|| {
            let now = self.time.now().map_err(|e| format!("{e:?}"))?;
            let elapsed = now
                .checked_sub(active.last_audio_time)
                .ok_or("monotonic regression")?;
            active.last_audio_time = now;
            let report = active.audio.consumption().map_err(|e| format!("{e:?}"))?;
            if active.audio.transport() == OutputTransport::Playing
                && report.health == OutputHealth::Ready
            {
                let scaled = elapsed.as_nanos() * u128::from(report.format.sample_rate.get())
                    + active.sample_remainder;
                let frames = u64::try_from(scaled / 1_000_000_000).map_err(|e| format!("{e:?}"))?;
                active.sample_remainder = scaled % 1_000_000_000;
                active
                    .audio
                    .consume_gap_silence(frames)
                    .map_err(|e| format!("{e:?}"))?;
            } else {
                active.sample_remainder = 0;
            }
            Ok::<_, String>(())
        })();
        if let Err(error) = result {
            self.fail(error);
        }
    }
    /// Intent не меняет observed поля PlayerState. Seek вызывается только здесь.
    /// View-часть (zoom, фаза scrub, monitor) применяется здесь ровно один раз,
    /// а доставка до runtime — в `route_transport`, которую повторяет и replay отложенных.
    fn transport(&mut self, action: TransportAction, player: &mut PlayerState) {
        player.apply_view_action(action);
        self.route_transport(action, player);
    }
    /// Откладывает интент до установки нового runtime, сохраняя порядок.
    /// Переполнение — видимая ошибка: молча терять или бесконечно копить нельзя.
    fn defer_transport(&mut self, action: TransportAction) {
        if self.deferred.len() >= MAX_DEFERRED_TRANSPORT_INTENTS {
            self.fail("deferred transport queue is full; intent dropped");
            return;
        }
        self.deferred.push_back(action);
    }
    /// Доставка интента в active runtime без повторного применения view-действий.
    fn route_transport(&mut self, action: TransportAction, player: &mut PlayerState) {
        if matches!(
            action,
            TransportAction::FitToView | TransportAction::SetPreviewZoom(_)
        ) {
            return;
        }
        self.consume_audio();
        let Some(active) = self.active.as_mut() else {
            if action == TransportAction::ToggleAudioMonitoring {
                return;
            }
            if !self.retiring.is_empty() {
                self.defer_transport(action);
            } else {
                self.fail("playback unavailable");
            }
            return;
        };
        let result = (|| {
            let snapshot = active
                .clock
                .lock()
                .map_err(|_| "clock poisoned".to_owned())?
                .snapshot()
                .map_err(|e| format!("{e:?}"))?;
            let position = snapshot.position.time();
            let target = match action {
                TransportAction::TogglePlayback => {
                    let result =
                        if matches!(snapshot.state, ClockState::Playing | ClockState::Buffering) {
                            active.runtime.pause(&mut active.audio)
                        } else {
                            active.runtime.play(&mut active.audio)
                        };
                    let observed = result.map_err(|e| format!("{e:?}"))?;
                    player.observe_clock(observed);
                    active.observed = observed.state;
                    return Ok(());
                }
                TransportAction::Seek(at)
                | TransportAction::UpdateScrub(at)
                | TransportAction::EndScrub(at)
                | TransportAction::BeginScrub { at, .. } => at,
                TransportAction::GoToStart => Time::ZERO,
                TransportAction::GoToEnd => active.plan.duration(),
                TransportAction::StepFrames(frames) => {
                    let shift = active
                        .plan
                        .settings()
                        .frame_rate()
                        .frame_duration()
                        .ticks()
                        .checked_mul(i64::from(frames))
                        .ok_or("frame step overflow")?;
                    position
                        .checked_add(Time::from_ticks(shift))
                        .map_err(|e| format!("{e:?}"))?
                }
                TransportAction::ToggleAudioMonitoring => {
                    active
                        .audio
                        .set_monitor(if player.monitor_audio {
                            Monitor::Audible
                        } else {
                            Monitor::Off
                        })
                        .map_err(|e| format!("{e:?}"))?;
                    return Ok(());
                }
                TransportAction::FitToView | TransportAction::SetPreviewZoom(_) => {
                    return Ok(());
                }
            };
            let pause = !matches!(
                action,
                TransportAction::BeginScrub {
                    pause_playback: false,
                    ..
                } | TransportAction::UpdateScrub(_)
                    | TransportAction::EndScrub(_)
            );
            if pause {
                active
                    .runtime
                    .pause(&mut active.audio)
                    .map_err(|e| format!("{e:?}"))?;
            }
            let observed = active
                .runtime
                .seek(
                    ProjectTime::new(target.max(Time::ZERO).min(active.plan.duration())),
                    &mut active.audio,
                )
                .map_err(|e| format!("{e:?}"))?;
            player.observe_clock(observed);
            active.observed = observed.state;
            // Intent из панели приходит после turn: retained frame ещё не
            // подтверждает новую цель, поэтому требуется следующий poll.
            active.pending = true;
            player.mark_preview_pending(PreviewFramePresence::Missing);
            Ok::<_, String>(())
        })();
        if let Err(error) = result {
            player.mark_preview_failed();
            self.fail(error);
        }
    }
}
// Этот root содержит исключительно синхронную simulation. Закрытие приложения
// всё равно проходит original-owner return/release/shutdown, а не просто Drop
// worker handles. Асинхронный native shutdown требует отдельного shell workflow.
impl Drop for PlaybackBridge {
    fn drop(&mut self) {
        self.retire();
        for _ in 0..self.config.cleanup_turn_limit.get() {
            self.cleanup();
            if self.retiring.is_empty() {
                break;
            }
        }
        if !self.retiring.is_empty() || !self.orphans.is_empty() {
            eprintln!(
                "Playback simulation cleanup incomplete: retiring={}, unreturned={}",
                self.retiring.len(),
                self.orphans.len()
            );
        }
        for error in self.errors.drain(..) {
            eprintln!("{error}");
        }
    }
}
impl EditorApp {
    #[cfg(test)]
    pub(super) fn observe_playback_time(&self, time: f64) {
        self.playback.time.observe(time);
    }
    pub(super) fn pump_playback(&mut self, context: &egui::Context) {
        self.sync_preview();
        self.playback
            .turn(context, &mut self.frames, &mut self.state.player);
        for error in self.playback.errors.drain(..) {
            self.state.notify(error);
        }
        if self.playback.has_work()
            || matches!(
                self.state.player.preview_status(),
                PreviewStatus::Loading | PreviewStatus::Seeking | PreviewStatus::Stale
            )
        {
            context.request_repaint_after(self.config.playback.progress_interval);
        }
    }
    pub(super) fn route_playback_transport(&mut self, action: TransportAction) {
        self.sync_preview();
        self.playback.transport(action, &mut self.state.player);
    }
    pub(super) fn sync_playback_plan(&mut self) {
        self.playback
            .control
            .set_offline(self.save.unresolved_sources().iter().copied());
        self.playback.sync(
            self.controller.document(),
            self.controller.revision(),
            &mut self.state.player,
        );
        if self.controller.document().content_duration() == Time::ZERO {
            // Empty — отсутствие output, а не gap с удержанием старого кадра.
            self.frames.clear();
        }
    }
}
