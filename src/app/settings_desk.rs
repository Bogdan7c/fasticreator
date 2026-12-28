//! Окно настроек: исполняет его просьбы и присматривает за кешем.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::model::keyframe::Bend;
use crate::model::{
    ids::TrackId, motion::MotionParameter, project::Track, sound_care::SoundRole, time::Time,
};
use crate::state::{
    key_desk::{CurveKind, KeyView},
    motion_sound::MotionSound,
};
use crate::workspace::KeyPanelSettings;
use crate::{
    engine::{cache_care::Allowance, cache_folder::cache_home},
    personal_home::usual_cache,
    saving::Autosaving,
    state::settings_window::SettingsPage,
    ui::{
        connections::ConnectionsView,
        settings::{self, SettingsAction, SettingsView},
    },
};
use std::path::{Path, PathBuf};

/// Папка кеша внутри выбранной: рядом с чужими файлами свои не рассыпаем.
const FOLDER_NAME: &str = "fasticreator-cache";
/// Папка с тем же смыслом от прежнего имени программы: вкладывать в неё ещё одну незачем.
const FORMER_FOLDER_NAME: &str = "fasticut-cache";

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
        let known = self.workspace.settings().key_panel;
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
        self.state.timeline.notes.choices = self.workspace.settings().notes;
    }

    /// Запоминает вид сетки нот, если его сменили.
    pub(super) fn remember_notes(&mut self) {
        let shown = self.state.timeline.notes.choices;
        if shown != self.workspace.settings().notes {
            self.workspace.set_notes(shown);
        }
    }

    /// Запоминает вид панели ключей, если его сменили.
    pub(super) fn remember_key_panel(&mut self) {
        let desk = &self.state.timeline.keys;
        let shown = KeyPanelSettings {
            curves: desk.view == KeyView::Curves,
            speed: desk.curve == CurveKind::Speed,
            height: desk.curves_height,
        };
        if shown != self.workspace.settings().key_panel {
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

    pub(super) fn apply_setting(&mut self, action: SettingsAction, context: &egui::Context) {
        match action {
            SettingsAction::Workspace(action) => {
                self.workspace.apply(action, context, &self.config.layout);
                self.follow_black_box_settings();
            }
            SettingsAction::SetAutosavePeriod(every) => {
                let is_on = self.save.autosave_enabled();
                let now = context.input(|input| input.time);
                self.set_autosaving(Autosaving { is_on, every }, now);
            }
            SettingsAction::ToggleAutosave => {
                let now = context.input(|input| input.time);
                self.apply_file_choice(crate::ui::file_menu::FileMenuChoice::ToggleAutosave, now);
            }
            SettingsAction::TogglePicturePicking => self.toggle_picture_picking(),
            SettingsAction::ToggleHoverPreviews => {
                self.workspace.toggle_hover_previews();
                self.state.library.hover_previews = self.workspace.settings().hover_previews;
            }
            SettingsAction::ToggleKeepMusic => self.workspace.toggle_keep_music(),
            SettingsAction::ToggleRoundPaths => {
                self.workspace.toggle_round_paths();
                self.follow_path_settings();
            }
            SettingsAction::ToggleFrameSnap => {
                self.workspace.toggle_frame_snap();
                self.follow_path_settings();
            }
            SettingsAction::SetMotionSeconds(seconds) => {
                self.workspace.set_motion_seconds(seconds);
                self.follow_motion_settings();
            }
            SettingsAction::SetTracking(tracking) => {
                self.tracking_network.follow_settings(&tracking);
                self.workspace.set_tracking(tracking);
            }
            SettingsAction::SetDetail(detail) => self.workspace.set_detail(detail),
            SettingsAction::SetNoise(noise) => self.workspace.set_noise(noise),
            SettingsAction::SetSmoothMotion(motion) => self.workspace.set_smooth_motion(motion),
            SettingsAction::SetObjectMasks(masks) => self.workspace.set_object_masks(masks),
            SettingsAction::SetRenderCache(settings) => self.workspace.set_render_cache(settings),
            SettingsAction::MeasureFormats => self.cache_desk.measure_formats(),
            SettingsAction::Track(request) => self.follow_track_request(request),
            SettingsAction::SetProxies(proxies) => self.workspace.set_proxies(proxies),
            SettingsAction::CheckProxyFormat(recipe) => self.cache_desk.check_recipe(recipe),
            SettingsAction::SetOriginals(originals) => self.workspace.set_originals(originals),
            SettingsAction::SetOccupied(occupied) => self.workspace.set_occupied(occupied),
            SettingsAction::SetStorage(storage) => {
                self.workspace.set_storage(storage);
                // Место освобождается не сразу: число ещё могут крутить.
                self.cache_checked_at = None;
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
        let is_ours = chosen
            .file_name()
            .is_some_and(|name| name == FOLDER_NAME || name == FORMER_FOLDER_NAME);
        let folder = if is_ours {
            chosen.to_owned()
        } else {
            chosen.join(FOLDER_NAME)
        };
        self.use_cache_folder(Some(folder));
    }

    fn use_cache_folder(&mut self, folder: Option<PathBuf>) {
        if let Some(folder) = &folder
            && let Err(error) = std::fs::create_dir_all(folder)
        {
            self.state
                .notify(format!("This folder cannot be used: {error}"));
            return;
        }
        let mut storage = self.workspace.settings().storage.clone();
        storage.folder = folder;
        self.workspace.set_storage(storage);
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
