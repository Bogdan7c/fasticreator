//! Воспроизведение глазами приложения: переводит команды панелей проигрывателю,
//! а его ответы — в состояние плеера и кадр превью.
//!
//! Правки документа не останавливают проигрывание: новая версия монтажа передаётся
//! проигрывателю только когда меняется то, что видно или слышно.
use super::{
    EditorApp, presentation::FramePresentation, sound_keeper::SoundKeeper, voice_recording::Heard,
};
use crate::ui::inspector::LivePreview;
use crate::{
    editor::DocumentRevision,
    engine::{
        TimelineBuilder,
        automation::SoundAutomation,
        plan::PlaybackPlan,
        playback::{DeviceFrame, DeviceStatus, PlaybackDevice},
        to_media_time, to_project_time,
        voice_cleaning::VoiceCleaning,
    },
    model::{
        ids::{ClipId, MediaId, TrackId},
        project::Project,
        time::Time,
    },
    state::{
        levels::PlaybackLevels,
        player::{
            ClockSnapshot, ClockState, PlayerState, PreviewFramePresence, PreviewStatus,
            ShuttleDirection, TransportAction,
        },
    },
    ui::notices,
};
use media_engine::{
    cleaning::CleaningProgress,
    error::EngineError,
    playback::PlaybackPhase,
    render::LayerIssue,
    time::MediaTime,
    timeline::{PixelSize, VoiceShelf},
};
use std::{collections::HashSet, sync::Arc, time::Instant};

/// Быстрее восьмикратной скорости глаз уже ничего не различает.
const MAX_SHUTTLE_RATE: f64 = 8.0;

/// Версия документа, которую проигрыватель уже получил.
struct Loaded {
    /// Режим наложения, на строке которого стоит мышь.
    preview: Option<LivePreview>,
    revision: DocumentRevision,
    offline: HashSet<MediaId>,
    plan: Arc<PlaybackPlan>,
}

/// Монтаж, который сейчас у проигрывателя, вместе с тем, что нужно для поиска речи в нём.
pub(super) struct PlayedMontage<'a> {
    pub(super) plan: &'a Arc<PlaybackPlan>,
    pub(super) automation: &'a Arc<SoundAutomation>,
    /// Материалы, файлов которых нет на месте.
    pub(super) offline: &'a HashSet<MediaId>,
    pub(super) position: Time,
}

pub(super) struct PlaybackBridge {
    /// Пусто только после закрытия приложения.
    device: Option<Box<dyn PlaybackDevice>>,
    loaded: Option<Loaded>,
    builder: TimelineBuilder,
    voices: Box<dyn VoiceCleaning>,
    phase: PlaybackPhase,
    rate: f64,
    position: MediaTime,
    /// Когда измерено `position`.
    measured_at: Option<Instant>,
    /// Где остановиться, если проигрывается выделенный отрезок.
    stop_at: Option<MediaTime>,
    /// Момент последнего кадра текущей версии монтажа.
    shown_at: Option<MediaTime>,
    /// Кадр получен, но ещё не показан: команда пришла посреди рисования панелей.
    arrived: Option<DeviceFrame>,
    /// О чём пользователю уже сказано: одна поломка — одно сообщение.
    reported: Vec<EngineError>,
    unreported: Vec<EngineError>,
}

impl PlaybackBridge {
    pub(super) fn new(device: Box<dyn PlaybackDevice>, voices: Box<dyn VoiceCleaning>) -> Self {
        Self {
            device: Some(device),
            loaded: None,
            builder: TimelineBuilder::default(),
            voices,
            phase: PlaybackPhase::Paused,
            rate: 1.0,
            position: MediaTime::ZERO,
            measured_at: None,
            stop_at: None,
            shown_at: None,
            arrived: None,
            reported: Vec::new(),
            unreported: Vec::new(),
        }
    }

    /// Останавливает потоки проигрывателя и возвращает видеокарте все кадры.
    pub(super) fn shutdown(&mut self) {
        self.device = None;
        // Начатая минута бросается на полпути: закрытие её не ждёт.
        self.voices.want(Vec::new());
        self.arrived = None;
        self.phase = PlaybackPhase::Paused;
    }

    /// Следующая синхронизация откроет документ как новый проект.
    pub(super) fn replace_document(&mut self) {
        self.loaded = None;
        self.reported.clear();
        self.unreported.clear();
    }

    pub(super) fn is_running(&self) -> bool {
        matches!(
            self.phase,
            PlaybackPhase::Playing | PlaybackPhase::Buffering
        )
    }

