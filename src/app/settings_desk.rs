//! Окно настроек: исполняет его просьбы и присматривает за кешем.
use super::{EditorApp, black_box_desk::recorder_settings, file_dialogs::FilePurpose};
use crate::preferences::touched::Touched;
use crate::{
    engine::{cache_care::Allowance, cache_folder::cache_home},
    model::{
        ids::TrackId, keyframe::Bend, motion::MotionParameter, project::Track,
        sound_care::SoundRole, time::Time,
    },
    personal_home::usual_cache,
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
        KeyPanelView, SettingsKeeper, UiScale, WorkspaceAction, WorkspaceSettings,
        storage::corner_in,
    },
};
use kernel::Cause;
use property::Id;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Сколько места держать под новую работу: двадцатую часть предела.
const fn room_within(limit: u64) -> u64 {
    limit / 20
}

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
        if door.is_some() {
            // Сроки и последние дела идут и без движения мыши.
            let every = self.config.background.diagnostics_interval;
            ui.ctx().request_repaint_after(every);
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
            formats: self.cache_desk.trials(),
            measuring: self.cache_desk.measuring(),
            check: self.cache_desk.last_check(),
            cache_home: cache_home(),
            next_cache_home: &next_cache_home,
            diagnostics: diagnostics.as_ref(),
            connections: door.as_ref().map(|door| ConnectionsView {
                door,
                past: past.as_ref(),
            }),
        };
        let actions = settings::show(ui, &mut self.state.settings, &self.config, &view);
        for action in actions {
            self.apply_setting(action, ui.ctx());
        }
    }

    /// Страница показывает числа этого компьютера, поэтому первый раз их снимают без просьбы.
    fn learn_formats(&mut self) {
        let desk = &self.cache_desk;
        if desk.trials().is_blank() && desk.measuring().is_none() {
            self.cache_desk.measure_formats();
        }
    }

    pub(super) fn open_settings(&mut self) {
        self.state.settings.open();
        // Пока окно было закрыто, кеш мог вырасти.
        self.fit_cache();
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
        let home = self.workspace.home();
        home.change_as_owner(cause, self.workspace.settings(), edit);
        self.follow_settings();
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
        let home = self.workspace.home();
        home.change_as_owner(cause, &shown, |own| {
            *section(own) = touched.wanted;
        });
        self.follow_settings();
    }

    /// Одна на всё движение руки: ползунок меняет настройку каждый кадр, а операция у этого одна.
    fn settings_signature(&mut self) -> Cause {
        let hand = &mut self.settings_hand;
        hand.get_or_insert_with(|| self.controller.sign()).clone()
    }

    /// Движение кончилось, когда кнопку мыши отпустили; новое нажатие начинает новое. Клавиша — каждый раз своё.
    pub(super) fn follow_settings_hand(&mut self, context: &egui::Context) {
        let goes_on = context.input(|input| {
            let pointer = &input.pointer;
            // В кадре, где кнопку отпустили, приходит последнее значение того же движения.
            !pointer.any_pressed() && (pointer.any_down() || pointer.any_released())
        });
        if !goes_on {
            self.settings_hand = None;
        }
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
        let Some(before) = before else {
            return;
        };
        if now.autosaving() != before.autosaving() {
            self.save.save_itself(now.autosaving());
        }
        if now.tracking != before.tracking {
            self.tracking_network
                .follow_settings(&now.tracking, &self.controller);
        }
        let models =
            |own: &WorkspaceSettings| (own.tracking.model.clone(), own.object_masks.model.clone());
        if models(&now) != models(before) {
            let (holder, edge) = models(&now);
            let chosen = [holder.as_deref(), edge.as_deref()];
            self.objects.follow_settings(chosen, &self.controller);
        }
        if now.speech_model != before.speech_model {
            let model = now.speech_model.as_deref();
            self.transcript.follow_settings(model, &self.controller);
        }
        if now.black_box != before.black_box {
            self.black_box.apply(recorder_settings(&now.black_box));
        }
        if now.storage != before.storage {
            // Место освобождается не сразу: число ещё могут крутить.
            self.cache_checked_at = None;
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
            SettingsAction::MeasureFormats => self.cache_desk.measure_formats(),
            SettingsAction::Track(request) => self.follow_track_request(request),
            SettingsAction::SetProxies(proxies) => {
                self.change_section(proxies, |own| &mut own.proxies);
            }
            SettingsAction::CheckProxyFormat(recipe) => self.cache_desk.check_recipe(recipe),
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
                self.is_clearing_cache = true;
                self.cache_care.clear(kind);
            }
        }
    }

    pub(super) fn choose_cache_folder(&mut self, chosen: &Path) {
        self.use_cache_folder(Some(corner_in(chosen)));
    }

    fn use_cache_folder(&mut self, folder: Option<PathBuf>) {
        if let Some(folder) = &folder
            && let Err(error) = std::fs::create_dir_all(folder)
        {
            self.state
                .notify(format!("This folder cannot be used: {error}"));
            return;
        }
        self.change_settings(|own| own.storage.folder = folder);
    }

    fn fit_cache(&self) {
        let storage = &self.workspace.settings().storage;
        self.cache_care.tidy(Allowance {
            limit: storage.limit(),
            room: room_within(storage.limit()),
            opened: self.project_opened,
            keep_outdated: storage.keep_outdated.period(),
            keep_unused: storage.keep_unused.period(),
        });
    }

    /// Кеш вырос: уборка пройдёт при первой возможности.
    pub(super) fn tidy_cache_soon(&mut self) {
        self.cache_checked_at = None;
    }

    /// Уборка сделала всё, что могла, а места всё равно нет. Готовить кадры дальше — значит
    /// выбрасывать нужное.
    pub(super) fn is_cache_full(&self) -> bool {
        let limit = self.workspace.settings().storage.limit();
        let usage = self.state.settings.cache;
        usage.is_some_and(|usage| usage.whole().saturating_add(room_within(limit)) > limit)
    }

    /// Раз в кадр: следит за пределом и узнаёт, сколько места занято.
    pub(super) fn follow_cache(&mut self, now: f64) {
        let pause = self.config.background.cache_check_interval.as_secs_f64();
        let is_time = self.cache_checked_at.is_none_or(|last| now - last > pause);
        // Поле с пределом ещё тянут: освобождать место по каждому числу на пути нельзя.
        if is_time && !self.state.settings.is_open() {
            self.cache_checked_at = Some(now);
            self.fit_cache();
        }
        let Some(usage) = self.cache_care.news() else {
            return;
        };
        self.state.settings.cache = Some(usage);
        if std::mem::take(&mut self.is_clearing_cache) {
            // Нужное открытому проекту посчитается снова.
            self.playback.forget_ready_work();
            self.frames_ahead.look_at_disk();
            self.originals.look_at_disk();
            self.proxies.look_at_disk();
            self.cache_desk.forget();
            self.clean.forget();
            self.detail.forget();
            self.smooth.forget();
        }
    }
}

#[cfg(test)]
#[path = "settings_desk_tests.rs"]
mod tests;
