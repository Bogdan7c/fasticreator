//! Окно настроек: исполняет его просьбы и присматривает за кешем.
use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    engine::cache_folder::{cache_home, usual_cache_home},
    state::settings_window::SettingsPage,
    ui::settings::{self, SettingsAction, SettingsView},
};
use std::path::{Path, PathBuf};

/// Папка кеша внутри выбранной: рядом с чужими файлами свои не рассыпаем.
const FOLDER_NAME: &str = "fasticut-cache";

impl EditorApp {
    pub(super) fn show_settings(&mut self, ui: &mut egui::Ui) {
        if !self.state.settings.is_open() {
            return;
        }
        if self.state.settings.page == SettingsPage::RenderCache {
            self.learn_formats();
        }
        let settings = self.workspace.settings();
        let chosen = settings.storage.folder.clone();
        let next_cache_home = chosen.unwrap_or_else(usual_cache_home);
        let view = SettingsView {
            settings,
            network: &self.state.track_tool.network,
            formats: self.cache_desk.trials(),
            measuring: self.cache_desk.measuring(),
            cache_home: cache_home(),
            next_cache_home: &next_cache_home,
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

    fn apply_setting(&mut self, action: SettingsAction, context: &egui::Context) {
        match action {
            SettingsAction::Workspace(action) => {
                self.workspace.apply(action, context, &self.config.layout);
            }
            SettingsAction::ToggleAutosave => {
                let now = context.input(|input| input.time);
                self.apply_file_choice(crate::ui::file_menu::FileMenuChoice::ToggleAutosave, now);
            }
            SettingsAction::ToggleHoverPreviews => {
                self.workspace.toggle_hover_previews();
                self.state.library.hover_previews = self.workspace.settings().hover_previews;
            }
            SettingsAction::ToggleKeepMusic => self.workspace.toggle_keep_music(),
            SettingsAction::SetTracking(tracking) => self.workspace.set_tracking(tracking),
            SettingsAction::SetRenderCache(settings) => self.workspace.set_render_cache(settings),
            SettingsAction::MeasureFormats => self.cache_desk.measure_formats(),
            SettingsAction::Track(request) => self.follow_track_request(request),
            SettingsAction::SetCacheLimit(limit) => {
                let mut storage = self.workspace.settings().storage.clone();
                storage.limit_gb = limit;
                self.workspace.set_storage(storage);
                // Место освобождается не сразу: число ещё могут крутить.
                self.cache_checked_at = None;
            }
            SettingsAction::ChooseCacheFolder => self.ask_for_file(FilePurpose::CacheFolder),
            SettingsAction::UseUsualCacheFolder => self.use_cache_folder(None),
            SettingsAction::ClearCache(kind) => {
                self.is_clearing_cache = true;
                self.cache_care.clear(kind);
            }
        }
    }

    pub(super) fn choose_cache_folder(&mut self, chosen: &Path) {
        let is_ours = chosen.file_name().is_some_and(|name| name == FOLDER_NAME);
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
        self.cache_care
            .fit(self.workspace.settings().storage.limit());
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
            self.cache_desk.forget();
        }
    }
}

#[cfg(test)]
#[path = "settings_desk_tests.rs"]
mod tests;
