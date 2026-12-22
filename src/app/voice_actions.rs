//! Запись голоса глазами окна: начать, вести вместе с проигрыванием и поставить дубль на монтаж.
use super::EditorApp;
use super::voice_recording::{Accompaniment, VoiceRecording, VoiceStep, is_take, new_take_path};
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::to_project_time;
use crate::model::ids::TrackId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{MediaPlace, Project};
use crate::model::time::TimeRange;
use crate::state::player::TransportAction;
use crate::state::voice::VoiceView;
use crate::ui::notices;
use egui::{Context, Key, Modifiers};
use media_engine::recording::Take;
use std::path::Path;

impl EditorApp {
    /// Кнопка записи: начинает, а повторное нажатие заканчивает. Во время отсчёта — отменяет.
    pub(super) fn toggle_voice_recording(&mut self) {
        match &self.voice {
            None => self.start_voice_recording(),
            Some(voice) if voice.is_rolling() => self.finish_voice_recording(),
            Some(voice) if voice.is_finishing() || voice.is_cancelled() => {}
            Some(_) => self.cancel_voice_recording(),
        }
    }

    fn start_voice_recording(&mut self) {
        self.finish_open_crop();
        self.pause_playback();
        let path = match new_take_path(self.save.location(), self.data_folder.as_deref()) {
            Ok(path) => path,
            Err(error) => return self.state.notify(notices::no_place_for_voice(&error)),
        };
        let rate = self.controller.document().settings().frame_rate();
        let start = rate.frame_start_at(self.state.player.playhead());
        let voice = VoiceRecording::new(self.microphone.start(path), start);
        self.state.voice = Some(voice.view());
        self.voice = Some(voice);
    }

    fn pause_playback(&mut self) {
        if self.state.player.is_playing() {
            self.route_playback_transport(TransportAction::TogglePlayback);
        }
    }

    fn finish_voice_recording(&mut self) {
        if let Some(voice) = &mut self.voice {
            voice.finish();
            self.pause_playback();
        }
    }

    /// Отсчёт прервали: сказано ещё ничего не было, файл не нужен.
    fn cancel_voice_recording(&mut self) {
        self.state.voice = None;
        if let Some(voice) = &mut self.voice {
            voice.cancel();
        }
        self.state.notify(notices::RECORDING_CANCELLED);
    }

