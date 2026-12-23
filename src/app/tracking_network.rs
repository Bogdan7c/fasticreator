//! Нейросеть для слежения: какая выбрана, есть ли она на диске и скачивание по просьбе.
//!
//! Без неё предметы ищет обычный трекер. Сама программа ничего не скачивает.
use super::EditorApp;
use crate::{
    engine::models::{ModelDownload, ModelLibrary},
    state::track_tool::NetworkView,
    ui::notices::store_error_text,
    workspace::TrackingSettings,
};
use media_engine::tracking::Recognition;
use model_store::{Model, Presence};

pub(super) struct TrackingNetwork {
    models: Box<dyn ModelLibrary>,
    /// Место выбранной модели в каталоге.
    chosen: usize,
    download: Option<Box<dyn ModelDownload>>,
    /// Что лежит на диске. Каждый кадр туда не заглядываем.
    presence: Presence,
    /// Чем кончилось неудачное скачивание.
    failure: Option<String>,
}

impl TrackingNetwork {
    /// `chosen` — модель из настроек. Нет такой или не выбирали — берётся первая в каталоге.
    pub(super) fn new(models: Box<dyn ModelLibrary>, chosen: Option<&str>) -> Self {
        let mut all = models.catalogue().tracking.iter();
        let chosen = chosen.and_then(|chosen| all.position(|model| model.id == chosen));
        let mut network = Self {
            models,
            chosen: chosen.unwrap_or(0),
            download: None,
            presence: Presence::Absent,
            failure: None,
        };
        network.look_at_disk();
        network
    }

    fn model(&self) -> &Model {
        &self.models.catalogue().tracking[self.chosen]
    }

    fn look_at_disk(&mut self) {
        self.presence = self.models.presence(self.model());
    }

    /// Помощь для нового поиска. `None` — сети нет на диске или её выключили.
    pub(super) fn recognition(&mut self, settings: &TrackingSettings) -> Option<Recognition> {
        let pace = settings.pace()?;
        // Файлы могли удалить или положить мимо программы.
        self.look_at_disk();
        (self.presence == Presence::Ready).then(|| Recognition {
            model: self.models.folder(self.model()),
            pace,
        })
    }

    pub(super) fn fetch(&mut self) {
        self.failure = None;
        self.look_at_disk();
        if self.download.is_some() || self.presence == Presence::Ready {
            return;
        }
        let model = self.model().clone();
        match self.models.download(&model) {
            Ok(download) => self.download = Some(download),
            Err(error) => {
                eprintln!("Модель {} не скачивается: {error}", model.id);
                self.failure = Some(store_error_text(&error));
            }
        }
    }

    /// Брошенное скачивание останавливается само, скачанное остаётся.
    pub(super) fn stop_fetching(&mut self) {
        self.download = None;
        self.look_at_disk();
    }

    fn follow_download(&mut self) {
        let Some(outcome) = self.download.as_ref().and_then(|download| download.poll()) else {
            return;
        };
        self.stop_fetching();
        if let Err(error) = outcome {
            eprintln!("Модель не скачана: {error}");
            self.failure = Some(store_error_text(&error));
        }
    }

    fn view(&self, settings: &TrackingSettings) -> NetworkView {
        if settings.pace().is_none() || self.presence == Presence::Ready {
            return NetworkView::Settled;
        }
        if let Some(download) = &self.download {
            let (done, total) = download.progress();
            return NetworkView::Downloading { done, total };
        }
        NetworkView::Missing {
            bytes: self.models.missing(self.model()),
            is_partial: matches!(self.presence, Presence::Partial { .. }),
            failure: self.failure.clone(),
        }
    }
}

impl EditorApp {
    /// Раз в кадр: забирает скачанное и говорит панели, что показать.
    pub(super) fn follow_tracking_network(&mut self, context: &egui::Context) {
        self.tracking_network.follow_download();
        let view = self
            .tracking_network
            .view(&self.workspace.settings().tracking);
        if matches!(view, NetworkView::Downloading { .. }) {
            context.request_repaint_after(self.config.background.tracking_interval);
        }
        self.state.track_tool.network = view;
    }
}

#[cfg(test)]
#[path = "tracking_network_tests.rs"]
mod tests;
