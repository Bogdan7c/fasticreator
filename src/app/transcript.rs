//! Речь монтажа текстом глазами приложения: какой моделью слушать, что скачать и что показать.
//!
//! Сам по себе редактор ничего не слушает и не скачивает: пока об этом не попросили, вкладка
//! показывает только то, что уже лежит на диске. После просьбы текст догоняет монтаж сам, до
//! остановки или до другого проекта.
use super::{EditorApp, playback_bridge::PlayedMontage};
use crate::engine::{
    automation::SoundAutomation,
    models::{ModelDownload, ModelLibrary},
    plan::PlaybackPlan,
    speech::{SpeechListening, SpokenMontage},
};
use crate::library::LibraryTab;
use crate::model::ids::MediaId;
use crate::model::speech_fixes::SpeechFixes;
use crate::spoken::{Seam, SpokenText, TranscriptLine};
use crate::state::player::TransportAction;
use crate::state::transcript::{
    MusicOnMontage, SpeechClips, SpeechModelView, SubtitlesView, TranscriptStage, TranscriptView,
};
use crate::ui::left_library::TranscriptAction;
use crate::ui::notices::{speech_error_text, store_error_text};
use media_engine::transcript::{Listener, Reach, SpeechProgress, Transcripts};
use model_store::{Model, Presence};
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};

/// Скачивание и то, что будет после него.
struct Fetch {
    download: Box<dyn ModelDownload>,
    /// Что скачать следом.
    waiting: VecDeque<Model>,
    /// Сколько байт скачано до этой модели и сколько весит всё, за чем пошли.
    ready_bytes: u64,
    total_bytes: u64,
    /// Слушать сразу. Проект успели сменить — тогда нет: о новом не просили.
    then_listen: bool,
}

/// Монтаж, для которого всё посчитано.
struct Considered {
    plan: Arc<PlaybackPlan>,
    automation: Arc<SoundAutomation>,
    offline: HashSet<MediaId>,
    fixes: SpeechFixes,
}

pub(super) struct TranscriptDesk {
    speech: Box<dyn SpeechListening>,
    models: Box<dyn ModelLibrary>,
    /// Место выбранной модели в списке.
    chosen: usize,
    model_views: Arc<[SpeechModelView]>,
    /// Лежит ли на диске модель, которая находит слова.
    has_words: bool,
    fetch: Option<Fetch>,
    /// Смотрели ли на вкладку в прошлом кадре.
    is_watched: bool,
    reach: Reach,
    /// Пока о неудаче не спросили снова, новых заказов нет: иначе каждая правка заставляла бы
    /// видеокарту заново браться за то, что ей не по силам.
    failure: Option<String>,
    considered: Option<Considered>,
    /// Знает ли движок о нынешнем монтаже, модели и желании.
    is_ordered: bool,
    clips: SpeechClips,
    transcripts: Transcripts,
    lines: Arc<[TranscriptLine]>,
    seams: Arc<[Seam]>,
}

impl TranscriptDesk {
    /// `chosen` — модель из настроек. Нет такой или не выбирали — берётся первая в списке.
    pub(super) fn new(
        speech: Box<dyn SpeechListening>,
        models: Box<dyn ModelLibrary>,
        chosen: Option<&str>,
    ) -> Self {
        let mut all = models.catalogue().speech.iter();
        let chosen = chosen.and_then(|chosen| all.position(|model| model.id == chosen));
        let mut desk = Self {
            speech,
            models,
            chosen: chosen.unwrap_or(0),
            model_views: Arc::default(),
            has_words: false,
            fetch: None,
            is_watched: false,
            reach: Reach::Stored,
            failure: None,
            considered: None,
            is_ordered: false,
            clips: SpeechClips::Absent,
            transcripts: Transcripts::default(),
            lines: Arc::default(),
            seams: Arc::default(),
        };
        desk.look_at_models();
        desk
    }

    /// Узнаёт, что из моделей лежит на диске.
    fn look_at_models(&mut self) {
        let words = &self.models.catalogue().words;
        let missing_words = self.models.missing(words);
        let is_partial = |model| matches!(self.models.presence(model), Presence::Partial { .. });
        let views = self.models.catalogue().speech.iter().map(|model| {
            let missing = self.models.missing(model);
            SpeechModelView {
                id: model.id.clone(),
                name: model.name.clone(),
                about: model.about.clone(),
                missing_bytes: missing + missing_words,
                is_partial: [model, words].into_iter().any(is_partial),
                lacks_only_words: missing == 0 && missing_words > 0,
            }
        });
        self.model_views = views.collect();
        self.has_words = missing_words == 0;
    }

    /// Другой проект: о нём ещё ни о чём не просили. Скачивание модели продолжается.
    pub(super) fn forget_project(&mut self) {
        self.speech.stop();
        self.reach = Reach::Stored;
        self.failure = None;
        self.considered = None;
        self.is_ordered = false;
        self.clips = SpeechClips::Absent;
        self.lines = Arc::default();
        self.seams = Arc::default();
        if let Some(fetch) = &mut self.fetch {
            fetch.then_listen = false;
        }
    }

