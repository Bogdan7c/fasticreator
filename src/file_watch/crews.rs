//! Кто за какими файлами смотрит. Зависший диск держит поток, пока не отзовётся, и зависших не бывает больше горстки. У сетевых папок горстка своя: отвалился сервер — за местными файлами
//! смотрят как прежде.
use super::{Crew, Known, Standing, Stood, Unsettled, mounts::Mounts};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

/// Наблюдатель.
pub(crate) struct FileWatch {
    near: Crew,
    /// Эту горстку заводят с первым сетевым файлом: у большинства проектов таких нет. `None` — потоков не дали.
    far: OnceLock<Option<Crew>>,
    ring: Arc<dyn Fn() + Send + Sync>,
    split: Mutex<Split>,
    #[cfg(test)]
    before_look: Mutex<Option<super::BeforeLook>>,
}

/// Чьи это файлы.
#[derive(Default)]
struct Split {
    all: BTreeSet<PathBuf>,
    far: BTreeSet<PathBuf>,
    /// Сколько местных смотрящих зависало, когда файлы делили: зависший местный файл мог оказаться и сетевым, папку подключают и посреди работы.
    hung: u64,
}

impl FileWatch {
    /// `ring` зовут из чужого потока, когда о каком-нибудь файле есть что сказать.
    pub(crate) fn start(ring: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let ring: Arc<dyn Fn() + Send + Sync> = Arc::new(ring);
        Ok(Self {
            near: crew(&ring)?,
            far: OnceLock::new(),
            ring,
            split: Mutex::default(),
            #[cfg(test)]
            before_look: Mutex::default(),
        })
    }

    /// Следит ровно за этими файлами и смотрит на каждый раз в `every`. На новый — сразу. Самих файлов здесь не касаются: зовут откуда угодно.
    pub(crate) fn keep(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::default);
    }

    /// То же о файлах, которые только что менялись: первому взгляду не верят и на новых. Пока два взгляда подряд не застанут такой файл одинаковым, он стоит как
    /// [`Standing::Gone`].
    pub(crate) fn keep_restless(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::restless);
    }

    fn keep_as(&self, paths: &BTreeSet<PathBuf>, every: Duration, fresh: fn() -> Known) {
        let mut split = self.split();
        let hung = self.near.hung();
        if split.all != *paths || split.hung != hung {
            let mounts = Mounts::now();
            let far = paths.iter().filter(|path| mounts.is_far(path));
            *split = Split {
                all: paths.clone(),
                far: far.cloned().collect(),
                hung,
            };
        }
        let near: BTreeSet<PathBuf> = split.all.difference(&split.far).cloned().collect();
        self.near.keep_as(&near, every, fresh);
        if !split.far.is_empty() || self.far.get().is_some() {
            let far = self.far.get_or_init(|| self.second_crew());
            far.iter()
                .for_each(|crew| crew.keep_as(&split.far, every, fresh));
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

    fn split(&self) -> MutexGuard<'_, Split> {
        self.split.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn crew_of(&self, path: &Path) -> Option<&Crew> {
        if self.split().far.contains(path) {
            self.far.get()?.as_ref()
        } else {
            Some(&self.near)
        }
    }

    /// Каким он стоит. `None` — на него ещё не смотрели.
    pub(crate) fn settled(&self, path: &Path) -> Option<Standing> {
        self.crew_of(path)?.settled(path)
    }

    /// То же вместе с первым взглядом.
    pub(crate) fn stood(&self, path: &Path) -> Option<Stood> {
        self.crew_of(path)?.stood(path)
    }

    /// Каким он стоит и под каким настоящим путём. `None` — на него ещё не смотрели.
    pub(crate) fn place(&self, path: &Path) -> Option<(Standing, Option<PathBuf>)> {
        self.crew_of(path)?.place(path)
    }

    pub(crate) fn unsettled(&self, path: &Path) -> Option<Unsettled> {
        self.crew_of(path)?.unsettled(path)
    }

    /// Смотрит на всё сейчас же, в этом потоке.
    #[cfg(test)]
    pub(crate) fn look_now(&self) {
        self.near.look_now();
        self.far
            .get()
            .into_iter()
            .flatten()
            .for_each(Crew::look_now);
    }

    /// Каждый взгляд на диск начнётся с этого: так он зависает.
    #[cfg(test)]
    pub(crate) fn before_look(&self, deed: impl Fn(&Path) + Send + Sync + 'static) {
        let hook: super::BeforeLook = Arc::new(deed);
        self.near.before_look(Arc::clone(&hook));
        let far = self.far.get().into_iter().flatten();
        far.for_each(|crew| crew.before_look(Arc::clone(&hook)));
        *self.before_look.lock().unwrap() = Some(hook);
    }
}

fn crew(ring: &Arc<dyn Fn() + Send + Sync>) -> io::Result<Crew> {
    let ring = Arc::clone(ring);
    Crew::start(move || ring())
}
