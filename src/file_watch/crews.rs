//! Кто за какими файлами смотрит. Зависший диск держит поток, пока не отзовётся, и зависших не бывает больше горстки. У сетевых папок горстка своя: отвалился сервер — за местными файлами
//! смотрят как прежде.
//!
//! Чей файл, решают дважды. Сразу — по одному имени и таблице подключённых дисков: самого диска это не касается, поэтому просить можно и из кадра окна. А по ссылкам к серверу идёт отдельный
//! поток: за ссылкой ходят на диск, и мёртвый повесил бы того, кто просил.
use super::{Crew, Known, Standing, Stood, Unsettled, mounts::Mounts};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread::Builder,
    time::Duration,
};

/// Наблюдатель.
pub(crate) struct FileWatch(Arc<Crews>);

struct Crews {
    near: Crew,
    /// Эту горстку заводят с первым сетевым файлом: у большинства проектов таких нет. `None` — потоков не дали.
    far: OnceLock<Option<Crew>>,
    ring: Arc<dyn Fn() + Send + Sync>,
    split: Mutex<Split>,
    #[cfg(test)]
    before_look: Mutex<Option<super::BeforeLook>>,
}

/// За чем просили следить и чьи это файлы.
struct Split {
    all: BTreeSet<PathBuf>,
    every: Duration,
    fresh: fn() -> Known,
    /// Сетевые по имени.
    far: BTreeSet<PathBuf>,
    /// Сетевые по ссылкам на пути к ним.
    linked: BTreeSet<PathBuf>,
    /// Сколько местных смотрящих зависало, когда файлы делили: зависший местный файл мог оказаться и сетевым, папку подключают и посреди работы.
    hung: u64,
    /// Файлы стали другими, и по ссылкам их ещё не разбирали.
    is_unsorted: bool,
    /// Разбирает их поток, и второй такой же ни к чему.
    is_sorting: bool,
}

impl Default for Split {
    fn default() -> Self {
        Self {
            all: BTreeSet::new(),
            every: Duration::ZERO,
            fresh: Known::default,
            far: BTreeSet::new(),
            linked: BTreeSet::new(),
            hung: 0,
            is_unsorted: false,
            is_sorting: false,
        }
    }
}

impl FileWatch {
    /// `ring` зовут из чужого потока, когда о каком-нибудь файле есть что сказать.
    pub(crate) fn start(ring: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let ring: Arc<dyn Fn() + Send + Sync> = Arc::new(ring);
        Ok(Self(Arc::new(Crews {
            near: crew(&ring)?,
            far: OnceLock::new(),
            ring,
            split: Mutex::default(),
            #[cfg(test)]
            before_look: Mutex::default(),
        })))
    }

    /// Следит ровно за этими файлами и смотрит на каждый раз в `every`. На новый — сразу. Диска здесь нет: зовут откуда угодно.
    pub(crate) fn keep(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::default);
    }

    /// То же о файлах, которые только что менялись: первому взгляду не верят и на новых. Пока два взгляда подряд не застанут такой файл одинаковым, он стоит как
    /// [`Standing::Gone`].
    pub(crate) fn keep_restless(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::restless);
    }

    fn keep_as(&self, paths: &BTreeSet<PathBuf>, every: Duration, fresh: fn() -> Known) {
        let crews = &self.0;
        let mut split = crews.split();
        (split.every, split.fresh) = (every, fresh);
        let hung = crews.near.hung();
        let is_other = split.all != *paths || split.hung != hung;
        if is_other {
            let mounts = Mounts::now();
            let far = paths.iter().filter(|path| mounts.is_far(path));
            split.far = far.cloned().collect();
            split.linked.retain(|path| paths.contains(path));
            split.all.clone_from(paths);
            split.hung = hung;
            split.is_unsorted = true;
        }
        crews.hand_out(&split);
        if is_other && !split.is_sorting {
            let crews = Arc::downgrade(crews);
            let thread = Builder::new().name("files-sort".to_owned());
            let thread = thread.spawn(move || sort(&crews));
            // Не вышло — сетевые папки узнают только по имени.
            split.is_sorting = thread
                .inspect_err(|error| eprintln!("Ссылки к файлам разобрать некому: {error}"))
                .is_ok();
        }
    }

    /// Каким он стоит. `None` — на него ещё не смотрели.
    pub(crate) fn settled(&self, path: &Path) -> Option<Standing> {
        self.0.crew_of(path)?.settled(path)
    }

    /// То же вместе с первым взглядом.
    pub(crate) fn stood(&self, path: &Path) -> Option<Stood> {
        self.0.crew_of(path)?.stood(path)
    }

    /// Каким он стоит и под каким настоящим путём. `None` — на него ещё не смотрели.
    pub(crate) fn place(&self, path: &Path) -> Option<(Standing, Option<PathBuf>)> {
        self.0.crew_of(path)?.place(path)
    }

    pub(crate) fn unsettled(&self, path: &Path) -> Option<Unsettled> {
        self.0.crew_of(path)?.unsettled(path)
    }

    /// Смотрит на всё сейчас же, в этом потоке.
    #[cfg(test)]
    pub(crate) fn look_now(&self) {
        self.0.near.look_now();
        self.0
            .far
            .get()
            .into_iter()
            .flatten()
            .for_each(Crew::look_now);
    }

    /// Каждый взгляд на диск начнётся с этого: так он зависает.
    #[cfg(test)]
    pub(crate) fn before_look(&self, deed: impl Fn(&Path) + Send + Sync + 'static) {
        let hook: super::BeforeLook = Arc::new(deed);
        self.0.near.before_look(Arc::clone(&hook));
        let far = self.0.far.get().into_iter().flatten();
        far.for_each(|crew| crew.before_look(Arc::clone(&hook)));
        *self.0.before_look.lock().unwrap() = Some(hook);
    }
}

