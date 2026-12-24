//! Нейросети для слежения и поверхностей: какие выбраны и что они дают поиску.
//!
//! Без них предметы ищет обычный трекер.
use super::{
    EditorApp,
    model_pair::{ModelPair, chosen},
};
use crate::{
    engine::models::ModelLibrary, state::track_tool::NetworkView, workspace::TrackingSettings,
};
use media_engine::tracking::Recognition;
use model_store::{Catalogue, Model};
use std::path::PathBuf;

/// Места моделей в паре: та, что держит предмет, и та, что видит поверхности.
const HOLDER: usize = 0;
const SURFACES: usize = 1;

pub(super) struct TrackingNetwork(ModelPair);

fn wanted(catalogue: &Catalogue, settings: &TrackingSettings) -> [Model; 2] {
    [
        chosen(&catalogue.tracking, settings.model.as_deref()).clone(),
        chosen(&catalogue.surfaces, settings.surfaces.as_deref()).clone(),
    ]
}

impl TrackingNetwork {
    pub(super) fn new(models: Box<dyn ModelLibrary>, settings: &TrackingSettings) -> Self {
        let wanted = wanted(models.catalogue(), settings);
        Self(ModelPair::new(models, wanted))
    }

    pub(super) fn catalogue(&self) -> &Catalogue {
        self.0.catalogue()
    }

    /// Берёт модели, которые человек выбрал в настройках.
    pub(super) fn follow_settings(&mut self, settings: &TrackingSettings) {
        let wanted = wanted(self.0.catalogue(), settings);
        self.0.choose(wanted);
    }

    pub(super) fn look_at_disk(&mut self) {
        self.0.look_at_disk();
    }

    /// Помощь для нового поиска. `None` — сети нет на диске или её выключили.
    pub(super) fn recognition(&mut self, settings: &TrackingSettings) -> Option<Recognition> {
        let pace = settings.pace()?;
        // Файлы могли удалить или положить мимо программы.
        self.look_at_disk();
        let model = self.0.folder(HOLDER)?;
        Some(Recognition { model, pace })
    }

    /// Папки моделей, которые находят поверхности: рельеф и, если есть, вырезание вещей. `None` —
    /// без рельефа поверхностей не видно.
    pub(super) fn surface_folders(&self) -> Option<(PathBuf, Option<PathBuf>)> {
        Some((self.0.folder(SURFACES)?, self.0.folder(HOLDER)))
    }

    pub(super) fn fetch(&mut self) {
        self.0.fetch();
    }

    pub(super) fn stop_fetching(&mut self) {
        self.0.stop_fetching();
    }

    fn view(&self, settings: &TrackingSettings) -> NetworkView {
        if settings.pace().is_none() {
            return NetworkView::Settled;
        }
        self.0.view()
    }
}

impl EditorApp {
    /// Раз в кадр: забирает скачанное и говорит панели, что показать.
    pub(super) fn follow_tracking_network(&mut self, context: &egui::Context) {
        self.tracking_network.0.follow_download();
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
