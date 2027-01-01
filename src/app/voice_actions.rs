//! Запись голоса глазами окна: начать, вести вместе с проигрыванием и поставить дубль на монтаж.
use super::EditorApp;
use super::playback_bridge::changes_view_only;
use super::voice_recording::{
    Accompaniment, LastWord, StartedBy, VoiceRecording, VoiceStep, is_take,
};
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::{ports::input::engine_failed, recorder::folder_for, to_project_time};
use crate::model::difference::DocumentObject;
use crate::model::ids::TrackId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{MediaPlace, Project};
use crate::model::time::TimeRange;
use crate::state::player::{PlayOrder, TransportAction};
use crate::state::voice::VoiceView;
use crate::ui::notices;
use egui::{Context, Key, Modifiers};
use kernel::reasons;
use media_engine::{error::EngineError, recording::Take};
use protocol::{ObjectId, Refusal, RefusalCode, window::VoiceRecordingEnd};
use std::path::{Path, PathBuf};

impl EditorApp {
    /// Кнопка записи: начинает, а повторное нажатие заканчивает. Во время отсчёта — отменяет.
    pub(super) fn toggle_voice_recording(&mut self) {
        match &self.voice {
            None => self.start_voice_recording(StartedBy::Person),
            Some(_) => self.wind_up_voice_recording(),
        }
    }

    /// Папка записей этого проекта. `None` — хранить их негде.
    pub(super) fn voice_folder(&self) -> Option<PathBuf> {
        folder_for(self.save.location(), self.data_folder.as_deref())
    }

    pub(super) fn start_voice_recording(&mut self, by: StartedBy) {
        self.finish_open_crop();
        self.pause_playback();
        let Some(folder) = self.voice_folder() else {
            let why = "no folder for recordings";
            return self.state.notify(notices::no_place_for_voice(why));
        };
        self.voice_end = None;
        let rate = self.controller.document().settings().frame_rate();
        let start = rate.frame_start_at(self.state.player.playhead());
        let run = self.microphone.start(folder);
        let voice = VoiceRecording::new(run, start, by, self.turn_of_request());
        self.state.voice = Some(voice.view());
        self.voice = Some(voice);
    }

    fn pause_playback(&mut self) {
        self.route_playback_transport(TransportAction::Pause);
    }

    fn finish_voice_recording(&mut self) {
        // Открытая обрезка держит документ, и дубль не смог бы встать на место.
        self.finish_open_crop();
        let asked = self.turn_of_request();
        if let Some(voice) = &mut self.voice {
            voice.finish(asked);
            self.pause_playback();
        }
    }

    /// Заканчивает запись, а во время отсчёта отменяет её.
    pub(super) fn wind_up_voice_recording(&mut self) {
        match &self.voice {
            Some(voice) if voice.is_rolling() => self.finish_voice_recording(),
            Some(voice) if !voice.is_finishing() => self.cancel_voice_recording(),
            _ => {}
        }
    }

    /// Отсчёт прервали: сказано ещё ничего не было, файл не нужен.
    fn cancel_voice_recording(&mut self) {
        self.state.voice = None;
        if let Some(voice) = self.voice.take() {
            voice.abandon();
        }
        self.voice_end = Some(VoiceRecordingEnd::Cancelled);
        self.state.notify(notices::RECORDING_CANCELLED);
    }