    /// Ждём ли кадр для места, где стоит плейхед.
    pub(super) fn awaits_frame(&self) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        let rate = loaded.plan.settings().frame_rate();
        let duration = loaded.plan.duration();
        if self.is_running() || duration <= Time::ZERO {
            return false;
        }
        // В самом конце монтажа показывается последний кадр.
        let last_tick = Time::from_ticks(duration.ticks() - 1);
        let frame_of = |at| rate.frame_index_at(to_project_time(at).min(last_tick));
        self.shown_at.map(frame_of) != Some(frame_of(self.position))
    }

    /// Передаёт проигрывателю новую версию монтажа, если она выглядит или звучит иначе.
    fn sync(
        &mut self,
        project: &Project,
        revision: DocumentRevision,
        offline: &[MediaId],
        preview: Option<&LivePreview>,
        sound: &mut SoundKeeper,
        player: &mut PlayerState,
    ) {
        let offline: HashSet<MediaId> = offline.iter().copied().collect();
        if let Some(loaded) = &self.loaded
            && loaded.revision == revision
            && loaded.offline == offline
            && loaded.preview.as_ref() == preview
            && !sound.has_news()
        {
            return;
        }
        let Some(device) = &mut self.device else {
            return;
        };
        let previewed = preview.map(|preview| preview.applied_to(project));
        let project = previewed.as_ref().unwrap_or(project);
        let plan = match PlaybackPlan::snapshot(project) {
            Ok(plan) => Arc::new(plan),
            Err(error) => {
                self.unreported
                    .push(EngineError::InvalidRequest(error.to_string()));
                player.mark_preview_failed();
                return;
            }
        };
        let previous = self.loaded.replace(Loaded {
            revision,
            offline: offline.clone(),
            preview: preview.cloned(),
            plan: plan.clone(),
        });
        // Маркеры, выделение и блокировка дорожек на картинку не влияют.
        let same = previous
            .as_ref()
            .is_some_and(|old| old.offline == offline && old.plan.has_same_playback_as(&plan));
        if same && !sound.has_news() {
            return;
        }
        // Новый файл мог ничего не изменить: тогда и проигрывателю сообщать нечего.
        let retuned = sound.consider(&plan);
        if same && !retuned {
            return;
        }
        let settings = plan.settings();
        let size = settings.preview_quality().frame_size(settings.frame_size());
        let output = PixelSize {
            width: size.width(),
            height: size.height(),
        };
        let timeline =
            Arc::new(
                self.builder
                    .build(&plan, &offline, sound.automation(), self.voices.shelf()),
            );
        self.voices.want(timeline.voices_to_clean(self.position));
        self.shown_at = None;
        self.reported.clear();
        if previous.is_some() {
            device.update(timeline, output);
        } else {
            self.arrived = None;
            device.open(timeline, output);
            device.set_muted(!player.monitor_audio);
        }
        self.observe(player);
    }

    /// Забирает у проигрывателя всё новое. Вызывать можно в любой момент кадра.
    fn observe(&mut self, player: &mut PlayerState) {
        let Some(device) = &mut self.device else {
            return;
        };
        let DeviceStatus {
            position,
            measured_at,
            phase,
            frame,
            levels,
            sound_issues,
            device_error,
        } = device.poll();
        self.position = position;
        self.measured_at = Some(measured_at);
        self.phase = phase;
        player.observe_clock(ClockSnapshot {
            position: to_project_time(position),
            state: match phase {
                PlaybackPhase::Paused => ClockState::Paused,
                PlaybackPhase::Buffering => ClockState::Buffering,
                PlaybackPhase::Playing => ClockState::Playing,
                PlaybackPhase::Ended => ClockState::Ended,
            },
            rate: self.rate,
        });
        let loudness = levels.loudness;
        let levels = PlaybackLevels::new(
            levels.output,
            levels.reduction_db,
            levels
                .tracks
                .iter()
                .map(|level| (TrackId::from_value(level.track), level.peaks)),
        );
        player.observe_levels(levels.with_loudness(loudness.short_term, loudness.integrated));
        self.collect_issues(&sound_issues);
        if let Some(reason) = device_error {
            self.report(EngineError::AudioDevice(reason));
        }
        if let Some(frame) = frame {
            self.shown_at = Some(frame.at);
            self.collect_issues(&frame.issues);
            self.arrived = Some(frame);
        }
        self.stop_at_range_end(player);
    }

    /// Какое место монтажа слышно и когда это измерено. `None` — сейчас не звучит ничего.
    pub(super) fn heard(&self) -> Option<Heard> {
        let is_heard = self.phase == PlaybackPhase::Playing && self.rate == 1.0;
        let at = self.measured_at.filter(|_| is_heard)?;
        let position = to_project_time(self.position);
        Some(Heard { position, at })
    }

    /// Как идёт очистка голоса клипа. `None`: клип о ней не просил.
    pub(super) fn cleaning_progress(&self, clip: ClipId) -> Option<CleaningProgress> {
        self.voices.progress(clip)
    }

    /// Где лежит очищенный звук.
    pub(super) fn voice_shelf(&self) -> &VoiceShelf {
        self.voices.shelf()
    }

    /// `None`: проигрыватель ещё ничего не получил.
    pub(super) fn montage<'a>(
        &'a self,
        automation: &'a Arc<SoundAutomation>,
    ) -> Option<PlayedMontage<'a>> {
        let loaded = self.loaded.as_ref()?;
        Some(PlayedMontage {
            plan: &loaded.plan,
            automation,
            offline: &loaded.offline,
            position: to_project_time(self.position),
        })
    }

    /// Проигрывание кто-то остановил посреди монтажа.
    pub(super) fn is_paused(&self) -> bool {
        self.phase == PlaybackPhase::Paused
    }

    /// Монтаж доиграл до конца сам.
    pub(super) fn has_ended(&self) -> bool {
        self.phase == PlaybackPhase::Ended
    }

    fn stop_at_range_end(&mut self, player: &mut PlayerState) {
        let Some(stop) = self.stop_at.filter(|stop| self.position >= *stop) else {
            return;
        };
        self.stop_at = None;
        if let Some(device) = &mut self.device {
            // Между опросами часы успевают уйти чуть дальше: возвращаемся ровно на край.
            device.pause();
            device.seek(stop);
            self.observe(player);
        }
    }

    fn collect_issues(&mut self, issues: &[LayerIssue]) {
        for issue in issues {
            self.report(issue.error.clone());
        }
    }

    fn report(&mut self, error: EngineError) {
        if !self.reported.contains(&error) {
            self.reported.push(error.clone());
            self.unreported.push(error);
        }
    }

    /// Показывает готовый кадр и обновляет подпись превью.
    fn turn(
        &mut self,
        context: &egui::Context,
        frames: &mut FramePresentation,
        player: &mut PlayerState,
    ) {
        self.observe(player);
        let is_empty = self
            .loaded
            .as_ref()
            .is_none_or(|loaded| loaded.plan.duration() <= Time::ZERO);
        let arrived = self.arrived.take();
        if is_empty {
            // Пустой монтаж — это отсутствие картинки, а не чёрный кадр.
            frames.clear();
        } else if let Some(frame) = arrived {
            frames.present(context, frame);
        }
        player.observe_preview_status(self.preview_status(frames, player));
    }

    fn preview_status(&self, frames: &FramePresentation, player: &PlayerState) -> PreviewStatus {
        let Some(loaded) = &self.loaded else {
            return PreviewStatus::NoFrame;
        };
        if loaded.plan.duration() <= Time::ZERO {
            return PreviewStatus::NoFrame;
        }
        let at = to_project_time(self.position);
        if loaded.plan.shows_any_of(&loaded.offline, at) {
            return PreviewStatus::Offline;
        }
        let presence = if frames.current().is_some() {
            PreviewFramePresence::Retained
        } else {
            PreviewFramePresence::Missing
        };
        if self.awaits_frame() {
            return player.pending_status(presence);
        }
        if self.phase == PlaybackPhase::Buffering {
            return PreviewStatus::Buffering;
        }
        match frames.current() {
            Some(frame) if !frame.issues().is_empty() => PreviewStatus::Failed,
            _ => PreviewStatus::Ready,
        }
    }

    fn transport(&mut self, action: TransportAction, player: &mut PlayerState) {
        player.apply_view_action(action);
        let (Some(device), Some(loaded)) = (&mut self.device, &self.loaded) else {
            return;
        };
        // Любая другая команда проигрывания отменяет остановку на краю отрезка.
        let keeps_range = matches!(
            action,
            TransportAction::FitToView
                | TransportAction::SetPreviewZoom(_)
                | TransportAction::ToggleAudioMonitoring
        );
        if !keeps_range {
            self.stop_at = None;
        }
        match action {
            TransportAction::FitToView | TransportAction::SetPreviewZoom(_) => return,
            TransportAction::ToggleAudioMonitoring => device.set_muted(!player.monitor_audio),
            TransportAction::PlayRange(range) => {
                self.rate = 1.0;
                device.seek(to_media_time(range.start()));
                device.play(self.rate);
                self.position = to_media_time(range.start());
                self.stop_at = Some(to_media_time(range.end()));
                return;
            }
            TransportAction::TogglePlayback => {
                if matches!(
                    self.phase,
                    PlaybackPhase::Playing | PlaybackPhase::Buffering
                ) {
                    device.pause();
                } else {
                    // В конце монтажа играть нечего: начинаем с начала, как все проигрыватели.
                    if self.position >= to_media_time(loaded.plan.duration()) {
                        device.seek(MediaTime::ZERO);
                    }
                    self.rate = 1.0;
                    device.play(self.rate);
                }
            }
            TransportAction::Shuttle(direction) => {
                let running = matches!(
                    self.phase,
                    PlaybackPhase::Playing | PlaybackPhase::Buffering
                );
                match shuttle_rate(running.then_some(self.rate), direction) {
                    Some(rate) => {
                        self.rate = rate;
                        device.play(rate);
                    }
                    None => device.pause(),
                }
            }
            TransportAction::GoToStart => {
                device.pause();
                device.seek(MediaTime::ZERO);
            }
            TransportAction::GoToEnd => {
                device.pause();
                device.seek(to_media_time(loaded.plan.duration()));
            }
            TransportAction::StepFrames(frames) => {
                device.pause();
                let rate = loaded.plan.settings().frame_rate();
                let position = to_project_time(device.poll_position());
                device.seek(to_media_time(step_frames(rate, position, frames)));
            }
            TransportAction::Seek(at)
            | TransportAction::BeginScrub {
                at,
                pause_playback: true,
            } => {
                device.pause();
                device.seek(to_media_time(at));
            }
            TransportAction::BeginScrub { at, .. }
            | TransportAction::UpdateScrub(at)
            | TransportAction::EndScrub(at) => device.seek(to_media_time(at)),
        }
        self.observe(player);
    }
}

