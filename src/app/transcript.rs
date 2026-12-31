//! Речь монтажа текстом глазами приложения: какой моделью слушать, что скачать и что показать.
//!
//! Сам по себе редактор ничего не слушает и не скачивает: пока об этом не попросили, вкладка
//! показывает только то, что уже лежит на диске. После просьбы текст догоняет монтаж сам, до
//! остановки или до другого проекта. Слушает служба `speech.transcribe`, а окно спрашивает её память
//! и ставит услышанное на места своего монтажа.
use super::{
    EditorApp,
    needed_models::{Fetched, Fetching},
    playback_bridge::PlayedMontage,
    window_controller::{SeenVersion, WindowController},
};
use crate::engine::{
    automation::SoundAutomation,
    plan::PlaybackPlan,
    speech::{SpokenMontage, speech_print},
};
use crate::library::LibraryTab;
use crate::model::ids::MediaId;
use crate::model::speech_fixes::SpeechFixes;
use crate::session::{
    services::media::speech::{STOP, Speech, StopInput, TRANSCRIBE, TranscribeInput},
    works::{KnownModels, Ticket},
};
use crate::spoken::{Seam, SpokenText, TranscriptLine};
use crate::state::player::TransportAction;
use crate::state::transcript::{
    MusicOnMontage, SpeechClips, SpeechModelView, SubtitlesView, TranscriptStage, TranscriptView,
};
use crate::ui::left_library::TranscriptAction;
use media_engine::transcript::{SpeechProgress, Transcripts};
use model_store::Presence;
use protocol::JobState;
use std::{collections::HashSet, sync::Arc};

/// Монтаж, для которого всё посчитано.
struct Considered {
    plan: Arc<PlaybackPlan>,
    automation: Arc<SoundAutomation>,
    offline: HashSet<MediaId>,
    fixes: SpeechFixes,
}

pub(super) struct TranscriptDesk {
    speech: Speech,
    models: KnownModels,
    /// До какой версии известного о моделях дочитан их список.
    models_seen: Option<u64>,
    /// Место выбранной модели в списке.
    chosen: usize,
    model_views: Arc<[SpeechModelView]>,
    /// Лежит ли на диске модель, которая находит слова.
    has_words: bool,
    fetch: Option<Fetching>,
    /// Просьба слушать. После скачивания она начнётся сама, есть у окна кадры или нет.
    asked: Option<Ticket>,
    /// Сколько байт скачано и сколько их всего.
    fetched: Option<(u64, u64)>,
    /// Смотрели ли на вкладку в прошлом кадре.
    is_watched: bool,
    /// Почему не вышло скачать или начать слушать.
    failure: Option<String>,
    considered: Option<Considered>,
    clips: SpeechClips,
    transcripts: Transcripts,
    lines: Arc<[TranscriptLine]>,
    seams: Arc<[Seam]>,
    /// Примета речи монтажа: ею спрашивают, расслышан ли он весь. Считают её раз на версию документа.
    print: Option<(SeenVersion, u64)>,
    /// Для какой версии документа строки — это вся речь. `None` — её ещё слушают.
    whole_for: Option<SeenVersion>,
}

impl TranscriptDesk {
    /// `chosen` — модель из настроек. Нет такой или не выбирали — берётся первая в списке.
    pub(super) fn new(speech: Speech, models: KnownModels, chosen: Option<&str>) -> Self {
        let mut all = models.catalogue().speech.iter();
        let chosen = chosen.and_then(|chosen| all.position(|model| model.id == chosen));
        let mut desk = Self {
            speech,
            models,
            models_seen: None,
            chosen: chosen.unwrap_or(0),
            model_views: Arc::default(),
            has_words: false,
            fetch: None,
            asked: None,
            fetched: None,
            is_watched: false,
            failure: None,
            considered: None,
            clips: SpeechClips::Absent,
            transcripts: Transcripts::default(),
            lines: Arc::default(),
            seams: Arc::default(),
            print: None,
            whole_for: None,
        };
        desk.follow_models();
        desk
    }

