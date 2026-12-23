//! Нейросети для слежения и поверхностей: какие выбраны, есть ли они на диске и скачивание по
//! просьбе.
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
use std::path::PathBuf;

pub(super) struct TrackingNetwork {
    models: Box<dyn ModelLibrary>,
    /// Место выбранной модели слежения в каталоге.
    chosen: usize,
    /// Что скачивается сейчас: модели идут по одной.
    download: Option<(Model, Box<dyn ModelDownload>)>,
    /// Что лежит на диске: слежение и поверхности. Каждый кадр туда не заглядываем.
    presence: [Presence; 2],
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
            presence: [Presence::Absent; 2],
            failure: None,
        };
        network.look_at_disk();
        network
    }

    /// Модель, которая держит предмет, и модель, которая видит поверхности.
    fn wanted(&self) -> [&Model; 2] {
        let catalogue = self.models.catalogue();
        [&catalogue.tracking[self.chosen], &catalogue.surfaces[0]]
    }

    pub(super) fn look_at_disk(&mut self) {
        self.presence = self.wanted().map(|model| self.models.presence(model));
    }

    fn is_whole(&self) -> bool {
        self.presence.iter().all(|known| *known == Presence::Ready)
    }

    /// Помощь для нового поиска. `None` — сети нет на диске или её выключили.
    pub(super) fn recognition(&mut self, settings: &TrackingSettings) -> Option<Recognition> {
        let pace = settings.pace()?;
        // Файлы могли удалить или положить мимо программы.
        self.look_at_disk();
        (self.presence[0] == Presence::Ready).then(|| Recognition {
            model: self.models.folder(self.wanted()[0]),
            pace,
        })
    }

    /// Папки моделей, которые находят поверхности: рельеф и, если есть, вырезание вещей. `None` —
    /// без рельефа поверхностей не видно.
    pub(super) fn surface_folders(&self) -> Option<(PathBuf, Option<PathBuf>)> {
        let [tracking, surfaces] = self.wanted();
        let is_ready = |index: usize| self.presence[index] == Presence::Ready;
        is_ready(1).then(|| {
            let cutout = is_ready(0).then(|| self.models.folder(tracking));
            (self.models.folder(surfaces), cutout)
        })
    }

    pub(super) fn fetch(&mut self) {
        self.failure = None;
        self.look_at_disk();
        if self.download.is_none() {
            self.fetch_next();
        }
    }

    /// Берётся за первую модель, которой не хватает.
    fn fetch_next(&mut self) {
        let missing = self.wanted().into_iter().zip(self.presence);
        let missing = missing.filter(|(_, presence)| *presence != Presence::Ready);
        let Some(model) = missing.map(|(model, _)| model.clone()).next() else {
            return;
        };
        match self.models.download(&model) {
            Ok(download) => self.download = Some((model, download)),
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
        let outcome = self.download.as_ref();
        let Some((id, outcome)) =
            outcome.and_then(|(model, download)| Some((model.id.clone(), download.poll()?)))
        else {
            return;
        };
        self.stop_fetching();
        if let Err(error) = outcome {
            eprintln!("Модель {id} не скачана: {error}");
            self.failure = Some(store_error_text(&error));
            return;
        }
        let wanted = self.wanted().into_iter().zip(self.presence);
        let is_here =
            |(model, presence): (&Model, Presence)| model.id == id && presence == Presence::Ready;
        // Скачанного вдруг нет на диске: второй раз подряд за то же не берёмся.
        if wanted.into_iter().any(is_here) {
            self.fetch_next();
        }
    }

    fn view(&self, settings: &TrackingSettings) -> NetworkView {
        if settings.pace().is_none() || self.is_whole() {
            return NetworkView::Settled;
        }
        let wanted = self.wanted();
        if let Some((model, download)) = &self.download {
            let (done, total) = download.progress();
            // Обе модели для человека — одно скачивание.
            let others = wanted.iter().filter(|known| known.id != model.id);
            let (mut whole_done, mut whole_total) = (done, total);
            for other in others {
                whole_done += other.bytes() - self.models.missing(other).min(other.bytes());
                whole_total += other.bytes();
            }
            return NetworkView::Downloading {
                done: whole_done,
                total: whole_total,
            };
        }
        let is_begun = |presence: &Presence| matches!(presence, Presence::Partial { .. });
        NetworkView::Missing {
            bytes: wanted.map(|model| self.models.missing(model)).iter().sum(),
            is_partial: self.presence.iter().any(is_begun),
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
