//! Окно настроек: исполняет его просьбы и присматривает за кешем.
use super::{
    EditorApp, asked_works::AskedFor, black_box_desk::recorder_settings, file_dialogs::FilePurpose,
};
use crate::preferences::touched::Touched;
use crate::widgets::deadline::wake_after;
use crate::widgets::deed;
use crate::{
    engine::cache_folder::cache_home,
    model::{
        ids::TrackId, keyframe::Bend, motion::MotionParameter, project::Track,
        sound_care::SoundRole, time::Time,
    },
    personal_home::usual_cache,
    session::services::media::cache::{CLEAR, ClearInput, FREED},
    state::{
        key_desk::{CurveKind, KeyView},
        motion_sound::MotionSound,
        settings_window::SettingsPage,
    },
    ui::{
        connections::ConnectionsView,
        settings::{self, SettingsAction, SettingsView},
    },
    workspace::{
        KeyPanelView, Setting, SettingsKeeper, UiScale, WorkspaceAction, WorkspaceSettings,
        facts_for_report,
    },
};
use kernel::Cause;
use property::Id;
use protocol::JobState;
use std::{path::PathBuf, sync::Arc};

impl EditorApp {
    pub(super) fn show_settings(&mut self, ui: &mut egui::Ui) {
        if !self.state.settings.is_open() {
            return;
        }
        if self.state.settings.page == SettingsPage::RenderCache {
            self.learn_formats();
        }
        let diagnostics = (self.state.settings.page == SettingsPage::Diagnostics)
            .then(|| self.diagnostics_view(ui.ctx()));
        let door =
            (self.state.settings.page == SettingsPage::Connections).then(|| self.door_view());
        if let Some(door) = &door {
            self.state.settings.connections.seen = Some(door.revision);
            // Сроки и последние дела идут и без движения мыши.
            let every = self.config.background.diagnostics_interval;
            wake_after(ui.ctx(), every);
        }
        let past = match &door {
            Some(door) => self.connector_past(door),
            None => None,
        };
        if past.is_none() {
            self.known_past = None;
        }
        let settings = self.workspace.settings();
        let chosen = settings.storage.folder.clone();
        let next_cache_home = chosen.unwrap_or_else(usual_cache);
        let view = SettingsView {
            settings,
            network: &self.state.track_tool.network,
            models: self.tracking_network.catalogue(),
            formats: &self.format_trials,
            measuring: self.measuring(),
            check: self.recipe_check(),
            cache_home: cache_home(),
            next_cache_home: &next_cache_home,
            diagnostics: diagnostics.as_ref(),
            connections: door.as_ref().map(|door| ConnectionsView {
                door,
                past: past.as_ref(),
            }),
        };
        let page = self.state.settings.page.label();
        let actions = deed::in_panel(ui, ("settings", Some(page)), |ui| {
            settings::show(ui, &mut self.state.settings, &self.config, &view)
        });
        for action in actions {
            self.apply_setting(action, ui.ctx());
        }
    }

    pub(super) fn open_settings(&mut self) {
        self.state.settings.open();
    }

    /// Панель ключей открывается такой, какой её оставили.
    pub(super) fn restore_key_panel(&mut self) {
        let known = self.workspace.memory().key_panel;
        let desk = &mut self.state.timeline.keys;
        if known.curves {
            desk.view = KeyView::Curves;
        }
        if known.speed {
            desk.curve = CurveKind::Speed;
        }
        desk.curves_height = known.height.filter(|height| height.is_finite());
    }

    /// Сетка нот открывается такой, какой её оставили.
    pub(super) fn restore_notes(&mut self) {
        self.state.timeline.notes.choices = self.workspace.memory().notes;
    }

    /// Запоминает вид сетки нот, если его сменили.
    pub(super) fn remember_notes(&mut self) {
        let shown = self.state.timeline.notes.choices;
        if shown != self.workspace.memory().notes {
            self.workspace.set_notes(shown);
        }
    }

    /// Запоминает вид панели ключей, если его сменили.
    pub(super) fn remember_key_panel(&mut self) {
        let desk = &self.state.timeline.keys;
        let shown = KeyPanelView {
            curves: desk.view == KeyView::Curves,
            speed: desk.curve == CurveKind::Speed,
            height: desk.curves_height,
        };
        if shown != self.workspace.memory().key_panel {
            self.workspace.set_key_panel(shown);
        }
    }