    /// Дальше будет другой монтаж или закрытие окна: сказанное встаёт на место прямо сейчас.
    pub(super) fn keep_voice_take_now(&mut self) {
        let Some(voice) = &mut self.voice else {
            return;
        };
        let is_kept = voice.is_rolling() || voice.is_finishing();
        let take = voice.finish_now();
        if !is_kept {
            // Отсчёт или уже брошенная запись: сказано ещё ничего не было.
            if let Some(take) = take {
                remove_take(&take);
            }
            return self.end_voice_recording();
        }
        self.pause_playback();
        if self.controller.gesture_active() {
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
        match take {
            Some(take) => self.place_voice_take(&take),
            None => {
                self.end_voice_recording();
                self.state.notify(notices::NOTHING_RECORDED);
            }
        }
    }

    fn end_voice_recording(&mut self) {
        self.voice = None;
        self.state.voice = None;
    }

    /// Команда проигрывания во время записи её заканчивает. Отвечает, выполнена ли уже команда.
    pub(super) fn voice_takes_over(&mut self, action: TransportAction) -> bool {
        let changes_view_only = matches!(
            action,
            TransportAction::FitToView
                | TransportAction::SetPreviewZoom(_)
                | TransportAction::ToggleAudioMonitoring
        );
        let Some(voice) = self.voice.as_ref().filter(|_| !changes_view_only) else {
            return false;
        };
        let was_cancelled = voice.is_cancelled();
        if voice.is_rolling() {
            self.finish_voice_recording();
        } else if !voice.is_finishing() && !voice.is_cancelled() {
            self.cancel_voice_recording();
        }
        // Пробел значит «стоп»: монтаж уже остановлен, и пускать его снова незачем.
        !was_cancelled && action == TransportAction::TogglePlayback
    }

    /// Escape отменяет отсчёт, а идущую запись заканчивает: сказанное не пропадает.
    pub(super) fn stop_voice_by_escape(&mut self, ui: &egui::Ui) -> bool {
        let is_asked = self.state.voice.is_some()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if is_asked {
            self.toggle_voice_recording();
        }
        is_asked
    }

    pub(super) fn follow_voice_recording(&mut self, context: &Context) {
        let Some(voice) = &mut self.voice else {
            return;
        };
        // Отсчёт, волна и ожидание файла меняются сами, без ввода.
        context.request_repaint();
        let Some(view) = self.state.voice.as_mut().filter(|_| !voice.is_cancelled()) else {
            return self.drop_cancelled_voice();
        };
        if voice.needs_playback() {
            match self.playback.heard() {
                Some(heard) => voice.hear(heard),
                // Монтаж остановил кто-то другой: говорить дальше не под что.
                None if voice.has_played() && self.playback.is_paused() => voice.finish(),
                None => {}
            }
        }
        let now = context.input(|input| input.time);
        let step = voice.advance(now, view);
        let interrupted = voice.needs_playback();
        view.track = shown_track(self.controller.document(), view);
        match step {
            None => {}
            Some(VoiceStep::Go) => {
                let accompaniment = self.start_accompaniment();
                if let Some(voice) = &mut self.voice {
                    voice.roll(accompaniment, now);
                }
            }
            // Посреди жеста документ не меняется: дубль подождёт, рука ещё тянет ползунок.
            Some(VoiceStep::Done(_)) if self.controller.gesture_active() => {}
            Some(VoiceStep::Done(take)) => {
                // Микрофон отключился сам: монтаж ещё играет. Иначе он уже остановлен, а если
                // снова идёт, его пустил человек.
                if interrupted {
                    self.pause_playback();
                }
                self.place_voice_take(&take);
            }
            Some(VoiceStep::Failed(error)) => {
                if interrupted {
                    self.pause_playback();
                }
                self.end_voice_recording();
                eprintln!("Запись голоса: {error}");
                self.state.notify(notices::engine_error_text(&error));
            }
        }
    }

    /// Убирает файл брошенной записи, как только микрофон его отпустит.
    fn drop_cancelled_voice(&mut self) {
        let outcome = self
            .voice
            .as_ref()
            .and_then(|voice| voice.cancelled_outcome());
        if let Some(outcome) = outcome {
            // Отказ микрофона уже неважен: запись отменили, а пустой файл движок убрал сам.
            if let Ok(take) = outcome {
                remove_take(&take);
            }
            self.end_voice_recording();
        }
    }

    /// Пускает монтаж с места записи. В самом его конце играть нечего: голос пишется в тишине.
    fn start_accompaniment(&mut self) -> Accompaniment {
        let end = self.controller.document().content_duration();
        if self.state.player.playhead() >= end {
            return Accompaniment::Nothing;
        }
        self.route_playback_transport(TransportAction::TogglePlayback);
        Accompaniment::Montage
    }

    fn place_voice_take(&mut self, take: &Take) {
        let document = self.controller.document();
        let rate = document.settings().frame_rate();
        let place = self
            .voice
            .as_ref()
            .and_then(|voice| voice.place(take, rate));
        let older = document.voice_takes(is_take);
        self.end_voice_recording();
        let Some(place) = place else {
            remove_take(take);
            return self.state.notify(notices::NOTHING_RECORDED);
        };
        let name = take_name(&take.path);
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new(&name, streams, to_project_time(take.length))
            .with_path(&take.path.to_string_lossy());
        let command = EditorCommand::AddVoiceTake {
            source,
            place,
            older,
        };
        match self.controller.apply(command) {
            Ok(outcome) => {
                self.follow_change(outcome.change());
                let said = notices::voice_recorded(&name, take.interrupted.as_ref());
                self.state.notify(said);
            }
            // Файл остаётся на диске: его можно добавить обычным импортом.
            Err(error) => self.state.notify(notices::command_error_text(&error)),
        }
    }
}

/// Дорожка, на которую дубль встал бы сейчас. `None` — для него появится новая.
fn shown_track(document: &Project, view: &VoiceView) -> Option<TrackId> {
    let end = view.start.checked_add(view.elapsed).ok()?;
    let range = TimeRange::new(view.start, end).ok()?;
    match document.place_for_voice(range, &document.voice_takes(is_take)) {
        MediaPlace::Track(track) => Some(track),
        MediaPlace::NewTrack(_) => None,
    }
}

fn take_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or(path.as_os_str());
    stem.to_string_lossy().into_owned()
}

/// Убирает файл, который только что записали и который никому не нужен.
fn remove_take(take: &Take) {
    if let Err(error) = std::fs::remove_file(&take.path) {
        eprintln!("Не удалось убрать {}: {error}", take.path.display());
    }
}