    fn start(&mut self) {
        self.failure = None;
        self.is_ordered = false;
        // Файлы могли удалить или положить мимо программы.
        self.look_at_models();
        if self.model_views[self.chosen].is_ready() {
            self.reach = Reach::Everything;
            return;
        }
        let set = [
            &self.models.catalogue().speech[self.chosen],
            &self.models.catalogue().words,
        ];
        let missing = set
            .into_iter()
            .filter(|model| self.models.missing(model) > 0);
        let missing: VecDeque<_> = missing.cloned().collect();
        let total_bytes = missing.iter().map(Model::bytes).sum();
        self.fetch_first(missing, 0, total_bytes, true);
    }

    /// Качает первую из моделей; остальные ждут её.
    fn fetch_first(
        &mut self,
        mut models: VecDeque<Model>,
        ready_bytes: u64,
        total_bytes: u64,
        then_listen: bool,
    ) {
        let Some(model) = models.pop_front() else {
            return;
        };
        match self.models.download(&model) {
            Ok(download) => {
                self.fetch = Some(Fetch {
                    download,
                    waiting: models,
                    ready_bytes,
                    total_bytes,
                    then_listen,
                });
            }
            Err(error) => {
                eprintln!("Модель {} не скачивается: {error}", model.id);
                self.failure = Some(store_error_text(&error));
            }
        }
    }

    fn stop(&mut self) {
        // Брошенное скачивание останавливается само, скачанное остаётся.
        if self.fetch.take().is_some() {
            self.look_at_models();
        }
        self.reach = Reach::Stored;
        self.failure = None;
        self.is_ordered = false;
    }

    /// Модель сменили в настройках. `None` — берут самую точную, как при запуске.
    pub(super) fn follow_settings(&mut self, model: Option<&str>) {
        let usual = self.models.catalogue().speech.first();
        let usual = usual.map(|model| model.id.clone());
        if let Some(id) = model.map(str::to_owned).or(usual) {
            self.choose(&id);
        }
    }

    /// Отвечает, стала ли модель другой.
    fn choose(&mut self, id: &str) -> bool {
        let mut all = self.models.catalogue().speech.iter();
        let Some(chosen) = all.position(|model| model.id == id) else {
            return false;
        };
        if chosen == self.chosen {
            return false;
        }
        self.stop();
        self.chosen = chosen;
        true
    }

    fn follow_download(&mut self) {
        let Some(outcome) = self.fetch.as_ref().and_then(|fetch| fetch.download.poll()) else {
            return;
        };
        let Some(fetch) = self.fetch.take() else {
            return;
        };
        self.look_at_models();
        match outcome {
            Ok(()) if !fetch.waiting.is_empty() => {
                let (_, bytes) = fetch.download.progress();
                let ready_bytes = fetch.ready_bytes + bytes;
                let Fetch {
                    waiting,
                    total_bytes,
                    then_listen,
                    ..
                } = fetch;
                self.fetch_first(waiting, ready_bytes, total_bytes, then_listen);
            }
            Ok(()) => {
                if fetch.then_listen {
                    self.reach = Reach::Everything;
                }
                self.is_ordered = false;
            }
            Err(error) => {
                eprintln!("Модель не скачана: {error}");
                self.failure = Some(store_error_text(&error));
            }
        }
    }

    /// Держит заказ и строки вровень с монтажом. Пока на вкладку не смотрят и ни о чём не
    /// просили, диск не трогается.
    fn follow(
        &mut self,
        montage: Option<PlayedMontage<'_>>,
        fixes: &SpeechFixes,
        is_watched: bool,
    ) {
        self.follow_download();
        // Модель могло скачать другое окно программы.
        if is_watched && !self.is_watched && self.fetch.is_none() {
            self.look_at_models();
        }
        self.is_watched = is_watched;
        let Some(montage) = montage else { return };
        if !is_watched && self.reach == Reach::Stored {
            return;
        }
        let is_known = self.considered.as_ref().is_some_and(|known| {
            Arc::ptr_eq(&known.plan, montage.plan)
                && Arc::ptr_eq(&known.automation, montage.automation)
                && known.offline == *montage.offline
                && known.fixes.is_same(fixes)
        });
        if !is_known {
            self.considered = Some(Considered {
                plan: montage.plan.clone(),
                automation: montage.automation.clone(),
                offline: montage.offline.clone(),
                fixes: fixes.clone(),
            });
            self.is_ordered = false;
        }
        let spoken = SpokenMontage::new(montage.plan, montage.automation, montage.offline, fixes);
        if !self.is_ordered && self.failure.is_none() {
            let needs = spoken.needs(montage.position);
            self.clips = if !needs.is_empty() {
                SpeechClips::Present
            } else if spoken.has_music() {
                SpeechClips::OnlyMusic
            } else {
                SpeechClips::Absent
            };
            let model = &self.models.catalogue().speech[self.chosen];
            let listener = Listener {
                model: model.id.clone(),
                files: self.models.folder(model),
                words: self
                    .has_words
                    .then(|| self.models.folder(&self.models.catalogue().words)),
                shelf: self.speech.shelf(),
            };
            self.speech.want(listener, needs, self.reach);
            self.is_ordered = true;
        }
        let transcripts = self.speech.transcripts();
        if !is_known || !transcripts.is_same(&self.transcripts) {
            let SpokenText { lines, seams } = spoken.text(&transcripts);
            (self.lines, self.seams) = (lines.into(), seams.into());
            self.transcripts = transcripts;
        }
        if self.failure.is_none()
            && let Some(SpeechProgress::Failed(error)) = self.speech.progress()
        {
            self.failure = Some(speech_error_text(&error));
        }
    }

