//! Чёрный ящик глазами программы: берёт настройки у `workspace`, исполняет просьбы страницы и сообщает об
//! отчётах. Самим рекордером владеет [`crate::black_box`].

use super::{EditorApp, file_dialogs::FilePurpose};
use crate::{
    black_box::{BlackBox, FragmentId, Settings},
    config::AppConfig,
    personal_home::Home,
    ui::settings::{
        SettingsAction,
        diagnostics::{DiagnosticsAction, DiagnosticsView, words},
    },
    workspace::{BlackBoxSettings, WorkspaceAction, store::WorkspaceStore},
};
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Папка журнала внутри личной папки программы и внутри выбранной человеком. Не настройка: папку выбирают
/// целиком, а имя внутри неё только отделяет файлы журнала от чужих.
const USUAL_FOLDER: &str = "diagnostics";
const CHOSEN_FOLDER: &str = "fasticreator-diagnostics";
/// Имя, которое диалог предлагает отчёту: его меняет человек.
const REPORT_NAME: &str = "Fasticreator report";

fn usual_folder() -> Option<PathBuf> {
    Home::Own.folder().map(|own| own.join(USUAL_FOLDER))
}

/// Заводит журнал всей программы по настройкам из файла. Зовут раньше движка и видеокарты: всё, что
/// случится при их запуске, уже записано. Непринятый файл настроек даёт значения по умолчанию — о нём скажет
/// окно, когда прочитает файл само.
pub(crate) fn start_black_box(config: &AppConfig, workspace_path: Option<&Path>) -> BlackBox {
    BlackBox::start(black_box_settings(config, workspace_path))
}

/// Настройки из файла для тех, у кого окна нет или ещё нет.
pub(crate) fn black_box_settings(config: &AppConfig, workspace_path: Option<&Path>) -> Settings {
    let store = workspace_path.map_or_else(WorkspaceStore::from_system, |path| {
        WorkspaceStore::at(path.to_owned())
    });
    recorder_settings(&store.load(&config.layout).into_settings().black_box)
}

/// Настройки рекордера по настройкам окна.
pub(super) fn recorder_settings(settings: &BlackBoxSettings) -> Settings {
    settings.recorder(usual_folder())
}

impl EditorApp {
    /// Забирает готовое у чёрного ящика: итог записи отчёта виден и после закрытия настроек.
    pub(super) fn follow_black_box(&mut self, context: &egui::Context) {
        // Диалог ответил вне кадра настроек: его папка идёт общим входом здесь.
        if let Some(folder) = self.picked_diagnostics_folder.take() {
            let mut settings = self.workspace.settings().black_box.clone();
            settings.disk.folder = Some(folder);
            let change = WorkspaceAction::SetBlackBox(Box::new(settings));
            self.apply_setting(SettingsAction::Workspace(change), context);
        }
        if let Some(news) = self.black_box.poll() {
            self.state.notify(words::report_news(&news));
        }
        if self.black_box.is_saving() {
            context.request_repaint_after(self.config.background.diagnostics_interval);
        }
    }

    /// Всё, что показывает страница. Рассказы разбираются в фоне: здесь только то, что уже готово.
    pub(super) fn diagnostics_view(&mut self, context: &egui::Context) -> DiagnosticsView {
        // Страница показывает, как идёт запись прямо сейчас.
        context.request_repaint_after(self.config.background.diagnostics_interval);
        let status = self.black_box.status();
        let incidents = status
            .as_ref()
            .map(|status| self.black_box.incidents(status))
            .unwrap_or_default();
        DiagnosticsView {
            broken: self.black_box.broken().cloned(),
            status,
            incidents,
            is_saving: self.black_box.is_saving(),
            waits_for_restart: self.black_box.waits_for_restart(),
            was_corrected: !self.black_box.corrections().is_empty(),
            folder: recorder_settings(&self.workspace.settings().black_box)
                .disk
                .folder,
        }
    }

    pub(super) fn apply_diagnostics(&mut self, action: DiagnosticsAction) {
        match action {
            DiagnosticsAction::KeepLast => {
                let length = self.workspace.settings().black_box.keep_last();
                if let Err(refusal) = self.black_box.keep_last(length) {
                    self.state.notify(words::pin_refusal(refusal));
                }
            }
            DiagnosticsAction::Forget(id) => self.black_box.forget(id),
            DiagnosticsAction::SaveReport(id) => self.ask_where_to_save_report(id),
            DiagnosticsAction::ChooseFolder => self.ask_for_file(FilePurpose::DiagnosticsFolder),
            DiagnosticsAction::ShowFolder(folder) => {
                if let Err(error) = (self.folder_opener)(&folder) {
                    self.state.notify(words::folder_not_opened(&error));
                }
            }
        }
    }

    /// Настройка действует сразу; те же самые рекордер не трогают.
    pub(super) fn follow_black_box_settings(&mut self) {
        let settings = recorder_settings(&self.workspace.settings().black_box);
        self.black_box.apply(settings);
    }

    /// Отчёт уходит вместе с рассказом теми же словами, что и строка страницы.
    pub(super) fn save_diagnostics_report(&mut self, id: FragmentId, target: &Path) {
        let status = self.black_box.status();
        let incidents = status.map(|status| self.black_box.incidents(&status));
        let incident = incidents
            .into_iter()
            .flatten()
            .find(|incident| incident.id == id);
        // Происшествия уже нет — не будет и отчёта, об этом скажет ответ.
        let story = incident.map(|incident| words::report_story(&incident, SystemTime::now()));
        self.black_box
            .save_report(id, target.to_owned(), story.unwrap_or_default());
    }

    pub(super) fn choose_diagnostics_folder(&mut self, chosen: &Path) {
        let is_ours = chosen.file_name().is_some_and(|name| name == CHOSEN_FOLDER);
        let folder = if is_ours {
            chosen.to_owned()
        } else {
            chosen.join(CHOSEN_FOLDER)
        };
        self.picked_diagnostics_folder = Some(folder);
    }

    fn ask_where_to_save_report(&mut self, id: FragmentId) {
        let beside_project = self.save.location().and_then(Path::parent);
        let name = PathBuf::from(REPORT_NAME);
        let suggested = beside_project.map_or(name.clone(), |folder| folder.join(name));
        self.ask_for_file(FilePurpose::SaveReport { id, suggested });
    }
}
