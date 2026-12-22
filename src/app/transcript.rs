//! Речь монтажа текстом глазами приложения: какой моделью слушать, что скачать и что показать.
//!
//! Сам по себе редактор ничего не слушает и не скачивает: пока об этом не попросили, вкладка
//! показывает только то, что уже лежит на диске. После просьбы текст догоняет монтаж сам, до
//! остановки или до другого проекта.
use super::{EditorApp, playback_bridge::PlayedMontage};
use crate::engine::{
    automation::SoundAutomation,
    plan::PlaybackPlan,
    speech::{ModelDownload, SpeechListening, SpeechModels, SpokenMontage},
};
use crate::library::LibraryTab;
use crate::model::ids::MediaId;
use crate::state::player::TransportAction;
use crate::state::transcript::{
    SpeechClips, SpeechModelView, TranscriptLine, TranscriptStage, TranscriptView,
};
use crate::ui::left_library::TranscriptAction;
use crate::ui::notices::{speech_error_text, store_error_text};
use media_engine::transcript::{Listener, Reach, SpeechProgress, Transcripts};
use model_store::Presence;
use std::{collections::HashSet, sync::Arc};

/// Скачивание и то, что будет после него.
struct Fetch {
    download: Box<dyn ModelDownload>,
    /// Слушать сразу. Проект успели сменить — тогда нет: о новом не просили.
    then_listen: bool,
}

/// Монтаж, для которого всё посчитано.
struct Considered {
    plan: Arc<PlaybackPlan>,
    automation: Arc<SoundAutomation>,
    offline: HashSet<MediaId>,
}

pub(super) struct TranscriptDesk {
    speech: Box<dyn SpeechListening>,
    models: Box<dyn SpeechModels>,
    /// Место выбранной модели в списке.
    chosen: usize,
    model_views: Arc<[SpeechModelView]>,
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
}

impl TranscriptDesk {
    /// `chosen` — модель из настроек. Нет такой или не выбирали — берётся первая в списке.
    pub(super) fn new(
        speech: Box<dyn SpeechListening>,
        models: Box<dyn SpeechModels>,
        chosen: Option<&str>,
    ) -> Self {
        let mut all = models.all().iter();
        let chosen = chosen.and_then(|chosen| all.position(|model| model.id == chosen));
        let mut desk = Self {
            speech,
            models,
            chosen: chosen.unwrap_or(0),
            model_views: Arc::default(),
            fetch: None,
            is_watched: false,
            reach: Reach::Stored,
            failure: None,
            considered: None,
            is_ordered: false,
            clips: SpeechClips::Absent,
            transcripts: Transcripts::default(),
            lines: Arc::default(),
        };
        desk.look_at_models();
        desk
    }

    /// Узнаёт, что из моделей лежит на диске.
    fn look_at_models(&mut self) {
        let views = self.models.all().iter().map(|model| SpeechModelView {
            id: model.id.clone(),
            name: model.name.clone(),
            about: model.about.clone(),
            bytes: model.bytes(),
            missing_bytes: match self.models.presence(model) {
                Presence::Ready => 0,
                // Все байты на месте, но сумма ещё не сверена: модель пока не готова.
                Presence::Partial { bytes } => model.bytes().saturating_sub(bytes).max(1),
                Presence::Absent => model.bytes(),
            },
        });
        self.model_views = views.collect();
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
        let model = &self.models.all()[self.chosen].clone();
        match self.models.download(model) {
            Ok(download) => {
                self.fetch = Some(Fetch {
                    download,
                    then_listen: true,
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

    /// Отвечает, стала ли модель другой.
    fn choose(&mut self, id: &str) -> bool {
        let mut all = self.models.all().iter();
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
        let then_listen = self.fetch.take().is_some_and(|fetch| fetch.then_listen);
        self.look_at_models();
        match outcome {
            Ok(()) if then_listen => {
                self.reach = Reach::Everything;
                self.is_ordered = false;
            }
            Ok(()) => {}
            Err(error) => {
                eprintln!("Модель не скачана: {error}");
                self.failure = Some(store_error_text(&error));
            }
        }
    }

    /// Держит заказ и строки вровень с монтажом. Пока на вкладку не смотрят и ни о чём не
    /// просили, диск не трогается.
    fn follow(&mut self, montage: Option<PlayedMontage<'_>>, is_watched: bool) {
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
        });
        if !is_known {
            self.considered = Some(Considered {
                plan: montage.plan.clone(),
                automation: montage.automation.clone(),
                offline: montage.offline.clone(),
            });
            self.is_ordered = false;
        }
        let spoken = SpokenMontage::new(montage.plan, montage.automation, montage.offline);
        if !self.is_ordered && self.failure.is_none() {
            let needs = spoken.needs(montage.position);
            self.clips = if !needs.is_empty() {
                SpeechClips::Present
            } else if spoken.has_music() {
                SpeechClips::OnlyMusic
            } else {
                SpeechClips::Absent
            };
            let model = &self.models.all()[self.chosen];
            let listener = Listener {
                model: model.id.clone(),
                files: self.models.folder(model),
                shelf: self.speech.shelf(),
            };
            self.speech.want(listener, needs, self.reach);
            self.is_ordered = true;
        }
        let transcripts = self.speech.transcripts();
        if !is_known || !transcripts.is_same(&self.transcripts) {
            self.lines = spoken.lines(&transcripts).into();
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
            let (done, total) = fetch.download.progress();
            return TranscriptStage::Downloading { done, total };
        }
        if let Some(reason) = &self.failure {
            return TranscriptStage::Failed(reason.clone());
        }
        match (self.speech.progress(), self.reach) {
            (Some(SpeechProgress::Ready), _) => TranscriptStage::Done,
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
        let is_watched = self.workspace.settings().library_visible
            && self.state.library.tab == LibraryTab::Subtitles;
        let montage = self.playback.montage(self.sound.automation());
        self.transcript.follow(montage, is_watched);
        self.state.transcript = self.transcript.view();
        let is_moving = matches!(
            self.state.transcript.stage,
            TranscriptStage::Downloading { .. } | TranscriptStage::Listening(_)
        );
        if is_watched && is_moving {
            context.request_repaint_after(self.config.background.cleaning_interval);
        }
    }

    pub(super) fn apply_transcript_action(&mut self, action: TranscriptAction) {
        match action {
            TranscriptAction::Start => self.transcript.start(),
            TranscriptAction::Stop => self.transcript.stop(),
            TranscriptAction::ChooseModel(id) => {
                if self.transcript.choose(&id) {
                    self.workspace.remember_speech_model(id);
                }
            }
            TranscriptAction::GoTo(at) => self.apply_transport_action(TransportAction::Seek(at)),
        }
    }
}
