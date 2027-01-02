//! Запись голоса глазами окна: начать, вести вместе с проигрыванием и закончить. Готовый дубль ставит на монтаж [`super::voice_takes`].
use super::EditorApp;
use super::playback_bridge::changes_view_only;
use super::voice_recording::{
    Accompaniment, LastWord, StartedBy, VoiceRecording, VoiceStart, VoiceStep, is_take,
};
use crate::editor::EditorAction;
use crate::engine::recorder::{VoiceOrder, folders_for};
use crate::model::ids::TrackId;
use crate::model::project::{MediaPlace, OtherTakes, Project};
use crate::model::time::TimeRange;
use crate::session::window::DeviceSigns;
use crate::state::player::{PlayOrder, TransportAction};
use crate::state::voice::VoiceView;
use crate::terminal::say;
use crate::ui::notices;
use egui::{Context, Key, Modifiers};
use media_engine::recording::TakeFolders;
use protocol::{Refusal, window::VoiceRecordingEnd};
use std::time::{Duration, Instant};

/// Столько окно вправе простоять, чтобы дубль встал сразу: обычному диску хватает с избытком, а человек задержки не видит. Не настройка: дубль не пропадёт при любом ответе.
const UNNOTICED: Duration = Duration::from_millis(200);
/// Столько ждут молчащий диск, когда окно закрывает система: от неё самой осталось несколько секунд, и надо успеть записать голос в другом месте.
const HURRIED_DISK_ANSWERS_WITHIN: Duration = Duration::from_millis(1500);
/// Как часто смотреть, не дописались ли записи, когда дальше ждать уже нечего.
const LOOKS_EVERY: Duration = Duration::from_millis(10);

impl EditorApp {
    /// Кнопка записи: начинает, а повторное нажатие заканчивает. Во время отсчёта — отменяет, и просьбу программы, которая ещё ждёт, тоже.
    pub(super) fn toggle_voice_recording(&mut self) {
        if self.cancel_asked_voice() {
            return;
        }
        match &self.voice {
            None => {
                self.start_voice_recording(StartedBy::Person);
                #[cfg(test)]
                super::reached::note_voice(self.voice.is_some());
            }
            Some(_) => {
                #[cfg(test)]
                super::reached::note("voice.stop");
                self.wind_up_voice_recording();
            }
        }
    }

    /// Папки записей этого проекта. `None` — хранить их негде.
    pub(super) fn voice_folders(&self) -> Option<TakeFolders> {
        folders_for(self.save.location(), self.data_folder.as_deref())
    }