    /// Раздел Animate узнаёт, сколько длятся новые движения. Нелепое число из файла прижато.
    pub(super) fn follow_motion_settings(&mut self) {
        self.state.count_length = self.workspace.settings().tables.count_length();
        let limits = MotionParameter::Length.described().limits();
        let seconds = self.workspace.settings().motion_seconds;
        let seconds = seconds.filter(|seconds| seconds.is_finite());
        self.state.motion_length = seconds
            .and_then(|seconds| Time::try_from_secs_f64(f64::from(limits.clamp(seconds))).ok());
    }

    /// И какой звук предложить тем, что пойдут под него.
    pub(super) fn follow_motion_sound(&mut self) {
        let automation = self.sound.automation();
        let tracks = self.controller.document().tracks().iter().map(Track::id);
        let is_music = |track: &TrackId| automation.role(*track) == Some(SoundRole::Music);
        self.state.motion_sound = MotionSound {
            borders: self.workspace.settings().pitch.borders(),
            music: tracks.filter(is_music).collect(),
        };
    }

    /// Инструменты кадра узнают, как проходить новые точки пути и к чему липнуть.
    pub(super) fn follow_path_settings(&mut self) {
        self.state.canvas.snap = self.workspace.settings().frame_snap;
        self.state
            .canvas
            .formats
            .clone_from(&self.workspace.settings().frame_formats);
        self.state.canvas.picks_clips = self.workspace.settings().picture_picking;
        self.state.canvas.new_point_bend = if self.workspace.settings().round_paths {
            Bend::Smooth
        } else {
            Bend::Corner
        };
    }

    /// Меняет настройки от имени человека за этим окном. Другой дороги у окна нет: чужие программы идут той же, только со своими
    /// правами.
    pub(super) fn change_settings(&mut self, edit: impl FnOnce(&mut WorkspaceSettings)) {
        let cause = self.settings_signature();
        #[cfg(test)]
        let before = self.workspace.settings().clone();
        let home = self.workspace.home();
        home.change_as_owner(cause, self.workspace.settings(), edit);
        self.follow_settings();
        #[cfg(test)]
        super::reached::note_settings(&before, self.workspace.settings(), "settings.set");
    }

    /// То же для раздела, который панель отдаёт целиком: из него берут только то, что человек тронул. Сличают с тем, что ему
    /// показали, а не с нынешним: соседнее поле за это время могла сменить чужая программа.
    pub(super) fn change_section<Section>(
        &mut self,
        touched: Touched<Section>,
        section: impl Fn(&mut WorkspaceSettings) -> &mut Section,
    ) {
        let mut shown = WorkspaceSettings::clone(self.workspace.settings());
        *section(&mut shown) = touched.shown;
        let cause = self.settings_signature();
        #[cfg(test)]
        let before = self.workspace.settings().clone();
        let home = self.workspace.home();
        home.change_as_owner(cause, &shown, |own| {
            *section(own) = touched.wanted;
        });
        self.follow_settings();
        #[cfg(test)]
        super::reached::note_settings(&before, self.workspace.settings(), "settings.set");
    }

