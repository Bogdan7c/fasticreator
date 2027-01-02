//! Модели нейросетей на диске: какие бывают, какие уже скачаны и как скачать остальные.
use model_store::{Catalogue, Download, Fetched, Model, Presence, Store, StoreError};
use std::{path::PathBuf, sync::Arc};

const MODELS_FOLDER: &str = "models";

/// Полка моделей. Каждый вопрос к ней — поход на диск, поэтому держит её тот, у кого для этого есть свой поток: служба моделей. Остальные помнят, что
/// она рассказала.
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
}

/// Модель, которую выбрал человек. Не выбирал или такой в каталоге больше нет — первая.
pub fn chosen<'a>(models: &'a [Model], name: Option<&str>) -> &'a Model {
    let known = name.and_then(|name| models.iter().find(|model| model.id == name));
    known.unwrap_or(&models[0])
}

/// Сколько байт модели ещё не скачано, если на диске лежит вот столько.
pub fn missing(model: &Model, presence: Presence) -> u64 {
    match presence {
        Presence::Ready => 0,
        // Все байты на месте, но имени у модели ещё нет: пока она не готова.
        Presence::Partial { bytes } => model.bytes().saturating_sub(bytes).max(1),
        Presence::Absent => model.bytes(),
    }
}

/// Кого будить, когда у скачивания есть новости.
pub type OnChange = Box<dyn Fn() + Send>;

pub trait ModelDownload {
    /// Сколько байт модели уже есть.
    fn done_bytes(&self) -> u64;
    /// Ждёт ли оно сейчас сеть. Срок у такого ожидания свой, и кончится оно само; замолчать навсегда умеет только диск.
    fn awaits_network(&self) -> bool;
    /// Чем кончилось; ответ отдаётся один раз.
    fn poll(&self) -> Option<Result<Box<dyn FetchedModel>, StoreError>>;
}

/// Скачанная и сверенная модель, которой осталось встать на место. Брошенная остаётся недокачанной: в другой раз её только сверят.
pub trait FetchedModel: Send {
    fn publish(self: Box<Self>) -> Result<(), StoreError>;
}

impl FetchedModel for Fetched {
    fn publish(self: Box<Self>) -> Result<(), StoreError> {
        Self::publish(*self).map(drop)
    }
}

impl ModelDownload for Download {
    fn done_bytes(&self) -> u64 {
        self.progress().0
    }

    fn awaits_network(&self) -> bool {
        Self::awaits_network(self)
    }

    fn poll(&self) -> Option<Result<Box<dyn FetchedModel>, StoreError>> {
        let fetched = self.poll()?;
        Some(fetched.map(|own| Box::new(own) as Box<dyn FetchedModel>))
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
        collections::{HashMap, HashSet},
        sync::{Condvar, Mutex, MutexGuard},
        thread::{self, ThreadId},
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
        /// Скачаны и сверены, но места своего ещё не заняли: папка занята.
        fetched: HashSet<String>,
        /// Скачивание кончается удачей само, едва началось.
        is_prompt: bool,
        /// Кто смотрит, как готовое встаёт на место.
        on_publish: Option<Arc<dyn Fn() + Send + Sync>>,
        /// За какими моделями уже ходили, по порядку.
        started: Vec<String>,
        /// Какие потоки заглядывали на диск.
        looks: Vec<ThreadId>,
        /// Диск не отвечает: кто пошёл за моделью, тот и стоит.
        is_frozen: bool,
    }

    struct Underway {
        done: u64,
        awaits_network: bool,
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

        /// Сколько раз на диск заглядывал этот поток.
        pub fn looks_from_here(&self) -> usize {
            let here = thread::current().id();
            self.world()
                .looks
                .iter()
                .filter(|own| **own == here)
                .count()
        }

        /// Диск перестал отвечать или ожил.
        pub fn freeze(&self, is_frozen: bool) {
            self.world().is_frozen = is_frozen;
            self.world.1.notify_all();
        }

        /// Ждёт, пока кто-нибудь пойдёт на диск после этих походов. Ответ — сколько их стало.
        pub fn wait_for_look(&self, after: usize) -> usize {
            let is_looked = |world: &World| world.looks.len() > after;
            self.wait("на диск так и не пошли", is_looked).looks.len()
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

        /// Дальше всё скачивается сразу.
        pub fn brings_at_once(&self) {
            self.world().is_prompt = true;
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

        /// Ждёт ли скачивание этой модели ответа сервера.
        pub fn asks_network(&self, model: &str, is_asking: bool) {
            self.change(model, |own| own.awaits_network = is_asking);
        }

        /// Скачивание этой модели кончилось. На диске она появится, когда ей дадут место.
        pub fn finish(&self, model: &str, outcome: Result<(), StoreError>) {
            self.change(model, |own| own.outcome = Some(outcome));
        }

        /// Зовут с того потока, который ставит модель на место, прямо перед этим.
        pub fn before_publishing(&self, watch: impl Fn() + Send + Sync + 'static) {
            self.world().on_publish = Some(Arc::new(watch));
        }

        /// Скачана, сверена и ждёт, скажут ли ей встать на место.
        pub fn is_fetched(&self, model: &str) -> bool {
            self.world().fetched.contains(model)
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

        fn awaits_network(&self) -> bool {
            self.models.world().underway[&self.model].awaits_network
        }

        fn poll(&self) -> Option<Result<Box<dyn FetchedModel>, StoreError>> {
            let mut world = self.models.world();
            let outcome = world
                .underway
                .get_mut(&self.model)
                .unwrap()
                .outcome
                .take()?;
            Some(outcome.map(|()| {
                world.fetched.insert(self.model.clone());
                Box::new(FakeFetched {
                    model: self.model.clone(),
                    models: self.models.clone(),
                }) as Box<dyn FetchedModel>
            }))
        }
    }

    struct FakeFetched {
        model: String,
        models: FakeModels,
    }

    impl FetchedModel for FakeFetched {
        fn publish(self: Box<Self>) -> Result<(), StoreError> {
            // Проверка вправе постоять здесь сколько угодно, поэтому вне замка.
            let watch = self.models.world().on_publish.clone();
            if let Some(watch) = watch {
                watch();
            }
            self.models.put(&self.model, Presence::Ready);
            Ok(())
        }
    }

    impl Drop for FakeFetched {
        fn drop(&mut self) {
            self.models.world().fetched.remove(&self.model);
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
            self.world().looks.push(thread::current().id());
            self.world.1.notify_all();
            let world = self.wait("диск так и не ожил", |world| !world.is_frozen);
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
            if world.underway.contains_key(&model.id)
                || world.leaving.contains_key(&model.id)
                || world.fetched.contains(&model.id)
            {
                return Err(StoreError::Busy);
            }
            let underway = Underway {
                awaits_network: false,
                done: 0,
                outcome: world.is_prompt.then_some(Ok(())),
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