impl Crews {
    fn split(&self) -> MutexGuard<'_, Split> {
        self.split.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Раздаёт файлы горсткам.
    fn hand_out(&self, split: &Split) {
        let far: BTreeSet<PathBuf> = split.far.union(&split.linked).cloned().collect();
        let near: BTreeSet<PathBuf> = split.all.difference(&far).cloned().collect();
        self.near.keep_as(&near, split.every, split.fresh);
        if !far.is_empty() || self.far.get().is_some() {
            let crew = self.far.get_or_init(|| self.second_crew());
            crew.iter()
                .for_each(|crew| crew.keep_as(&far, split.every, split.fresh));
        }
    }

    fn second_crew(&self) -> Option<Crew> {
        let crew = crew(&self.ring);
        let crew =
            crew.inspect_err(|error| eprintln!("За сетевыми папками смотреть некому: {error}"));
        #[cfg(test)]
        if let (Ok(crew), Some(hook)) = (&crew, &*self.before_look.lock().unwrap()) {
            crew.before_look(Arc::clone(hook));
        }
        crew.ok()
    }

    fn crew_of(&self, path: &Path) -> Option<&Crew> {
        let split = self.split();
        if split.far.contains(path) || split.linked.contains(path) {
            self.far.get()?.as_ref()
        } else {
            Some(&self.near)
        }
    }

    /// Файлы, которые ещё не разобрали. `None` — разобраны все, и поток уходит.
    fn unsorted(&self) -> Option<Vec<PathBuf>> {
        let mut split = self.split();
        split.is_sorting = std::mem::take(&mut split.is_unsorted);
        let left = || split.all.difference(&split.far).cloned().collect();
        split.is_sorting.then(left)
    }

    /// Пока разбирали, какие-то файлы могли стать ненужными.
    fn are_linked(&self, mut linked: BTreeSet<PathBuf>) {
        let mut split = self.split();
        linked.retain(|path| split.all.contains(path));
        if split.linked != linked {
            split.linked = linked;
            self.hand_out(&split);
            drop(split);
            (self.ring)();
        }
    }
}

/// Идёт к файлам по ссылкам. Наблюдателя держит, только пока с ним говорит: диск может и не отозваться.
fn sort(crews: &Weak<Crews>) {
    while let Some(files) = crews.upgrade().and_then(|crews| crews.unsorted()) {
        let mounts = Mounts::now();
        let linked = files.into_iter().filter(|path| mounts.leads_far(path));
        let linked = linked.collect();
        let Some(crews) = crews.upgrade() else { return };
        crews.are_linked(linked);
    }
}

fn crew(ring: &Arc<dyn Fn() + Send + Sync>) -> io::Result<Crew> {
    let ring = Arc::clone(ring);
    Crew::start(move || ring())
}