    /// Перечитывает список моделей, если о них узнали новое.
    fn follow_models(&mut self) {
        let version = self.models.version();
        if self.models_seen.replace(version) == Some(version) {
            return;
        }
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

    /// Другой проект: о нём ещё ни о чём не просили. Скачивание модели продолжается, а просьба слушать осталась в прежнем: ядро её туда не пустит.
    pub(super) fn forget_project(&mut self) {
        self.asked = None;
        self.failure = None;
        self.considered = None;
        self.clips = SpeechClips::Absent;
        self.transcripts = Transcripts::default();
        self.lines = Arc::default();
        self.seams = Arc::default();
        self.print = None;
        self.whole_for = None;
    }

    fn start(&mut self, window: &WindowController) {
        self.failure = None;
        self.follow_models();
        let listen = TranscribeInput {};
        if self.model_views[self.chosen].is_ready() {
            // Файлы могли удалить мимо программы: тогда это скажет сама служба.
            self.asked = Some(window.order(TRANSCRIBE, &listen));
            return;
        }
        let catalogue = self.models.catalogue();
        let set = [&catalogue.speech[self.chosen], &catalogue.words].into_iter();
        let missing: Vec<_> = set.filter(|model| self.models.missing(model) > 0).collect();
        let fetching = Fetching::begin(&missing, window);
        self.asked = Some(window.order_after(fetching.work(), TRANSCRIBE, &listen));
        self.fetch = Some(fetching);
    }

    fn stop(&mut self, window: &WindowController) {
        self.failure = None;
        // Скачанное остаётся на диске.
        if let Some(fetching) = self.fetch.take() {
            fetching.stop(window);
        }
        if let Some(asked) = self.asked.take() {
            window.stop_work(&asked);
        }
        if self.speech.listens() || self.speech.refusal().is_some() {
            window.order(STOP, &StopInput {});
        }
    }

    /// Модель сменили в настройках. `None` — берут самую точную, как при запуске.
    pub(super) fn follow_settings(&mut self, model: Option<&str>, window: &WindowController) {
        let usual = self.models.catalogue().speech.first();
        let usual = usual.map(|model| model.id.clone());
        if let Some(id) = model.map(str::to_owned).or(usual) {
            self.choose(&id, window);
        }
    }

    /// Отвечает, стала ли модель другой.
    fn choose(&mut self, id: &str, window: &WindowController) -> bool {
        let mut all = self.models.catalogue().speech.iter();
        let Some(chosen) = all.position(|model| model.id == id) else {
            return false;
        };
        if chosen == self.chosen {
            return false;
        }
        self.stop(window);
        self.chosen = chosen;
        true
    }

    /// Чем кончились просьбы. Причина у человека одна: не скачалось — о том, что слушать нечем, уже не говорят.
    fn follow_orders(&mut self, window: &WindowController) {
        self.fetched = None;
        match self.fetch.as_ref().map(|own| own.look(window)) {
            Some(Fetched::Underway { done, total }) => self.fetched = Some((done, total)),
            Some(Fetched::Here) => self.fetch = None,
            Some(Fetched::Stopped) => (self.fetch, self.asked) = (None, None),
            Some(Fetched::Failed(why)) => {
                self.failure = Some(why);
                (self.fetch, self.asked) = (None, None);
            }
            None => {}
        }
        if self.fetch.is_some() {
            return;
        }
        let ended = self.asked.as_ref().map(|asked| window.work_state(asked));
        match ended {
            Some(JobState::Failed { refusal }) => {
                self.failure = Some(window.refusal_text(&refusal));
                self.asked = None;
            }
            Some(state) if state.is_over() => self.asked = None,
            _ => {}
        }
    }

    /// Держит строки вровень с монтажом. Пока на вкладку не смотрят и ни о чём не просили, диск не
    /// трогается. `heard` — сколько известно о громкости файлов.
    fn follow(
        &mut self,
        window: &WindowController,
        montage: Option<PlayedMontage<'_>>,
        (is_watched, heard): (bool, u64),
    ) {
        self.follow_models();
        self.follow_orders(window);
        let fixes = window.document().speech_fixes();
        // Модель могла скачать другая программа.
        if is_watched && !self.is_watched && self.fetch.is_none() {
            self.models.ask_to_look();
        }
        self.is_watched = is_watched;
        if is_watched {
            self.speech.is_needed();
        }
        let Some(montage) = montage else { return };
        if !is_watched && !self.speech.listens() {
            return;
        }
        let known = self.considered.as_ref();
        if known.is_some_and(|known| known.offline != *montage.offline) {
            self.speech.files_have_changed();
        }
        let is_known = known.is_some_and(|known| {
            Arc::ptr_eq(&known.plan, montage.plan)
                && Arc::ptr_eq(&known.automation, montage.automation)
                && known.offline == *montage.offline
                && known.fixes.is_same(fixes)
        });
        let place = (window.variant(), self.print_of(window));
        // Строки и ответ «это всё» — из одного взгляда: последнюю реплику дослушивают и посреди кадра.
        let look = self.speech.look(window.project_turn(), place, heard);
        self.whole_for = look.is_whole.then(|| window.seen_version());
        let transcripts = look.transcripts;
        if is_known && transcripts.is_same(&self.transcripts) {
            return;
        }
        let spoken = SpokenMontage::new(montage.plan, montage.automation, montage.offline, fixes);
        if !is_known {
            self.considered = Some(Considered {
                plan: montage.plan.clone(),
                automation: montage.automation.clone(),
                offline: montage.offline.clone(),
                fixes: fixes.clone(),
            });
            self.clips = if !spoken.needs(montage.position).is_empty() {
                SpeechClips::Present
            } else if spoken.has_music() {
                SpeechClips::OnlyMusic
            } else {
                SpeechClips::Absent
            };
        }
        let SpokenText { lines, seams } = spoken.text(&transcripts);
        (self.lines, self.seams) = (lines.into(), seams.into());
        self.transcripts = transcripts;
    }

    fn stage(&self, window: &WindowController) -> TranscriptStage {
        if let Some((done, total)) = self.fetched {
            return TranscriptStage::Downloading { done, total };
        }
        let refusal = || self.speech.refusal().map(|why| window.refusal_text(&why));
        // Просьба уже есть, а прежняя причина ещё на месте: её начнут, и причина пропадёт.
        let failure = self.failure.clone();
        let failure = failure.or_else(|| self.asked.is_none().then(refusal).flatten());
        if let Some(reason) = failure {
            return TranscriptStage::Failed(reason);
        }
        let listens = self.asked.is_some() || self.speech.listens();
        match self.speech.progress() {
            // Текст есть, но без мест слов: их предложат найти.
            Some(SpeechProgress::Ready) if self.has_words || self.lines.is_empty() => {
                TranscriptStage::Done
            }
            Some(SpeechProgress::Working(share)) if listens => TranscriptStage::Listening(share),
            // Просьба ждёт своей очереди.
            _ if self.asked.is_some() => TranscriptStage::Listening(0.0),
            // Чтение готового с диска мгновенно: говорить о нём незачем.
            _ => TranscriptStage::Idle,
        }
    }

    fn view(&self, window: &WindowController) -> TranscriptView {
        TranscriptView {
            models: self.model_views.clone(),
            chosen: self.chosen,
            stage: self.stage(window),
            clips: self.clips,
            lines: self.lines.clone(),
            subtitles: SubtitlesView::default(),
            music: MusicOnMontage::default(),
            gaps: None,
        }
    }

    fn print_of(&mut self, window: &WindowController) -> u64 {
        let version = window.seen_version();
        let known = self.print.filter(|(known, _)| *known == version);
        let (_, print) = known.unwrap_or_else(|| (version, speech_print(window.stored_document())));
        self.print = Some((version, print));
        print
    }

    /// Вся ли речь нынешнего монтажа в тех строках, что здесь лежат. Правку служба замечает не в тот же миг, а готовое для прежнего монтажа о нынешнем не говорит.
    pub(super) fn has_heard(&self, window: &WindowController) -> bool {
        self.whole_for == Some(window.seen_version())
    }

    /// Места, откуда из речи что-то вырезано.
    pub(super) const fn seams(&self) -> &Arc<[Seam]> {
        &self.seams
    }

    /// Дослушивает всё, чего ещё не слышали. Скачивать без прямой просьбы нельзя: модели весят
    /// гигабайты.
    pub(super) fn listen_to_the_rest(&mut self, window: &WindowController) {
        if !self.speech.listens() && self.asked.is_none() {
            self.follow_models();
            if self.model_views[self.chosen].is_ready() {
                self.start(window);
            }
        }
    }
}

impl EditorApp {
    /// Раз в кадр. Будит окно ядро: о доле своих работ оно рассказывает само.
    pub(super) fn follow_transcript(&mut self) {
        let is_watched = self.workspace.memory().library_visible
            && self.state.library.tab == LibraryTab::Subtitles;
        let montage = self.playback.montage(self.sound.automation());
        let heard = self.heard_version();
        let look = (is_watched, heard);
        self.transcript.follow(&self.controller, montage, look);
        self.state.transcript = self.transcript.view(&self.controller);
        if is_watched {
            self.state.transcript.subtitles = self.subtitles_view();
            self.state.transcript.music = self.music_on_montage();
        }
        self.follow_gaps(is_watched);
    }

