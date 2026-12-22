//! Воспроизведение глазами приложения: переводит команды панелей проигрывателю,
//! а его ответы — в состояние плеера и кадр превью.
//!
//! Правки документа не останавливают проигрывание: новая версия монтажа передаётся
//! проигрывателю только когда меняется то, что видно или слышно.
use super::{EditorApp, presentation::FramePresentation};
use crate::ui::inspector::BlendPreview;
use crate::{
    editor::DocumentRevision,
    engine::{
        build_timeline,
        plan::PlaybackPlan,
        playback::{DeviceFrame, DeviceStatus, PlaybackDevice},
        to_media_time, to_project_time,
    },
    model::{ids::MediaId, project::Project, time::Time},
    state::player::{
        ClockSnapshot, ClockState, PlayerState, PreviewFramePresence, PreviewStatus,
        ShuttleDirection, TransportAction,
    },
    ui::notices,
};
use media_engine::{
    error::EngineError, playback::PlaybackPhase, render::LayerIssue, time::MediaTime,
    timeline::PixelSize,
};
use std::{collections::HashSet, sync::Arc};

/// Быстрее восьмикратной скорости глаз уже ничего не различает.
const MAX_SHUTTLE_RATE: f64 = 8.0;

/// Версия документа, которую проигрыватель уже получил.
struct Loaded {
    /// Режим наложения, на строке которого стоит мышь.
    blend_preview: Option<BlendPreview>,
    revision: DocumentRevision,
    offline: HashSet<MediaId>,
    plan: Arc<PlaybackPlan>,
}

pub(super) struct PlaybackBridge {
    /// Пусто только после закрытия приложения.
    device: Option<Box<dyn PlaybackDevice>>,
    loaded: Option<Loaded>,
    phase: PlaybackPhase,
    rate: f64,
    position: MediaTime,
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
    pub(super) fn new(device: Box<dyn PlaybackDevice>) -> Self {
        Self {
            device: Some(device),
            loaded: None,
            phase: PlaybackPhase::Paused,
            rate: 1.0,
            position: MediaTime::ZERO,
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
        blend_preview: Option<&BlendPreview>,
        player: &mut PlayerState,
    ) {
        let offline: HashSet<MediaId> = offline.iter().copied().collect();
        if let Some(loaded) = &self.loaded
            && loaded.revision == revision
            && loaded.offline == offline
            && loaded.blend_preview.as_ref() == blend_preview
        {
            return;
        }
        let Some(device) = &mut self.device else {
            return;
        };
        let previewed = blend_preview.map(|preview| with_blend(project, preview));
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
            blend_preview: blend_preview.cloned(),
            plan: plan.clone(),
        });
        // Маркеры, выделение и блокировка дорожек на картинку не влияют.
        if previous
            .as_ref()
            .is_some_and(|old| old.offline == offline && old.plan.has_same_playback_as(&plan))
        {
            return;
        }
        let settings = plan.settings();
        let size = settings.preview_quality().frame_size(settings.frame_size());
        let output = PixelSize {
            width: size.width(),
            height: size.height(),
        };
        let timeline = Arc::new(build_timeline(&plan, &offline));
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
            phase,
            frame,
            levels,
            sound_issues,
            device_error,
        } = device.poll();
        self.position = position;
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
        player.observe_levels(levels);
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

/// Копия монтажа, где у клипов уже выбран показываемый режим.
fn with_blend(project: &Project, preview: &BlendPreview) -> Project {
    let mut project = project.clone();
    for id in &preview.clips {
        let Some(clip) = project.clip(*id) else {
            continue;
        };
        let mut style = clip.style().clone();
        style.blend = preview.mode;
        // Запертый клип останется прежним: у него и список закрыт.
        if let Err(error) = project.set_clip_style(*id, style) {
            eprintln!("Blend preview: {error:?}");
        }
    }
    project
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

    /// Показывает режим под мышью. Документ, история и автосохранение о нём не знают.
    pub(super) fn show_blend_preview(
        &mut self,
        preview: Option<BlendPreview>,
        context: &egui::Context,
    ) {
        if self.blend_preview != preview {
            self.blend_preview = preview;
            context.request_repaint();
        }
    }

    pub(super) fn sync_playback_plan(&mut self) {
        self.playback.sync(
            self.controller.document(),
            self.controller.revision(),
            self.save.unresolved_sources(),
            self.blend_preview.as_ref(),
            &mut self.state.player,
        );
    }
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;
