//! Две нейросети, которые нужны вместе: есть ли они на диске, и скачивание по просьбе. Для человека это одно
//! скачивание. Сама программа ничего не качает.
use crate::{
    engine::models::{ModelDownload, ModelLibrary},
    state::track_tool::NetworkView,
    ui::notices::store_error_text,
};
use model_store::{Catalogue, Model, Presence};
use std::path::PathBuf;

pub(super) struct ModelPair {
    models: Box<dyn ModelLibrary>,
    wanted: [Model; 2],
    /// Что скачивается сейчас: модели идут по одной.
    download: Option<(Model, Box<dyn ModelDownload>)>,
    /// Что лежит на диске. Каждый кадр туда не заглядываем.
    presence: [Presence; 2],
    /// Чем кончилось неудачное скачивание.
    failure: Option<String>,
}

/// Модель из настроек. Нет такой или не выбирали — берётся первая в каталоге.
pub(super) fn chosen<'a>(models: &'a [Model], name: Option<&str>) -> &'a Model {
    let known = name.and_then(|name| models.iter().find(|model| model.id == name));
    known.unwrap_or(&models[0])
}

impl ModelPair {
    pub(super) fn new(models: Box<dyn ModelLibrary>, wanted: [Model; 2]) -> Self {
        let mut pair = Self {
            models,
            wanted,
            download: None,
            presence: [Presence::Absent; 2],
            failure: None,
        };
        pair.look_at_disk();
        pair
    }

    pub(super) fn catalogue(&self) -> &Catalogue {
        self.models.catalogue()
    }

    /// Дальше нужны другие модели. Скачивание прежних останавливается, скачанное остаётся на диске.
    pub(super) fn choose(&mut self, wanted: [Model; 2]) {
        if self.wanted != wanted {
            self.wanted = wanted;
            self.failure = None;
            self.stop_fetching();
        }
    }

    pub(super) fn look_at_disk(&mut self) {
        self.presence = [0, 1].map(|index| self.models.presence(&self.wanted[index]));
    }

    pub(super) fn is_whole(&self) -> bool {
        self.presence.iter().all(|known| *known == Presence::Ready)
    }

    /// Папка модели, какая бы она ни была: и та, которую ещё не скачали.
    pub(super) fn place(&self, index: usize) -> PathBuf {
        self.models.folder(&self.wanted[index])
    }

    /// Папка модели, если модель на диске.
    pub(super) fn folder(&self, index: usize) -> Option<PathBuf> {
        (self.presence[index] == Presence::Ready).then(|| self.place(index))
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
        let missing = self.wanted.iter().zip(self.presence);
        let mut missing = missing.filter(|(_, presence)| *presence != Presence::Ready);
        let Some(model) = missing.next().map(|(model, _)| model.clone()) else {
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

    /// Раз в кадр: забирает скачанное. Отвечает, прибавилась ли модель.
    pub(super) fn follow_download(&mut self) -> bool {
        let outcome = self.download.as_ref();
        let Some((id, outcome)) =
            outcome.and_then(|(model, download)| Some((model.id.clone(), download.poll()?)))
        else {
            return false;
        };
        self.stop_fetching();
        if let Err(error) = outcome {
            eprintln!("Модель {id} не скачана: {error}");
            self.failure = Some(store_error_text(&error));
            return false;
        }
        let mut wanted = self.wanted.iter().zip(self.presence);
        let is_here = wanted.any(|(model, presence)| model.id == id && presence == Presence::Ready);
        // Скачанного вдруг нет на диске: второй раз подряд за то же не берёмся.
        if is_here {
            self.fetch_next();
        }
        is_here
    }

    pub(super) fn view(&self) -> NetworkView {
        if self.is_whole() {
            return NetworkView::Settled;
        }
        if let Some((model, download)) = &self.download {
            let (mut done, mut total) = download.progress();
            for other in self.wanted.iter().filter(|known| known.id != model.id) {
                done += other.bytes() - self.models.missing(other).min(other.bytes());
                total += other.bytes();
            }
            return NetworkView::Downloading { done, total };
        }
        let is_begun = |presence: &Presence| matches!(presence, Presence::Partial { .. });
        let bytes = self.wanted.iter().map(|model| self.models.missing(model));
        NetworkView::Missing {
            bytes: bytes.sum(),
            is_partial: self.presence.iter().any(is_begun),
            failure: self.failure.clone(),
        }
    }
}