    /// Перечитывает расшифровку, хотя вкладка с ней может быть и закрыта: слушать новое это не начинает, а расслышанное раньше
    /// берёт с диска.
    pub(super) fn read_transcript(&mut self) {
        let montage = self.playback.montage(self.sound.automation());
        let look = (true, self.heard_version());
        self.transcript.follow(&self.controller, montage, look);
        self.state.transcript = self.transcript.view(&self.controller);
    }

    /// Сколько уже известно о громкости файлов этого проекта.
    fn heard_version(&self) -> u64 {
        let heard = self.engine_ports.heard();
        heard.in_project(self.controller.project_turn()).version()
    }

    pub(super) fn apply_transcript_action(&mut self, action: TranscriptAction) {
        match action {
            TranscriptAction::Start => self.transcript.start(&self.controller),
            TranscriptAction::Stop => self.transcript.stop(&self.controller),
            TranscriptAction::ChooseModel(id) => {
                if self.transcript.choose(&id, &self.controller) {
                    self.change_settings(|own| own.speech_model = Some(id));
                }
            }
            TranscriptAction::CreateCaptions(length) => self.create_captions(length),
            TranscriptAction::ExportSubtitles => self.ask_where_to_save_subtitles(),
            TranscriptAction::Select(span) => self.state.choose_words(span),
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
