//! Что помнят о физике, сохранённой файлом: ни диска, ни видеокарты здесь нет. Копия — о том же самом.
use crate::engine::{
    ahead::KnownKept,
    solids::{KeepPlace, folder_beside},
};
use media_engine::playback::Wake;
use protocol::Refusal;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

#[derive(Clone, Default)]
pub struct KnownPhysics {
    /// Что лежит от монтажа на экране.
    pub kept: KnownKept,
    own: Arc<Own>,
}

#[derive(Default)]
struct Own {
    now: Mutex<Now>,
    /// Кого будить, когда проект переехал.
    keeper: OnceLock<Wake>,
}

#[derive(Default)]
struct Now {
    /// Что пишут прямо сейчас и какая доля готова.
    working: Option<(KeepPlace, f32)>,
    /// Почему не вышло последнее, о чём просили.
    problem: Option<Refusal>,
    trips: Vec<Trip>,
    /// Сколько было переездов.
    counted: u64,
}

/// Проект сохранили под другим именем, и его физика осталась у прежнего.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    /// Который это переезд по счёту: туда и обратно ездят не один раз.
    pub number: u64,
    pub from: PathBuf,
    pub to: PathBuf,
}

/// Пока оно живо, окно показывает, что пишут.
pub(super) struct Working<'a>(&'a KnownPhysics);

impl KnownPhysics {
    fn now(&self) -> MutexGuard<'_, Now> {
        // Здесь только готовые значения: упавший хозяин их не портит.
        self.own.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кого будить, когда узнали новое.
    pub fn calls(&self, wake: Wake) {
        // Служба, которая возит файлы, у программы одна.
        let _ = self.own.keeper.set(wake);
    }

    pub fn working(&self) -> Option<(KeepPlace, f32)> {
        self.now().working
    }

    pub fn problem(&self) -> Option<Refusal> {
        self.now().problem.clone()
    }

    pub(super) fn begins(&self, place: KeepPlace) -> Working<'_> {
        let mut now = self.now();
        now.problem = None;
        now.working = Some((place, 0.0));
        Working(self)
    }

    /// Чем кончилось то, о чём просили.
    pub(super) fn ended<T>(&self, outcome: &Result<T, Refusal>) {
        self.now().problem = outcome.as_ref().err().cloned();
    }

    /// Открыли другой проект: прежняя беда не о нём.
    pub fn forget_problem(&self) {
        self.now().problem = None;
    }

    /// Проект теперь живёт в файле `to`, а жил в `from`. Диска здесь нет: зовёт это тот, кто проект сохранил.
    pub fn has_moved(&self, from: &Path, to: &Path) {
        let [from, to] = [from, to].map(folder_beside);
        if from == to {
            return;
        }
        {
            let mut now = self.now();
            now.counted += 1;
            let number = now.counted;
            now.trips.push(Trip { number, from, to });
        }
        if let Some(wake) = self.own.keeper.get() {
            wake();
        }
    }

    /// Переезды, которых ещё не было, по порядку: второй бывает из того места, куда первый ещё не привёз.
    pub fn trips(&self) -> Vec<Trip> {
        self.now().trips.clone()
    }

    pub(super) fn has_arrived(&self, trip: &Trip) {
        self.now().trips.retain(|own| own != trip);
    }
}

impl Working<'_> {
    pub fn did(&self, share: f32) {
        if let Some((_, known)) = &mut self.0.now().working {
            *known = share;
        }
    }
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.now().working = None;
    }
}
