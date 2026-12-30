//! Нейросети глазами окна: есть ли они на диске и как идёт их скачивание. Качает служба
//! [`models.fetch`](crate::session::works::models), и сама программа её ни о чём не просит.
use super::window_controller::WindowController;
use crate::{
    engine::models::ModelLibrary,
    session::works::{
        Ticket,
        models::{FETCH, FetchInput},
    },
    state::track_tool::NetworkView,
};
use model_store::{Catalogue, Model, Presence};
use protocol::JobState;
use std::{path::PathBuf, sync::Arc};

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
            JobState::Running { progress } => progress.unwrap_or_default(),
            _ => 0.0,
        };
        Fetched::Underway {
            done: (f64::from(share) * self.bytes as f64) as u64,
            total: self.bytes,
        }
    }

    /// Скачанное остаётся на диске, и в другой раз продолжат с того же места.
    pub(super) fn stop(&self, window: &WindowController) {
        window.stop_work(&self.work);
    }
}

/// Две нейросети, которые нужны вместе.
pub(super) struct NeededModels {
    models: Arc<dyn ModelLibrary>,
    wanted: [Model; 2],
    fetching: Option<Fetching>,
    /// Что лежит на диске. Каждый кадр туда не заглядываем.
    presence: [Presence; 2],
    /// Сколько байт обеих ещё не скачано.
    missing: u64,
    /// Чем кончилось неудачное скачивание.
    failure: Option<String>,
}

impl NeededModels {
    pub(super) fn new(models: Arc<dyn ModelLibrary>, wanted: [Model; 2]) -> Self {
        let mut needed = Self {
            models,
            wanted,
            fetching: None,
            presence: [Presence::Absent; 2],
            missing: 0,
            failure: None,
        };
        needed.look_at_disk();
        needed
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

    pub(super) fn look_at_disk(&mut self) {
        self.presence = [0, 1].map(|index| self.models.presence(&self.wanted[index]));
        let missing = self.wanted.iter().map(|model| self.models.missing(model));
        self.missing = missing.sum();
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

    pub(super) fn fetch(&mut self, window: &WindowController) {
        self.failure = None;
        self.look_at_disk();
        if self.fetching.is_some() || self.is_whole() {
            return;
        }
        self.fetching = Some(Fetching::begin(&self.wanted.each_ref(), window));
    }

    pub(super) fn stop_fetching(&mut self, window: &WindowController) {
        if let Some(fetching) = self.fetching.take() {
            fetching.stop(window);
        }
        self.look_at_disk();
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
        let is_begun = |presence: &Presence| matches!(presence, Presence::Partial { .. });
        NetworkView::Missing {
            bytes: self.missing,
            is_partial: self.presence.iter().any(is_begun),
            failure: self.failure.clone(),
        }
    }
}
