//! Модели нейросетей глазами приложения: какие бывают, какие уже скачаны.
use model_store::{Catalogue, Download, Model, Presence, Store, StoreError};
use std::{path::PathBuf, sync::Arc};

const MODELS_FOLDER: &str = "models";

/// Каталог один на программу: его смотрят и окно, и потоки работ.
pub trait ModelLibrary: Send + Sync {
    /// Все модели по назначению. Моделей речи, слежения, поверхностей и края не меньше одной,
    /// первая предлагается сразу.
    fn catalogue(&self) -> &Catalogue;
    fn presence(&self, model: &Model) -> Presence;
    /// Папка с файлами модели.
    fn folder(&self, model: &Model) -> PathBuf;
    /// Начинает или продолжает скачивание. `on_change` зовут с чужого потока, когда прибавилось скачанного или всё кончилось.
    /// Брошенный ответ его останавливает, а скачанное остаётся на диске.
    fn download(
        &self,
        model: &Model,
        on_change: OnChange,
    ) -> Result<Box<dyn ModelDownload>, StoreError>;

    /// Сколько байт модели ещё не скачано.
    fn missing(&self, model: &Model) -> u64 {
        match self.presence(model) {
            Presence::Ready => 0,
            // Все байты на месте, но сумма ещё не сверена: модель пока не готова.
            Presence::Partial { bytes } => model.bytes().saturating_sub(bytes).max(1),
            Presence::Absent => model.bytes(),
        }
    }
}

/// Кого будить, когда у скачивания есть новости.
pub type OnChange = Box<dyn Fn() + Send>;

pub trait ModelDownload {
    /// Сколько байт модели уже есть.
    fn done_bytes(&self) -> u64;
    /// Чем кончилось; ответ отдаётся один раз.
    fn poll(&self) -> Option<Result<(), StoreError>>;
}

impl ModelDownload for Download {
    fn done_bytes(&self) -> u64 {
        self.progress().0
    }

    fn poll(&self) -> Option<Result<(), StoreError>> {
        Some(self.poll()?.map(|_| ()))
    }
}

/// Модели в папке программы. Копия смотрит в ту же папку.
#[derive(Clone)]
pub struct StoredModels {
    catalogue: Arc<Catalogue>,
    store: Arc<Store>,
}

impl StoredModels {
    /// `data_folder` — папка программы.
    pub fn new(data_folder: PathBuf) -> anyhow::Result<Self> {
        let catalogue = Catalogue::built_in()?;
        anyhow::ensure!(!catalogue.speech.is_empty(), "в каталоге нет моделей речи");
        anyhow::ensure!(
            !catalogue.tracking.is_empty(),
            "в каталоге нет моделей слежения"
        );
        anyhow::ensure!(
            !catalogue.surfaces.is_empty(),
            "в каталоге нет моделей поверхностей"
        );
        anyhow::ensure!(
            !catalogue.matting.is_empty(),
            "в каталоге нет моделей мягкого края"
        );
        Ok(Self {
            catalogue: Arc::new(catalogue),
            store: Arc::new(Store::new(data_folder.join(MODELS_FOLDER))),
        })
    }
}

impl ModelLibrary for StoredModels {
    fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    fn presence(&self, model: &Model) -> Presence {
        self.store.presence(model)
    }

    fn folder(&self, model: &Model) -> PathBuf {
        self.store.folder(model)
    }

    fn download(
        &self,
        model: &Model,
        on_change: OnChange,
    ) -> Result<Box<dyn ModelDownload>, StoreError> {
        Ok(Box::new(self.store.download(model, on_change)?))
    }
}

