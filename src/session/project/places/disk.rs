//! Чем проверки распоряжаются под копиями: диск ломают, заставляют ждать и убивают вместе с программой, сроки выбирают сами, а оставшееся смотрят так, как
//! посмотрел бы следующий запуск.
use super::{
    super::copies::{KeptCopy, NotKept, Work},
    Lifetime, Lost, SafePlaces, Search,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// Что на диске вот-вот появится.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Note,
    Copy,
}

/// Диск под копиями: `act` зовут перед каждым шагом.
#[derive(Clone, Default)]
pub struct DiskUnderCopies(Option<Arc<ActOnDisk>>);

type ActOnDisk = dyn Fn(Step, &Path) -> io::Result<()> + Send + Sync;

impl DiskUnderCopies {
    pub(super) fn comes_to(&self, step: Step, copy: &Path) -> io::Result<()> {
        self.0.as_ref().map_or(Ok(()), |act| act(step, copy))
    }
}

impl std::fmt::Debug for DiskUnderCopies {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("DiskUnderCopies")
    }
}

/// Сколько ждать каждого места, что бы ни просили.
#[derive(Clone)]
pub(super) struct WaitsAtMost(Arc<dyn Fn() -> Duration + Send + Sync>);

impl WaitsAtMost {
    pub fn now(&self) -> Duration {
        (self.0)()
    }
}

impl Default for WaitsAtMost {
    fn default() -> Self {
        Self(Arc::new(|| Duration::MAX))
    }
}

impl std::fmt::Debug for WaitsAtMost {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "WaitsAtMost({:?})", self.now())
    }
}

/// Сколько копий ещё пишут, в том числе те, которых уже не ждут.
#[derive(Debug, Clone, Default)]
pub(super) struct Unfinished(Arc<AtomicUsize>);

impl Unfinished {
    pub fn begin(&self) -> Counted {
        self.0.fetch_add(1, Ordering::AcqRel);
        Counted(self.0.clone())
    }
}

/// Дело, которое считают, пока его не бросили.
pub(super) struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl SafePlaces {
    /// Временная папка самих проверок бывает и на диске, и в памяти: здесь об этом говорят прямо.
    pub fn that_live(mut self, lifetime: Lifetime) -> Self {
        self.is_in_memory = match lifetime {
            Lifetime::Lasting => |_| false,
            Lifetime::UntilRestart => |_| true,
        };
        self
    }

    /// То же, а о временной папке отвечает `ask`: проверка сама решает, когда диск ответит.
    pub fn that_answer(mut self, ask: fn(&Path) -> bool) -> Self {
        self.is_in_memory = ask;
        self
    }

    /// То же, а под копиями диск, которым распоряжается проверка: `act` зовут перед каждым шагом. Ждут его не дольше `patience`.
    pub fn on_disk(
        mut self,
        patience: impl Fn() -> Duration + Send + Sync + 'static,
        act: impl Fn(Step, &Path) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.disk = DiskUnderCopies(Some(Arc::new(act)));
        self.waits_at_most = WaitsAtMost(Arc::new(patience));
        self
    }

    /// Личная папка и ничего больше.
    pub fn within(own: &Path) -> Self {
        Self::of(Some(own.to_owned()), [])
    }

    /// Надёжная копия без спешки: проверкам торопиться некуда.
    pub fn keep_calmly(&self, work: Work) -> Result<KeptCopy, NotKept> {
        let patience = || Duration::from_secs(30);
        self.keep_alone(&Arc::new(work), Lifetime::Lasting, &patience)
    }

    /// То же, что [`Self::keep`], а опоздавшая копия никого не волнует.
    pub fn keep_alone(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        let nobody: Arc<dyn Fn(KeptCopy) + Send + Sync> = Arc::new(|_| ());
        self.keep(work, wanted, patience, &nobody)
    }

    /// Копии, которые предложил бы следующий запуск, сколько бы ни пришлось ждать диска.
    pub fn untold(&self, projects: &[PathBuf]) -> Vec<PathBuf> {
        let next = Self {
            offers_open: true,
            ..self.clone()
        };
        next.untold_now(projects)
    }

    /// То же, а окна, которые живы сейчас, живы и дальше: что они держат, не предлагают.
    pub fn untold_now(&self, projects: &[PathBuf]) -> Vec<PathBuf> {
        let patient = self.clone().searched_for(Duration::from_secs(60));
        let found = Search::begin(&patient, projects, || ()).in_time();
        let found = found.copies.into_iter();
        found.map(|found| found.copy.path).collect()
    }

    /// Когда ищут оставшееся, и мест, и файлов ждут столько: занятой машине обычного срока мало.
    pub fn searched_for(mut self, patience: Duration) -> Self {
        self.files_answer_within = patience;
        self.places_answer_within = patience;
        self
    }

    /// Ждёт, пока допишут и те копии, которых ждать уже перестали.
    pub fn wait_for_late_copies(&self) {
        let is_busy = || self.unfinished.0.load(Ordering::Acquire) > 0;
        let began = Instant::now();
        while is_busy() {
            assert!(began.elapsed() < Duration::from_secs(60), "копии всё пишут");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Записки о пропавшей работе.
    pub fn lost(&self) -> Vec<(PathBuf, Lost)> {
        let patient = self.clone().searched_for(Duration::from_secs(60));
        Search::begin(&patient, &[], || ()).in_time().lost
    }
}