    /// Дальше будет другой монтаж или закрытие окна: сказанное встаёт на место прямо сейчас.
    pub(super) fn keep_voice_take_now(&mut self) {
        let asked = self.turn_of_request();
        let Some(voice) = &mut self.voice else {
            return;
        };
        if !voice.is_rolling() && !voice.is_finishing() {
            return self.cancel_voice_recording();
        }
        let last_word = voice.finish_now(asked);
        self.pause_playback();
        if self.controller.gesture_active() {
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
        match last_word {
            LastWord::Take(take) => self.place_voice_take(&take),
            LastWord::Failed(error) => self.report_voice_failure(&error),
            LastWord::StillSaving => {
                // Отпускают, а не ждут: зависший диск держал бы и закрытие окна.
                if let Some(voice) = self.voice.take() {
                    voice.leave();
                }
                self.end_voice_recording();
                self.voice_end = Some(VoiceRecordingEnd::StillSaving);
                self.state.notify(notices::RECORDING_STILL_SAVED);
            }
        }
    }

    fn report_voice_failure(&mut self, error: &EngineError) {
        self.end_voice_recording();
        eprintln!("Запись голоса: {error}");
        self.voice_end = Some(VoiceRecordingEnd::Failed {
            refusal: engine_failed(error),
        });
        self.state.notify(match error {
            // Не записано ничего: диск не дал завести файл.
            EngineError::Output { reason, .. } => notices::no_place_for_voice(reason),
            error => notices::engine_error_text(error),
        });
    }

    fn end_voice_recording(&mut self) {
        self.voice = None;
        self.state.voice = None;
    }

    /// Команда проигрывания во время записи её заканчивает. Отвечает, выполнена ли уже команда.
    pub(super) fn voice_takes_over(&mut self, action: TransportAction) -> bool {
        if self.voice.is_none() || changes_view_only(action) {
            return false;
        }
        self.wind_up_voice_recording();
        // Пробел значит «стоп»: монтаж уже остановлен, и пускать его снова незачем.
        matches!(
            action,
            TransportAction::TogglePlayback | TransportAction::Pause
        )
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

    /// Что отняло у программы право на идущую запись. `None` — запись в силе или она человека.
    fn voice_lapse(&self) -> Option<Refusal> {
        let allowed = self.voice.as_ref()?.started_by().warrant()?;
        self.controller.host().lapse_of(allowed)
    }

    /// Программа лишилась права: микрофон выключают сразу. Отсчёт отменяют, а сказанное дописывают в файл, но на монтаж от её
    /// имени оно не встанет.
    fn halt_voice_without_right(&mut self) {
        match &self.voice {
            Some(voice) if voice.is_rolling() => self.finish_voice_recording(),
            Some(voice) if !voice.is_finishing() => {
                self.cancel_voice_recording();
                self.state.notify(notices::RECORDING_RIGHT_TAKEN);
            }
            _ => {}
        }
    }

    pub(super) fn follow_voice_recording(&mut self, context: &Context) {
        if self.voice_lapse().is_some() {
            self.halt_voice_without_right();
        }
        // Окно с вопросом забирает клавиши и закрывает кнопку: запись под ним было бы не остановить.
        if self.voice.is_some() && self.modal_blocks_editor_input() {
            self.wind_up_voice_recording();
        }
        let asked = self.turn_of_request();
        let (Some(voice), Some(view)) = (&mut self.voice, &mut self.state.voice) else {
            return;
        };
        // Отсчёт, волна и ожидание файла меняются сами, без ввода.
        context.request_repaint();
        if voice.needs_playback() {
            match self.playback.heard() {
                Some(heard) => voice.hear(heard),
                None if self.playback.has_ended() => voice.outlive_montage(),
                // Монтаж остановил кто-то другой: говорить дальше не под что.
                None if voice.has_played() && self.playback.is_paused() => voice.finish(asked),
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
                self.report_voice_failure(&error);
            }
        }
    }

    /// Пускает монтаж с места записи. В самом его конце играть нечего: голос пишется в тишине.
    fn start_accompaniment(&mut self) -> Accompaniment {
        let end = self.controller.document().content_duration();
        if self.state.player.playhead() >= end {
            return Accompaniment::Nothing;
        }
        self.route_playback_transport(TransportAction::Play(PlayOrder::FROM_HERE));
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
        // Пока файл дописывался, могли выбрать другое: тогда дубль встаёт молча.
        let asked = self.voice.as_ref().map(VoiceRecording::asked);
        let asked = asked.unwrap_or_else(|| self.turn_of_request());
        let has_stuttered = self
            .voice
            .as_ref()
            .is_some_and(VoiceRecording::has_stuttered);
        // Право сверяют в миг результата: пока файл дописывался, его могли отобрать.
        let lapse = self.voice_lapse();
        let recording = self.voice.take();
        self.end_voice_recording();
        let name = take_name(&take.path);
        let Some(place) = place else {
            return self.keep_or_forget(take, &name, recording);
        };
        if let Some(refusal) = lapse {
            self.voice_end = Some(VoiceRecordingEnd::Failed { refusal });
            let why = notices::RECORDING_RIGHT_TAKEN;
            return self.state.notify(notices::voice_kept_aside(&name, why));
        }
        let still_sounds = {
            let document = self.controller.document();
            document.keeps_voice_takes_sounding(place.timeline, is_take)
        };
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new(&name, streams, to_project_time(take.length))
            .with_path(&take.path.to_string_lossy());
        let command = EditorCommand::AddVoiceTake {
            source,
            place,
            older,
        };
        let Some(done) = self.answering(asked, |app| app.carry_out(command)) else {
            // Файл остаётся на диске, и человек должен это знать: его можно добавить обычным импортом.
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::VOICE_NOT_PLACED);
            self.voice_end = Some(VoiceRecordingEnd::Failed { refusal });
            let why = self.state.last_notice.clone().unwrap_or_default();
            return self.state.notify(notices::voice_kept_aside(&name, &why));
        };
        let clip = done.created().find_map(|object| match object {
            DocumentObject::Clip(clip) => Some(clip),
            _ => None,
        });
        self.voice_end = clip.map(|clip| VoiceRecordingEnd::Placed {
            clip: ObjectId::Clip(clip.value()),
            interrupted: take.interrupted.as_ref().map(engine_failed),
        });
        let mut said = notices::voice_recorded(&name, take.interrupted.as_ref());
        if has_stuttered {
            said.push_str(notices::RECORDING_STUTTERED);
        }
        if still_sounds {
            said.push_str(notices::OLDER_TAKE_SOUNDS);
        }
        self.state.notify(said);
    }

    /// После отсчёта ничего не записано. Остановил сам человек — файл не нужен. Оборвала беда — его не трогают: на отсчёте могли успеть сказать и важное.
    fn keep_or_forget(&mut self, take: &Take, name: &str, recording: Option<VoiceRecording>) {
        if let Some(trouble) = &take.interrupted {
            self.voice_end = Some(VoiceRecordingEnd::Failed {
                refusal: engine_failed(trouble),
            });
            let why = notices::engine_error_text(trouble);
            return self.state.notify(notices::voice_kept_aside(name, &why));
        }
        // Файл уберут в стороне: диск бывает медленным.
        if let Some(recording) = recording {
            recording.abandon();
        }
        self.voice_end = Some(VoiceRecordingEnd::NothingSaid);
        self.state.notify(notices::NOTHING_RECORDED);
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
