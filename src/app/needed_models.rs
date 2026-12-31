//! Нейросети глазами окна: скачаны ли они и как идёт их скачивание. Качает служба
//! [`models.fetch`](crate::session::services::models), и сама программа её ни о чём не просит. На диск окно не ходит: что там лежит, оно спрашивает у
//! памяти службы ([`KnownModels`]).
use super::window_controller::WindowController;
use crate::{
    session::{
        services::models::{FETCH, FetchInput},
        works::{KnownModels, Ticket},
    },
    state::track_tool::NetworkView,
};
use model_store::{Catalogue, Model, Presence};
use protocol::JobState;
use std::path::PathBuf;

/// Модель из настроек. Нет такой или не выбирали — берётся первая в каталоге.
pub(super) fn chosen<'a>(models: &'a [Model], name: Option<&str>) -> &'a Model {
    let known = name.and_then(|name| models.iter().find(|model| model.id == name));
    known.unwrap_or(&models[0])
}

/// Скачивание, которое заказали из окна. Моделей в нём бывает несколько, а для человека оно одно.
#[derive(Debug)]
pub(super) struct Fetching {
    work: Ticket,
    /// Сколько всё это весит.
    bytes: u64,
}

pub(super) enum Fetched {
    Underway {
        done: u64,
        total: u64,
    },
    Here,
    /// Остановили: отсюда или из списка работ.
    Stopped,
    Failed(String),
}

impl Fetching {
    pub(super) fn begin(models: &[&Model], window: &WindowController) -> Self {
        let input = FetchInput::of(models.iter().copied());
        Self {
            work: window.order(FETCH, &input),
            bytes: models.iter().map(|model| model.bytes()).sum(),
        }
    }

    pub(super) fn look(&self, window: &WindowController) -> Fetched {
        let share = match window.work_state(&self.work) {
            JobState::Done { .. } => return Fetched::Here,
            JobState::Failed { refusal } => return Fetched::Failed(window.refusal_text(&refusal)),
            JobState::Cancelled | JobState::Outdated => return Fetched::Stopped,
            JobState::Running { progress } | JobState::Publishing { progress } => {
                progress.unwrap_or_default()
            }
            _ => 0.0,
        };
        Fetched::Underway {
            done: (f64::from(share) * self.bytes as f64) as u64,
            total: self.bytes,
        }
    }

    /// Само скачивание: просьбу, которой нужны эти модели, ставят за ним.
    pub(super) const fn work(&self) -> &Ticket {
        &self.work
    }

    /// Скачанное остаётся на диске, и в другой раз продолжат с того же места.
    pub(super) fn stop(&self, window: &WindowController) {
        window.stop_work(&self.work);
    }
}

/// Две нейросети, которые нужны вместе.
pub(super) struct NeededModels {
    models: KnownModels,
    wanted: [Model; 2],
    fetching: Option<Fetching>,
    /// Чем кончилось неудачное скачивание.
    failure: Option<String>,
}

impl NeededModels {
    pub(super) const fn new(models: KnownModels, wanted: [Model; 2]) -> Self {
        Self {
            models,
            wanted,
            fetching: None,
            failure: None,
        }
    }

    pub(super) fn catalogue(&self) -> &Catalogue {
        self.models.catalogue()
    }

    /// Дальше нужны другие модели. Скачивание прежних останавливается, скачанное остаётся на диске.
    pub(super) fn choose(&mut self, wanted: [Model; 2], window: &WindowController) {
        if self.wanted != wanted {
            self.wanted = wanted;
            self.failure = None;
            self.stop_fetching(window);
        }
    }

    /// Файлы могли удалить или положить мимо программы. Узнаем об этом в одном из следующих кадров.
    pub(super) fn ask_to_look(&self) {
        self.models.ask_to_look();
    }

    pub(super) fn is_whole(&self) -> bool {
        let mut wanted = self.wanted.iter();
        wanted.all(|model| self.models.presence(model) == Presence::Ready)
    }

    /// Папка модели, какая бы она ни была: и та, которую ещё не скачали.
    pub(super) fn place(&self, index: usize) -> PathBuf {
        self.models.folder(&self.wanted[index])
    }

    /// Папка модели, если модель на диске.
    pub(super) fn folder(&self, index: usize) -> Option<PathBuf> {
        let is_here = self.models.presence(&self.wanted[index]) == Presence::Ready;
        is_here.then(|| self.place(index))
    }

    pub(super) fn fetch(&mut self, window: &WindowController) {
        self.failure = None;
        if self.fetching.is_some() || self.is_whole() {
            return;
        }
        self.fetching = Some(Fetching::begin(&self.wanted.each_ref(), window));
    }

    pub(super) fn stop_fetching(&mut self, window: &WindowController) {
        if let Some(fetching) = self.fetching.take() {
            fetching.stop(window);
        }
    }

    /// Раз в кадр: что показать человеку. Кончилось ли скачивание, видно тоже здесь.
    pub(super) fn follow(&mut self, window: &WindowController) -> NetworkView {
        match self.fetching.as_ref().map(|own| own.look(window)) {
            Some(Fetched::Underway { done, total }) => {
                return NetworkView::Downloading { done, total };
            }
            Some(Fetched::Failed(why)) => {
                self.failure = Some(why);
                self.fetching = None;
            }
            Some(Fetched::Here | Fetched::Stopped) => self.fetching = None,
            None => {}
        }
        if self.is_whole() {
            return NetworkView::Settled;
        }
        let is_begun = |model: &Model| {
            let known = self.models.presence(model);
            matches!(known, Presence::Partial { .. })
        };
        let missing = self.wanted.iter().map(|model| self.models.missing(model));
        NetworkView::Missing {
            bytes: missing.sum(),
            is_partial: self.wanted.iter().any(is_begun),
            failure: self.failure.clone(),
        }
    }
}