    pub(super) fn start_voice_recording(&mut self, by: StartedBy) {
        // Прошлая запись закончена, но устройство ещё не отпустило: вторую рядом с ней оно не откроет, а человек не понял бы, какая из них слушает.
        if self
            .leaving_voices
            .iter()
            .any(VoiceRecording::is_microphone_open)
        {
            return self.state.notify(notices::MICROPHONE_STILL_CLOSES);
        }
        self.finish_open_crop();
        self.pause_playback();
        let Some(folders) = self.voice_folders() else {
            let why = "no folder for recordings";
            return self.state.notify(notices::no_place_for_voice(why));
        };
        self.voice_end = None;
        let settings = self.workspace.settings().voice;
        let rate = self.controller.document().settings().frame_rate();
        let cutoff = by.cutoff(self.controller.host());
        let begun = VoiceStart {
            turn: self.take_turns.next(),
            project: self.controller.project_turn(),
            seat: self.controller.seat(),
            at: rate.frame_start_at(self.state.player.playhead()),
            started_by: by,
            asked: self.turn_of_request(),
            countdown: settings.countdown(),
        };
        let order = VoiceOrder {
            folders,
            rules: settings.rules(),
        };
        if let StartedBy::Program { held, .. } = &begun.started_by {
            held.is_starting();
        }
        let run = self.microphone.start(order, cutoff);
        let voice = VoiceRecording::new(run, begun);
        let signs = DeviceSigns {
            light: voice.light(),
            speech: voice.speech(),
        };
        self.window_teller.desk().listens(signs.clone());
        if let StartedBy::Program { held, .. } = voice.started_by() {
            held.listens(signs);
        }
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

    /// Заканчивает запись, а во время отсчёта отменяет её. Чем из двух это будет, решает сказанное, а не то, докуда дошли кадры окна.
    pub(super) fn wind_up_voice_recording(&mut self) {
        match &self.voice {
            None => {
                self.cancel_asked_voice();
            }
            Some(voice) if voice.is_speaking() => self.finish_voice_recording(),
            Some(voice) if !voice.is_finishing() => self.cancel_voice_recording(),
            _ => {}
        }
    }

    /// Отсчёт прервали: сказано ещё ничего не было, файл не нужен.
    fn cancel_voice_recording(&mut self) {
        if let Some(voice) = self.end_voice_recording() {
            self.let_voice_go(voice);
        }
        self.voice_end = Some(VoiceRecordingEnd::Cancelled);
        self.state.notify(notices::RECORDING_CANCELLED);
    }

    /// Дальше будет другой проект или экспорт: сказанное встаёт на место прямо сейчас.
    pub(super) fn keep_voice_take_now(&mut self) {
        self.keep_voice_take(self.last_work.voice_is_kept_until());
    }

    /// Дальше будет другой монтаж, ветка того же проекта или закрытие окна: оно само дождётся записанного. Ждать файл незачем: адрес дубля записан, и туда он встанет, когда допишется.
    pub(super) fn keep_voice_take_soon(&mut self) {
        self.keep_voice_take(Instant::now() + UNNOTICED);
    }

    fn keep_voice_take(&mut self, until: Instant) {
        match &self.voice {
            None => {
                self.cancel_asked_voice();
            }
            Some(voice) if voice.is_speaking() || voice.is_finishing() => {
                self.place_voice_now(until);
            }
            Some(_) => self.cancel_voice_recording(),
        }
    }

    /// То же, когда окно закрывает система. Отсчёт человек не отменял, и на нём могли уже говорить: файл остаётся на диске.
    pub(super) fn keep_voice_at_the_end(&mut self) {
        // Микрофон ещё не включали: сохранять нечего.
        self.cancel_asked_voice();
        let is_counting =
            |voice: &mut VoiceRecording| !voice.is_speaking() && !voice.is_finishing();
        let asked = self.turn_of_request();
        // Система ждать не будет: молчащий диск меняют на запасной раньше, чем велит настройка.
        let runs = self.voice.iter().chain(&self.leaving_voices);
        runs.for_each(|voice| voice.hurries(HURRIED_DISK_ANSWERS_WITHIN));
        let Some(mut voice) = self.voice.take_if(is_counting) else {
            self.place_voice_now(self.last_work.voice_is_kept_until());
            return self.wait_for_leaving_voices();
        };
        self.state.voice = None;
        if let LastWord::Take(take) = voice.finish_now(asked, self.last_work.voice_is_kept_until())
        {
            let kept = take
                .parts
                .iter()
                .map(|part| part.path.display().to_string());
            say(format_args!(
                "The voice recording is kept in {}",
                kept.collect::<Vec<_>>().join(", ")
            ));
        }
    }

    /// Записи, которых окно не дождалось раньше. Сколько даст система, столько их и ждут.
    fn wait_for_leaving_voices(&mut self) {
        let until = self.last_work.voice_is_kept_until();
        while self.unsaved_voice().is_some() && Instant::now() < until {
            std::thread::sleep(LOOKS_EVERY);
        }
        self.follow_leaving_voices();
    }

    fn place_voice_now(&mut self, until: Instant) {
        let asked = self.turn_of_request();
        let Some(voice) = &mut self.voice else {
            return;
        };
        let last_word = voice.finish_now(asked, until);
        self.pause_playback();
        if self.controller.gesture_active() {
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
        let Some(voice) = self.end_voice_recording() else {
            return;
        };
        match last_word {
            LastWord::Take(take) => self.place_voice_take(&take, voice),
            LastWord::Failed(error) => self.report_voice_failure(&error, voice),
            LastWord::StillSaving => {
                // Отпускают, а не ждут: зависший диск держал бы и окно. Микрофон уже закрывают, а дубль встанет на место, когда допишется.
                self.leaving_voices.push(voice);
                self.voice_end = Some(VoiceRecordingEnd::StillSaving);
                self.state.notify(notices::RECORDING_STILL_SAVED);
            }
        }
    }

    pub(super) fn end_voice_recording(&mut self) -> Option<VoiceRecording> {
        self.state.voice = None;
        self.voice.take()
    }

    /// Команда проигрывания во время записи её заканчивает. Отвечает, выполнена ли уже команда.
    pub(super) fn voice_takes_over(&mut self, action: TransportAction) -> bool {
        let is_voice_free = self.voice.is_none() && self.asked_voice.is_none();
        if is_voice_free || changes_view_only(action) {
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

    /// Что отняло у программы право на эту запись. `None` — запись в силе или она человека.
    pub(super) fn lapse_of(&self, voice: &VoiceRecording) -> Option<Refusal> {
        let allowed = voice.started_by().warrant()?;
        self.controller.host().lapse_of(allowed)
    }

    /// Программа лишилась права: микрофон выключают сразу. Отсчёт отменяют, а сказанное дописывают в файл, но на монтаж от её
    /// имени оно не встанет.
    fn halt_voice_without_right(&mut self) {
        match &self.voice {
            Some(voice) if voice.is_speaking() => self.finish_voice_recording(),
            Some(voice) if !voice.is_finishing() => {
                self.cancel_voice_recording();
                self.state.notify(notices::RECORDING_RIGHT_TAKEN);
            }
            _ => {}
        }
    }

    pub(super) fn follow_voice_recording(&mut self, context: &Context) {
        // Микрофон закрыл уже его собственный поток, осталось разложить сказанное.
        if self
            .voice
            .as_ref()
            .is_some_and(|voice| voice.started_by().is_stopped())
        {
            self.wind_up_voice_recording();
        }
        if self
            .voice
            .as_ref()
            .is_some_and(|voice| self.lapse_of(voice).is_some())
        {
            self.halt_voice_without_right();
        }
        self.follow_leaving_voices();
        self.advance_voice(context);
        self.state.microphone_is_open = self.is_microphone_open();
    }

    /// Слушает ли микрофон. Один признак на всё окно, и берут его у самого устройства, поэтому верен он и без кадра: свёрнутому окну кадров не дают.
    pub(crate) fn is_microphone_open(&self) -> bool {
        let mut runs = self.voice.iter().chain(&self.leaving_voices);
        runs.any(VoiceRecording::is_microphone_open)
    }

    /// Заголовок окна. Система показывает его и на панели задач, поэтому знак об открытом микрофоне виден и тогда, когда самого окна не видно.
    pub(crate) fn window_title(&self) -> String {
        let name = &self.config.copy.app_name;
        if self.is_microphone_open() {
            notices::microphone_in_title(name)
        } else {
            name.clone()
        }
    }

    fn advance_voice(&mut self, context: &Context) {
        // Окно с вопросом забирает клавиши и закрывает кнопку: запись под ним было бы не остановить.
        let is_voice_busy = self.voice.is_some() || self.asked_voice.is_some();
        if is_voice_busy && self.modal_blocks_editor_input() {
            self.wind_up_voice_recording();
        }
        let asked = self.turn_of_request();
        let (Some(voice), Some(view)) = (&mut self.voice, &mut self.state.voice) else {
            return;
        };
        // Отсчёт, волна и ожидание файла меняются сами, без ввода.
        context.request_repaint();
        let mut is_over = false;
        if voice.is_speaking() && !voice.is_microphone_open() {
            // Микрофон отключился сам. Говорить больше некому, даже если файл ещё дописывается.
            voice.finish(asked);
            is_over = true;
        } else if voice.needs_playback() {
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
        view.track = shown_track(self.controller.document(), view);
        if is_over {
            self.pause_playback();
        }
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
                if let Some(voice) = self.end_voice_recording() {
                    self.place_voice_take(&take, voice);
                }
            }
            Some(VoiceStep::Failed(error)) => {
                if let Some(voice) = self.end_voice_recording() {
                    self.report_voice_failure(&error, voice);
                }
            }
        }
    }

    /// Пускает монтаж с места записи. В самом его конце играть нечего: голос пишется в тишине. И поздно его пускать, если без единого кадра уже давно говорят.
    fn start_accompaniment(&mut self) -> Accompaniment {
        let end = self.controller.document().content_duration();
        let is_late = self.voice.as_ref().is_some_and(VoiceRecording::is_late);
        if is_late || self.state.player.playhead() >= end {
            return Accompaniment::Nothing;
        }
        self.route_playback_transport(TransportAction::Play(PlayOrder::FROM_HERE));
        Accompaniment::Montage
    }
}

/// Дорожка, на которую дубль встал бы сейчас. `None` — для него появится новая.
fn shown_track(document: &Project, view: &VoiceView) -> Option<TrackId> {
    let end = view.start.checked_add(view.elapsed).ok()?;
    let range = TimeRange::new(view.start, end).ok()?;
    let takes = OtherTakes {
        older: document.voice_takes(is_take),
        newer: Vec::new(),
    };
    match document.place_for_voice(range, &takes) {
        MediaPlace::Track(track) => Some(track),
        MediaPlace::NewTrack(_) => None,
    }
}