/// Правило клавиш J, K, L: повтор в ту же сторону удваивает скорость,
/// встречное направление начинает с обычной. `None` — остановиться.
fn shuttle_rate(current: Option<f64>, direction: ShuttleDirection) -> Option<f64> {
    let sign = match direction {
        ShuttleDirection::Stop => return None,
        ShuttleDirection::Forward => 1.0,
        ShuttleDirection::Backward => -1.0,
    };
    Some(match current {
        Some(rate) if rate * sign > 0.0 => (rate * 2.0).clamp(-MAX_SHUTTLE_RATE, MAX_SHUTTLE_RATE),
        _ => sign,
    })
}

/// Начало кадра, отстоящего на `frames` от того, где стоит плейхед.
fn step_frames(rate: crate::model::settings::FrameRate, from: Time, frames: i32) -> Time {
    let index = i64::try_from(rate.frame_index_at(from)).unwrap_or(i64::MAX);
    let ratio = rate.ratio();
    let rate = media_engine::time::FrameRate {
        numerator: u32::try_from(ratio.numerator()).unwrap_or(u32::MAX),
        denominator: u32::try_from(ratio.denominator()).unwrap_or(u32::MAX),
    };
    to_project_time(rate.frame_start(index.saturating_add(i64::from(frames)).max(0)))
}

impl EditorApp {
    pub(super) fn pump_playback(&mut self, context: &egui::Context) {
        self.sync_playback_plan();
        self.playback
            .turn(context, &mut self.frames, &mut self.state.player);
        for error in std::mem::take(&mut self.playback.unreported) {
            eprintln!("Playback: {error}");
            self.state.notify(notices::engine_error_text(&error));
        }
    }

    pub(super) fn route_playback_transport(&mut self, action: TransportAction) {
        self.sync_playback_plan();
        self.playback.transport(action, &mut self.state.player);
    }

    /// Показывает правку под мышью. Документ, история и автосохранение о нём не знают.
    pub(super) fn show_live_preview(
        &mut self,
        preview: Option<LivePreview>,
        context: &egui::Context,
    ) {
        if self.preview != preview {
            self.preview = preview;
            context.request_repaint();
        }
    }

    pub(super) fn sync_playback_plan(&mut self) {
        self.playback.sync(
            self.controller.document(),
            self.controller.revision(),
            self.save.unresolved_sources(),
            self.preview.as_ref(),
            &mut self.sound,
            &mut self.state.player,
        );
    }
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;