    fn stage(&self) -> TranscriptStage {
        if let Some(fetch) = &self.fetch {
            let (done, _) = fetch.download.progress();
            return TranscriptStage::Downloading {
                done: fetch.ready_bytes + done,
                total: fetch.total_bytes,
            };
        }
        if let Some(reason) = &self.failure {
            return TranscriptStage::Failed(reason.clone());
        }
        match (self.speech.progress(), self.reach) {
            // Текст есть, но без мест слов: их предложат найти.
            (Some(SpeechProgress::Ready), _) if self.has_words || self.lines.is_empty() => {
                TranscriptStage::Done
            }
            (Some(SpeechProgress::Working(share)), Reach::Everything) => {
                TranscriptStage::Listening(share)
            }
            // Чтение готового с диска мгновенно: говорить о нём незачем.
            _ => TranscriptStage::Idle,
        }
    }

    fn view(&self) -> TranscriptView {
        TranscriptView {
            models: self.model_views.clone(),
            chosen: self.chosen,
            stage: self.stage(),
            clips: self.clips,
            lines: self.lines.clone(),
            subtitles: SubtitlesView::default(),
            music: MusicOnMontage::default(),
            gaps: None,
        }
    }

    /// Места, откуда из речи что-то вырезано.
    pub(super) const fn seams(&self) -> &Arc<[Seam]> {
        &self.seams
    }

    /// Дослушивает всё, чего ещё не слышали. Скачивать без прямой просьбы нельзя: модели весят
    /// гигабайты.
    pub(super) fn listen_to_the_rest(&mut self) {
        if self.reach == Reach::Stored && self.fetch.is_none() {
            self.look_at_models();
            if self.model_views[self.chosen].is_ready() {
                self.start();
            }
        }
    }

    /// Закрытие окна не ждёт ни скачивания, ни сети.
    pub(super) fn shutdown(&mut self) {
        self.fetch = None;
        self.speech.stop();
    }
}

impl EditorApp {
    pub(super) fn follow_transcript(&mut self, context: &egui::Context) {
        let is_watched = self.workspace.memory().library_visible
            && self.state.library.tab == LibraryTab::Subtitles;
        let montage = self.playback.montage(self.sound.automation());
        let fixes = self.controller.document().speech_fixes();
        self.transcript.follow(montage, fixes, is_watched);
        self.state.transcript = self.transcript.view();
        if is_watched {
            self.state.transcript.subtitles = self.subtitles_view();
            self.state.transcript.music = self.music_on_montage();
        }
        self.follow_gaps(is_watched);
        let is_moving = matches!(
            self.state.transcript.stage,
            TranscriptStage::Downloading { .. } | TranscriptStage::Listening(_)
        );
        if is_watched && is_moving {
            context.request_repaint_after(self.config.background.cleaning_interval);
        }
    }

    /// Перечитывает расшифровку, хотя вкладка с ней может быть и закрыта: слушать новое это не начинает, а расслышанное раньше
    /// берёт с диска.
    pub(super) fn read_transcript(&mut self) {
        let montage = self.playback.montage(self.sound.automation());
        let fixes = self.controller.document().speech_fixes();
        self.transcript.follow(montage, fixes, true);
        self.state.transcript = self.transcript.view();
    }

    pub(super) fn apply_transcript_action(&mut self, action: TranscriptAction) {
        match action {
            TranscriptAction::Start => self.transcript.start(),
            TranscriptAction::Stop => self.transcript.stop(),
            TranscriptAction::ChooseModel(id) => {
                if self.transcript.choose(&id) {
                    self.change_settings(|own| own.speech_model = Some(id));
                }
            }
            TranscriptAction::CreateCaptions(length) => self.create_captions(length),
            TranscriptAction::ExportSubtitles => self.ask_where_to_save_subtitles(),
            TranscriptAction::Select(span) => self.state.speech_selection.select(span),
            TranscriptAction::Cut => self.cut_speech(),
            TranscriptAction::Restore => self.restore_speech(),
            TranscriptAction::ToggleKeepMusic => {
                self.change_settings(|own| own.keep_music = !own.keep_music);
            }
            TranscriptAction::Correct => self.state.speech_selection.correct(),
            TranscriptAction::StopCorrecting => self.state.speech_selection.stop_correcting(),
            TranscriptAction::Fix(correction) => self.fix_speech(correction),
            TranscriptAction::Gaps(action) => self.apply_gaps_action(action),
            TranscriptAction::GoTo(at) => self.apply_transport_action(TransportAction::Seek(at)),
        }
    }
}
