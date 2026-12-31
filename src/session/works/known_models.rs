//! Что известно о моделях нейросетей: какие скачаны, какие начаты, сколько осталось.
//!
//! На диск за этим ходит один поток да сами скачивания, а все остальные спрашивают память ([`KnownModels`]). Поэтому окно, которое показывает
//! это каждый кадр, не замирает вместе с диском. Файлы могли удалить или положить мимо программы, и заметят это, когда попросят посмотреть
//! ещё раз: [`KnownModels::ask_to_look`].
use crate::engine::models::{ModelDownload, ModelLibrary, OnChange, missing};
use kernel::Waker;
use model_store::{Catalogue, Model, Presence, StoreError};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::Builder,
    time::Duration,
};

/// Сколько ждать первого взгляда на диск. Не настройка: обычно это мгновение, а диск, который не отвечает, не должен держать запуск.
const FIRST_LOOK: Duration = Duration::from_secs(2);

/// Память о моделях. На диск отсюда не попасть. Копия — та же самая память.
#[derive(Clone)]
pub struct KnownModels(Arc<Memory>);

struct Memory {
    catalogue: Catalogue,
    folders: HashMap<String, PathBuf>,
    seen: Mutex<Seen>,
    moved: Condvar,
    /// Кого будить, когда узнали новое.
    told: OnceLock<Waker>,
}

/// Что о модели известно на один миг.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelState {
    pub presence: Presence,
    /// Сколько байт ещё скачать.
    pub missing: u64,
}

#[derive(Default)]
struct Seen {
    /// Что о модели знают и который по счёту взгляд это сказал.
    presence: HashMap<String, (u64, Presence)>,
    /// Сколько взглядов на диск начали.
    looks: u64,
    /// Растёт с каждой переменой.
    version: u64,
    /// Сколько раз просили посмотреть и сколько раз посмотрели.
    asked: u64,
    looked: u64,
}

impl KnownModels {
    fn new(library: &dyn ModelLibrary) -> Self {
        let catalogue = library.catalogue().clone();
        let folders = catalogue.all();
        let folders = folders.map(|(_, model)| (model.id.clone(), library.folder(model)));
        Self(Arc::new(Memory {
            folders: folders.collect(),
            catalogue,
            seen: Mutex::default(),
            moved: Condvar::new(),
            told: OnceLock::new(),
        }))
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Все модели по назначению.
    pub fn catalogue(&self) -> &Catalogue {
        &self.0.catalogue
    }

    /// Скачана ли модель и сколько осталось. Спрашивают разом: между двумя вопросами память могла и обновиться, и у готовой модели нашёлся бы остаток.
    pub fn state(&self, model: &Model) -> ModelState {
        let known = self.seen().presence.get(&model.id).copied();
        let presence = known.map_or(Presence::Absent, |(_, presence)| presence);
        ModelState {
            presence,
            missing: missing(model, presence),
        }
    }

    pub fn presence(&self, model: &Model) -> Presence {
        self.state(model).presence
    }

    /// Сколько байт модели ещё не скачано.
    pub fn missing(&self, model: &Model) -> u64 {
        self.state(model).missing
    }

    /// Папка модели, какая бы она ни была: и та, которую ещё не скачали.
    pub fn folder(&self, model: &Model) -> PathBuf {
        self.0.folders.get(&model.id).cloned().unwrap_or_default()
    }

    /// Номер того, что известно. Другой — пора перечитать.
    pub fn version(&self) -> u64 {
        self.seen().version
    }

    /// Просит посмотреть на диск ещё раз и не ждёт ответа.
    pub fn ask_to_look(&self) {
        self.seen().asked += 1;
        self.0.moved.notify_all();
    }

    /// Посмотрели столько раз, сколько просили: на диск за этим сейчас не ходит никто.
    #[cfg(test)]
    pub(super) fn is_looked_through(&self) -> bool {
        let seen = self.seen();
        seen.asked == seen.looked
    }

    /// Кому рассказывать о переменах. Окно у программы одно.
    pub fn tells(&self, window: Waker) {
        let is_first = self.0.told.set(window).is_ok();
        debug_assert!(is_first, "окно у программы одно");
    }

    /// Взгляд на диск начался. Кто начал позже, тот и знает свежее, когда бы ни закончил: медленный взгляд на всё не затрёт того, что увидели, пока он
    /// шёл.
    fn begin_look(&self) -> u64 {
        let mut seen = self.seen();
        seen.looks += 1;
        seen.looks
    }

    fn learn(&self, look: u64, news: impl IntoIterator<Item = (String, Presence)>) {
        let is_new = {
            let mut seen = self.seen();
            let mut is_new = false;
            for (model, presence) in news {
                let known = seen.presence.get(&model).copied();
                if known.is_none_or(|(known, _)| known < look) {
                    is_new |= known.map(|(_, presence)| presence) != Some(presence);
                    seen.presence.insert(model, (look, presence));
                }
            }
            seen.version += u64::from(is_new);
            is_new
        };
        if let Some(window) = self.0.told.get().filter(|_| is_new) {
            window.wake();
        }
    }
}

/// Полка моделей глазами службы: и диск, и память о нём. Что узнала служба, узнали все.
#[derive(Clone)]
pub struct ModelShelf {
    library: Arc<dyn ModelLibrary>,
    known: KnownModels,
}

impl ModelShelf {
    pub fn new(library: Arc<dyn ModelLibrary>) -> Self {
        Self {
            known: KnownModels::new(&*library),
            library,
        }
    }