/// Модели для проверок: ничего не скачивают, ход работы задаёт тест. Копия указывает на то же самое: одна у приложения, другая у
/// теста.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Condvar, Mutex, MutexGuard},
        time::Duration,
    };

    /// Дольше этого скачивания не ждут: проверка обязана упасть, а не зависнуть.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[derive(Default)]
    struct World {
        presence: HashMap<String, Presence>,
        /// Идущие скачивания.
        underway: HashMap<String, Underway>,
        /// Их бросили, а поток ещё не ушёл: папка занята.
        leaving: HashMap<String, Underway>,
        /// Брошенное уходит только с разрешения проверки.
        is_slow_to_leave: bool,
        /// За какими моделями уже ходили, по порядку.
        started: Vec<String>,
        /// Сколько раз заглядывали на диск.
        looks: u64,
    }

    struct Underway {
        done: u64,
        outcome: Option<Result<(), StoreError>>,
        on_change: OnChange,
    }

    #[derive(Clone)]
    pub struct FakeModels {
        catalogue: Catalogue,
        world: Arc<(Mutex<World>, Condvar)>,
    }

    impl Default for FakeModels {
        fn default() -> Self {
            Self {
                catalogue: Catalogue::built_in().unwrap(),
                world: Arc::default(),
            }
        }
    }

    impl FakeModels {
        fn world(&self) -> MutexGuard<'_, World> {
            self.world.0.lock().unwrap()
        }

        fn wait(&self, what: &str, ready: impl Fn(&World) -> bool) -> MutexGuard<'_, World> {
            let (world, moved) = &*self.world;
            let waited =
                moved.wait_timeout_while(world.lock().unwrap(), PATIENCE, |own| !ready(own));
            let (world, waited) = waited.unwrap();
            assert!(!waited.timed_out(), "{what}");
            world
        }

        pub fn put(&self, model: &str, presence: Presence) {
            self.world().presence.insert(model.to_owned(), presence);
        }

        /// За какими моделями уже ходили, по порядку.
        pub fn started(&self) -> Vec<String> {
            self.world().started.clone()
        }

        /// Сколько раз заглядывали на диск.
        pub fn looks(&self) -> u64 {
            self.world().looks
        }

        /// Ждёт, пока за этой моделью пойдут.
        pub fn wait_for(&self, model: &str) {
            let is_underway = |world: &World| world.underway.contains_key(model);
            drop(self.wait("за моделью так и не пошли", is_underway));
        }

        /// Ждёт, пока не останется ни одного скачивания.
        pub fn wait_for_quiet(&self) {
            drop(self.wait("скачивание осталось жить", |world| {
                world.underway.is_empty()
            }));
        }

        /// Брошенное скачивание уходит не сразу, как настоящее: оно ждёт ответа сети.
        pub fn leave_slowly(&self) {
            self.world().is_slow_to_leave = true;
        }

        /// Брошенное скачивание этой модели наконец ушло.
        pub fn let_go(&self, model: &str) {
            let is_leaving = |world: &World| world.leaving.contains_key(model);
            let mut world = self.wait("скачивание так и не бросили", is_leaving);
            let gone = world.leaving.remove(model);
            drop(world);
            // Звонаря отпускают вне замка: дальше чужой код.
            drop(gone);
        }

        /// Этой модели скачано столько байт.
        pub fn bring(&self, model: &str, done: u64) {
            self.change(model, |own| own.done = done);
        }

        /// Скачивание этой модели кончилось. Удачное ещё и кладёт её на диск.
        pub fn finish(&self, model: &str, outcome: Result<(), StoreError>) {
            self.wait_for(model);
            if outcome.is_ok() {
                self.put(model, Presence::Ready);
            }
            self.change(model, |own| own.outcome = Some(outcome));
        }

        fn change(&self, model: &str, how: impl FnOnce(&mut Underway)) {
            let is_underway = |world: &World| world.underway.contains_key(model);
            let mut world = self.wait("за моделью так и не пошли", is_underway);
            let own = world.underway.get_mut(model).unwrap();
            how(own);
            (own.on_change)();
        }
    }

    struct FakeDownload {
        model: String,
        models: FakeModels,
    }

    impl ModelDownload for FakeDownload {
        fn done_bytes(&self) -> u64 {
            self.models.world().underway[&self.model].done
        }

        fn poll(&self) -> Option<Result<(), StoreError>> {
            let mut world = self.models.world();
            world.underway.get_mut(&self.model).unwrap().outcome.take()
        }
    }

    impl Drop for FakeDownload {
        fn drop(&mut self) {
            let gone = {
                let mut world = self.models.world();
                let mut gone = world.underway.remove(&self.model);
                if world.is_slow_to_leave
                    && let Some(own) = gone.take()
                {
                    world.leaving.insert(self.model.clone(), own);
                }
                gone
            };
            // Звонаря отпускают вне замка: дальше чужой код.
            drop(gone);
            self.models.world.1.notify_all();
        }
    }

    impl ModelLibrary for FakeModels {
        fn catalogue(&self) -> &Catalogue {
            &self.catalogue
        }

        fn presence(&self, model: &Model) -> Presence {
            let mut world = self.world();
            world.looks += 1;
            let known = world.presence.get(&model.id).copied();
            known.unwrap_or(Presence::Absent)
        }

        fn folder(&self, model: &Model) -> PathBuf {
            PathBuf::from("/nonexistent/models").join(&model.id)
        }

        fn download(
            &self,
            model: &Model,
            on_change: OnChange,
        ) -> Result<Box<dyn ModelDownload>, StoreError> {
            let mut world = self.world();
            // Настоящая полка ответила бы так же: одну папку пишет кто-то один.
            if world.underway.contains_key(&model.id) || world.leaving.contains_key(&model.id) {
                return Err(StoreError::Busy);
            }
            let underway = Underway {
                done: 0,
                outcome: None,
                on_change,
            };
            world.underway.insert(model.id.clone(), underway);
            world.started.push(model.id.clone());
            self.world.1.notify_all();
            Ok(Box::new(FakeDownload {
                model: model.id.clone(),
                models: self.clone(),
            }))
        }
    }
}