    /// Возвращает настройкам обычные значения. Забывается сам выбор: в файле этих ключей больше нет.
    fn reset_settings(&mut self, settings: &[&'static Setting]) {
        let cause = self.settings_signature();
        #[cfg(test)]
        let before = self.workspace.settings().clone();
        self.workspace.home().reset_as_owner(cause, settings);
        self.follow_settings();
        #[cfg(test)]
        super::reached::note_settings(&before, self.workspace.settings(), "settings.reset");
    }

    /// Одна на всё движение руки: ползунок меняет настройку каждый кадр, а операция у этого одна.
    fn settings_signature(&mut self) -> Cause {
        let cause = &mut self.settings_hand.cause;
        cause.get_or_insert_with(|| self.controller.sign()).clone()
    }

    /// Движение держится за кнопку, которой начато: кончается, когда отпустили её, и новое её нажатие начинает новое. Другие
    /// кнопки посреди протяжки его не рвут. Без кнопки, от клавиши, каждый кадр — своё.
    pub(super) fn follow_settings_hand(&mut self, context: &egui::Context) {
        context.input(|input| self.settings_hand.follow(&input.pointer));
    }

    /// С этого мига настройки сами доходят до файла и до других программ, рисует окно кадры или нет.
    pub(super) fn keep_settings(&mut self) -> std::io::Result<()> {
        let keeper = SettingsKeeper::start(self.workspace.home().clone())?;
        self.settings_keeper = Some(keeper);
        Ok(())
    }

    /// Берёт перемены настроек, кто бы их ни сделал: это окно, чужая программа, второе окно или правка файла руками.
    pub(super) fn follow_settings(&mut self) {
        if let Some(before) = self.workspace.catch_up() {
            self.obey_settings(Some(&before));
        }
    }

    /// Единственное место, где сказано, что делать окну и движку, когда настройка сменилась. `before` — прежние настройки, а
    /// при запуске их нет.
    ///
    /// Здесь только то, что надо сделать в миг перемены. Остальное каждый кадр или каждая новая работа сами читают из настроек:
    /// тема, масштаб, дверь, рецепты улучшения кадров, поиск пауз. Начатая работа держит настройки, с которыми её заказали.
    pub(super) fn obey_settings(&mut self, before: Option<&WorkspaceSettings>) {
        let now = Arc::clone(self.workspace.settings());
        self.state.library.hover_previews = now.hover_previews;
        let favorites = now.favorite_effects.iter();
        self.state.library.favorites = favorites.filter_map(|name| Id::new(name)).collect();
        self.follow_path_settings();
        self.follow_motion_settings();
        self.black_box.describe_settings(facts_for_report(&now));
        let Some(before) = before else {
            return;
        };
        if now.autosaving() != before.autosaving() {
            self.save.save_itself(now.autosaving());
        }
        if now.unsaved_work != before.unsaved_work {
            self.save.keep_copies(now.unsaved_work.copies());
        }
        if now.tracking != before.tracking {
            self.tracking_network
                .follow_settings(&now.tracking, &self.controller);
        }
        let models =
            |own: &WorkspaceSettings| (own.tracking.model.clone(), own.object_masks.model.clone());
        if models(&now) != models(before) {
            let cutting = now.of_works().objects.cutting;
            self.objects.follow_settings(&cutting, &self.controller);
        }
        if now.speech_model != before.speech_model {
            let model = now.speech_model.as_deref();
            self.transcript.follow_settings(model, &self.controller);
        }
        if now.black_box != before.black_box {
            self.black_box.apply(recorder_settings(&now.black_box));
        }
    }

    /// Просьба меню или панели. О самом окне — его памяти, остальное — настройкам.
    pub(super) fn apply_workspace_action(
        &mut self,
        action: WorkspaceAction,
        context: &egui::Context,
    ) {
        match action {
            WorkspaceAction::TogglePanel(panel) => self.workspace.toggle_panel(panel),
            WorkspaceAction::ToggleMixer => self.workspace.toggle_mixer(),
            WorkspaceAction::ResetLayout => {
                self.workspace.reset_layout(context);
                self.change_settings(|own| own.scale = UiScale::default());
            }
            WorkspaceAction::SetScale(scale) => self.change_settings(|own| own.scale = scale),
            WorkspaceAction::SetTheme(theme) => self.change_settings(|own| own.theme = theme),
            WorkspaceAction::SetPauseOnScrub(pauses) => {
                self.change_settings(|own| own.pause_on_scrub = pauses);
            }
            WorkspaceAction::SetBlackBox(wanted) => {
                self.change_section(*wanted, |own| &mut own.black_box);
            }
            WorkspaceAction::SetDoor(wanted) => self.change_section(*wanted, |own| &mut own.door),
        }
    }

    pub(super) fn apply_setting(&mut self, action: SettingsAction, context: &egui::Context) {
        match action {
            SettingsAction::Workspace(action) => self.apply_workspace_action(action, context),
            SettingsAction::SetAutosavePeriod(every) => {
                // Дольше предела срок не бывает: поле держит его само.
                let seconds = every.as_secs().try_into().unwrap_or(u32::MAX);
                self.change_settings(|own| own.autosave_seconds = seconds);
            }
            SettingsAction::ToggleAutosave => {
                self.apply_file_choice(crate::ui::file_menu::FileMenuChoice::ToggleAutosave);
            }
            SettingsAction::SetUnsavedWork(wanted) => {
                self.change_section(wanted, |own| &mut own.unsaved_work);
            }
            SettingsAction::TogglePicturePicking => self.toggle_picture_picking(),
            SettingsAction::ToggleHoverPreviews => {
                self.change_settings(|own| own.hover_previews = !own.hover_previews);
            }
            SettingsAction::ToggleKeepMusic => {
                self.change_settings(|own| own.keep_music = !own.keep_music);
            }
            SettingsAction::ToggleRoundPaths => {
                self.change_settings(|own| own.round_paths = !own.round_paths);
            }
            SettingsAction::ToggleFrameSnap => {
                self.change_settings(|own| own.frame_snap = own.frame_snap.reversed());
            }
            SettingsAction::SetMotionSeconds(seconds) => {
                self.change_settings(|own| own.motion_seconds = seconds);
            }
            SettingsAction::SetVoice(voice) => self.change_section(voice, |own| &mut own.voice),
            SettingsAction::SetTracking(tracking) => {
                self.change_section(tracking, |own| &mut own.tracking);
            }
            SettingsAction::SetDetail(detail) => self.change_section(detail, |own| &mut own.detail),
            SettingsAction::SetNoise(noise) => self.change_section(noise, |own| &mut own.noise),
            SettingsAction::SetSmoothMotion(motion) => {
                self.change_section(motion, |own| &mut own.smooth_motion);
            }
            SettingsAction::SetObjectMasks(masks) => {
                self.change_section(masks, |own| &mut own.object_masks);
            }
            SettingsAction::SetRenderCache(wanted) => {
                self.change_section(wanted, |own| &mut own.render_cache);
            }
            SettingsAction::Return(settings) => self.reset_settings(&settings),
            SettingsAction::MeasureFormats => self.measure_formats(),
            SettingsAction::Track(request) => self.follow_track_request(request),
            SettingsAction::SetProxies(proxies) => {
                self.change_section(proxies, |own| &mut own.proxies);
            }
            SettingsAction::TryProxyFormat => self.try_proxy_format(),
            SettingsAction::SetOriginals(originals) => {
                self.change_section(originals, |own| &mut own.originals);
            }
            SettingsAction::SetOccupied(occupied) => {
                self.change_section(occupied, |own| &mut own.occupied);
            }
            SettingsAction::SetStorage(storage) => {
                self.change_section(storage, |own| &mut own.storage);
            }
            SettingsAction::ChooseCacheFolder => self.ask_for_file(FilePurpose::CacheFolder),
            SettingsAction::UseUsualCacheFolder => self.use_cache_folder(None),
            SettingsAction::Diagnostics(action) => self.apply_diagnostics(action),
            SettingsAction::Connections(action) => self.apply_connections(action),
            SettingsAction::ClearCache(kind) => {
                self.ask_work(CLEAR, &ClearInput::of(kind), AskedFor::Room);
            }
        }
    }

    /// Человек выбрал папку кеша. `corner` — место в ней, которое уже завёл поток диалога.
    pub(super) fn choose_cache_folder(&mut self, corner: std::io::Result<PathBuf>) {
        match corner {
            Ok(corner) => self.use_cache_folder(Some(corner)),
            Err(error) => self
                .state
                .notify(format!("This folder cannot be used: {error}")),
        }
    }

    fn use_cache_folder(&mut self, folder: Option<PathBuf>) {
        self.change_settings(|own| own.storage.folder = folder);
    }

    /// Уборка сделала всё, что могла, а места всё равно нет. Готовить кадры дальше — значит
    /// выбрасывать нужное.
    pub(super) fn is_cache_full(&self) -> bool {
        let limit = self.workspace.settings().storage.limit();
        self.engine_ports.cache().is_full(limit)
    }

    /// Раз в кадр: сколько места занято. Прибирает кеш служба, а окно говорит ей, не выбирают ли предел прямо сейчас.
    pub(super) fn follow_cache(&mut self, context: &egui::Context) {
        let cache = self.engine_ports.cache();
        let settings = &self.state.settings;
        let is_shown = settings.is_open() && settings.page == SettingsPage::Storage;
        let every = self.workspace.settings().files_checked_every();
        cache.limits_are_chosen(settings.is_open());
        cache.is_on_screen(is_shown, every);
        if is_shown {
            // Пока страница видна, числа на ней идут за диском, даже если руку от мыши убрали.
            wake_after(context, every);
        }
        self.state.settings.cache = cache.usage();
        // Кто бы об этом ни просил и чем бы работа ни кончилась: окно забывает, что у него было готового. Службам об этом говорит сама очистка.
        self.playback.follow_clearings(cache.clearings());
    }

    /// Человек просил очистить кеш и должен узнать, сколько места освободилось на самом деле.
    pub(super) fn end_clearing(&mut self, state: JobState) {
        let text = match state {
            JobState::Done { result } => {
                let freed = result.and_then(|told| told.get(FREED)?.as_u64());
                settings::storage::freed_text(freed.unwrap_or_default())
            }
            JobState::Failed { refusal } => self.controller.refusal_text(&refusal),
            // Остановил он сам, а сколько осталось, видно на странице.
            _ => return,
        };
        self.state.notify(text);
    }
}

#[cfg(test)]
#[path = "settings_returns_tests.rs"]
mod returns_tests;
#[cfg(test)]
#[path = "settings_desk_tests.rs"]
mod tests;