    pub const fn known(&self) -> &KnownModels {
        &self.known
    }

    /// Идёт на диск за одной моделью.
    pub fn look_at(&self, model: &Model) -> Presence {
        let look = self.known.begin_look();
        let presence = self.library.presence(model);
        self.known.learn(look, [(model.id.clone(), presence)]);
        presence
    }

    /// Идёт на диск за всеми.
    pub fn look_at_all(&self) {
        let look = self.known.begin_look();
        let all = self.known.catalogue().all();
        let all = all.map(|(_, model)| (model.id.clone(), self.library.presence(model)));
        let all: Vec<_> = all.collect();
        self.known.learn(look, all);
    }

    pub fn download(
        &self,
        model: &Model,
        on_change: OnChange,
    ) -> Result<Box<dyn ModelDownload>, StoreError> {
        self.library.download(model, on_change)
    }
}

/// Поток, который смотрит на диск, когда просят. Зависнет вместе с диском — остальные останутся при том, что знали.
///
/// Конец у каждого потока свой: память о моделях переживает того, кто её пополнял.
pub(super) struct Lookout {
    known: KnownModels,
    is_over: Arc<AtomicBool>,
}

impl Lookout {
    /// Встаёт и смотрит в первый раз. Обычно к возвращению отсюда всё уже известно.
    pub fn start(shelf: &ModelShelf) -> Self {
        let own = Self {
            known: shelf.known.clone(),
            is_over: Arc::default(),
        };
        own.known.ask_to_look();
        let (shelf, is_over) = (shelf.clone(), Arc::clone(&own.is_over));
        let thread = Builder::new().name("works-models".to_owned());
        if let Err(error) = thread.spawn(move || watch(&shelf, &is_over)) {
            eprintln!("Узнать, какие модели скачаны, некому: {error}");
            return own;
        }
        let seen = own.known.seen();
        let moved = &own.known.0.moved;
        let waited = moved.wait_timeout_while(seen, FIRST_LOOK, |seen| seen.looked == 0);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
        own
    }
}

impl Drop for Lookout {
    /// Ждать его незачем: он мог зависнуть, а терять ему нечего.
    fn drop(&mut self) {
        // Под замком памяти: иначе поток успел бы заснуть между своей проверкой и звонком.
        let seen = self.known.seen();
        self.is_over.store(true, Ordering::Relaxed);
        drop(seen);
        self.known.0.moved.notify_all();
    }
}

fn watch(shelf: &ModelShelf, is_over: &AtomicBool) {
    let known = &shelf.known;
    loop {
        let asked = {
            let seen = known.seen();
            let is_idle =
                |seen: &mut Seen| seen.asked == seen.looked && !is_over.load(Ordering::Relaxed);
            let seen = known.0.moved.wait_while(seen, is_idle);
            let seen = seen.unwrap_or_else(PoisonError::into_inner);
            if is_over.load(Ordering::Relaxed) {
                return;
            }
            seen.asked
        };
        shelf.look_at_all();
        known.seen().looked = asked;
        known.0.moved.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::models::fake::FakeModels;

    /// Медленный взгляд на всё начался раньше, чем модель встала на место, а кончился позже. Старое он поверх свежего не пишет.
    #[test]
    fn a_slow_look_does_not_bring_back_the_past() {
        let shelf = ModelShelf::new(Arc::new(FakeModels::default()));
        let known = shelf.known();
        let model = known.catalogue().tracking[0].clone();
        let slow = known.begin_look();
        let quick = known.begin_look();
        known.learn(quick, [(model.id.clone(), Presence::Ready)]);
        let version = known.version();
        known.learn(slow, [(model.id.clone(), Presence::Absent)]);
        assert_eq!(known.presence(&model), Presence::Ready);
        assert_eq!(known.version(), version);
        let last = known.begin_look();
        known.learn(last, [(model.id.clone(), Presence::Absent)]);
        assert_eq!(known.presence(&model), Presence::Absent);
    }
}
