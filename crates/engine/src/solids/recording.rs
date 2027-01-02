//! Физика монтажа, которую пишут в файл, глазами того, кто об этом попросил: сколько готово, чем кончилось, и просьбы подождать или бросить.
use super::{
    head::Key,
    keeping::{Goal, Keeping},
    kept::KeptTape,
    shelf::{KeptShelf, key_of},
    shelved::DocumentPrint,
    stage::{absent_in, stage_of},
    standing::CountedOn,
    track::Course,
    works::{Office, SolidsWorks},
};
use crate::model::physics::Bodies;
use media_engine::{playback::Wake, stacks::Absent};
use physics::PhysicsError;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Какая доля всей работы — расчёт: он дольше, чем сжатие и диск. Не настройка: это лишь то, как движется полоса.
const COUNTING: f32 = 0.7;

/// Почему файла не вышло.
#[derive(Debug, thiserror::Error)]
pub enum KeepFailure {
    #[error("в монтаже нечего считать")]
    Nothing,
    #[error("физика не посчиталась")]
    Broken,
    /// Упал поток расчёта или его закрывают.
    #[error("расчёт больше не работает")]
    Gone,
    /// Бросил тот, кто просил.
    #[error("запись бросили")]
    Stopped,
    #[error("посчитанное не прочиталось с видеокарты: {0}")]
    Card(#[from] PhysicsError),
    #[error("файл не записался: {0}")]
    Disk(#[from] io::Error),
}

/// Тела собраны не все: записанное по ним падение вышло бы другим, чем в готовом ролике.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("часть картинок, о которые стукаются, ещё не готова")]
pub struct NotWhole(pub BTreeSet<Absent>);

/// Общее у трёх потоков: у расчёта, у писателя и у того, кто попросил.
pub(super) struct Told {
    /// Кусков записано и кусков всего.
    written: AtomicUsize,
    reels: AtomicUsize,
    is_held: AtomicBool,
    is_left: AtomicBool,
    outcome: Mutex<Option<Result<(), KeepFailure>>>,
    /// Зовут после каждого шага.
    news: Wake,
}

impl Told {
    fn telling(news: Wake) -> Self {
        Self {
            written: AtomicUsize::new(0),
            reels: AtomicUsize::new(0),
            is_held: AtomicBool::new(false),
            is_left: AtomicBool::new(false),
            outcome: Mutex::default(),
            news,
        }
    }

    pub(super) fn tell(&self) {
        (self.news)();
    }

    pub(super) fn expect(&self, reels: usize) {
        self.reels.store(reels, Ordering::Relaxed);
    }

    /// Писатель справился ещё с одним куском.
    pub(super) fn wrote_one(&self) {
        self.written.fetch_add(1, Ordering::AcqRel);
        self.tell();
    }

    pub(super) fn written(&self) -> usize {
        self.written.load(Ordering::Acquire)
    }

    pub(super) fn is_held(&self) -> bool {
        self.is_held.load(Ordering::Acquire)
    }

    pub(super) fn is_left(&self) -> bool {
        self.is_left.load(Ordering::Acquire)
    }

    /// Записанное выбросили и пишут с первого куска.
    pub(super) fn starts_again(&self) {
        self.written.store(0, Ordering::Release);
        self.reels.store(0, Ordering::Relaxed);
    }

    /// Первый конец и есть настоящий: писатель, которому перестали давать куски, пожалуется на это следом.
    pub(super) fn finish(&self, outcome: Result<(), KeepFailure>) {
        let mut own = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        own.get_or_insert(outcome);
        drop(own);
        self.tell();
    }
}

/// Запись, которая идёт. Бросили её — считать и писать перестают, а недописанный файл остаётся тому, кто его завёл.
pub struct Recording {
    course: Arc<Course>,
    told: Arc<Told>,
    office: Arc<Office>,
}

/// Тела монтажа, посчитанные как для экспорта. Сами они на свой мир не смотрят: считать его начинают, когда просят записать, и перестают, когда велят подождать.
pub struct FinalBodies {
    course: Arc<Course>,
    office: Arc<Office>,
    /// Отпечаток падения по одному документу: по нему потом решают, нужен ли ещё файл проекту.
    document: Key,
}

/// Лежащий рядом с проектом файл с этим самым падением.
pub struct KeptFile {
    tape: Arc<KeptTape>,
    /// По нынешнему ли документу файл записан. Нет — на другом компьютере его не узнают.
    is_named_right: bool,
    /// Будит расчёт. `None` — будить некого: файл лежит на бумаге.
    wakes_works: Option<Wake>,
}

impl KeptFile {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) const fn on_paper(tape: Arc<KeptTape>, is_named_right: bool) -> Self {
        Self {
            tape,
            is_named_right,
            wakes_works: None,
        }
    }

    pub fn path(&self) -> &Path {
        self.tape.path()
    }

    /// Узнают ли этот файл по нынешнему документу. Иначе падение в нём то же, а записали его для прежнего вида предметов: [`FinalBodies::rewrite`].
    pub const fn is_named_right(&self) -> bool {
        self.is_named_right
    }

    /// Перестали ли этому файлу верить, пока он был в руках.
    pub fn is_rejected(&self) -> bool {
        self.tape.is_rejected()
    }

    /// Читает файл до конца и сверяет суммы. `false` — велели остановиться. Испорченному больше не верят: миры, которые из него играли, с этого мига считают заново.
    pub fn is_whole(&self, should_stop: &dyn Fn() -> bool) -> io::Result<bool> {
        let checked = self.tape.is_whole(should_stop);
        self.tell_trouble(&checked);
        checked
    }

    /// Будит миры, которые из него играли: с этого мига они считают заново.
    fn tell_trouble(&self, outcome: &io::Result<bool>) {
        if let (Err(_), Some(wake)) = (outcome, &self.wakes_works) {
            wake();
        }
    }
}

impl FinalBodies {
    /// `None` — тела посчитал не этот расчёт. Отказ — мир ещё не весь, и писать его нельзя никому, кто бы ни просил.
    pub fn of(
        works: &SolidsWorks,
        bodies: &Arc<dyn Bodies>,
        document: DocumentPrint,
    ) -> Result<Option<Self>, NotWhole> {
        let Some(stage) = stage_of(bodies) else {
            return Ok(None);
        };
        let absent = absent_in(bodies);
        if !absent.is_empty() {
            return Err(NotWhole(absent));
        }
        Ok(Some(Self {
            course: stage.course().clone(),
            office: works.office(),
            document: document.0,
        }))
    }

    /// Собирает тела. Пока их нет, неизвестны ни имя файла, ни то, годится ли лежащий рядом: силуэты картинок видны только расчёту. Чем кончилось, скажет [`Recording::outcome`].
    pub fn assemble(&self, news: Wake) -> Recording {
        self.ask(Goal::Bodies, news)
    }

    /// Куда на этой полке ложится их файл. `None` — такого места у полки нет или тела ещё не собраны.
    pub fn place_on(&self, shelf: &KeptShelf) -> Option<PathBuf> {
        let layout = self.course.progress().layout().cloned()?;
        shelf.path(&key_of(&self.course.world), &layout)
    }

    /// Файл с этим самым падением, если на полке он есть. Отказ — папка не прочиталась или не открылся тот, чьё имя это падение обещает: есть ли оно, неизвестно.
    pub fn kept_on(&self, shelf: &KeptShelf) -> io::Result<Option<KeptFile>> {
        let (layout, kept) = {
            let progress = self.course.progress();
            let Some(layout) = progress.layout().cloned() else {
                return Ok(None);
            };
            (layout, progress.kept().cloned())
        };
        let (world, files) = (&self.course.world, shelf.files()?);
        let found = shelf.candidates(world, (&layout, kept.as_ref()), &files);
        let Some(tape) = found.into_iter().next() else {
            let unread = shelf.unread_for(&key_of(world), &files);
            return unread.map_or(Ok(None), Err);
        };
        Ok(Some(KeptFile {
            is_named_right: tape.is_named_for(world),
            tape,
            wakes_works: Some(self.office.wakes()),
        }))
    }

    /// Лежит ли на этой полке испорченный файл с этим самым падением и где его считали.
    pub fn damage_on(&self, shelf: &KeptShelf) -> Option<CountedOn> {
        let (layout, kept) = {
            let progress = self.course.progress();
            (progress.layout().cloned()?, progress.kept().cloned())
        };
        let files = shelf.files_for_show();
        shelf.damage(&self.course.world, (&layout, kept.as_ref()), &files)
    }

    /// Переписывает это самое падение для нынешнего вида предметов. Ничего не считают. `false` — велели остановиться.
    pub fn rewrite(
        &self,
        kept: &KeptFile,
        draft: &Path,
        should_stop: &dyn Fn() -> bool,
        did: &mut dyn FnMut(f32),
    ) -> io::Result<bool> {
        let Some(layout) = self.course.progress().layout().cloned() else {
            return Ok(false);
        };
        let named = (&*layout, self.document);
        let tape = &kept.tape;
        let written = tape.rewrite_for(&self.course.world, named, draft, should_stop, did);
        kept.tell_trouble(&written);
        written
    }

    /// Пишет их в файл `draft`: сначала досчитывает, потом отдаёт кусками. На своё место файл ставит тот, кто просил, и говорит об этом
    /// [`stands_at`](Self::stands_at). `news` зовут после каждого шага.
    pub fn record(&self, draft: &Path, news: Wake) -> Recording {
        let goal = Goal::File {
            draft: draft.to_owned(),
            document: self.document,
        };
        self.ask(goal, news)
    }

    fn ask(&self, goal: Goal, news: Wake) -> Recording {
        let told = Arc::new(Told::telling(news));
        let wakes = self.office.wakes();
        let keeping = Keeping::new(self.course.clone(), goal, told.clone(), wakes);
        self.office.keep(keeping);
        Recording {
            course: self.course.clone(),
            told,
            office: self.office.clone(),
        }
    }

    /// Дописанный файл встал сюда. С этого мига выброшенные куски ленты возвращают из него, а не считают заново.
    pub fn stands_at(&self, path: &Path, shelf: &KeptShelf) -> io::Result<()> {
        self.course.keep(shelf.open(path)?);
        Ok(())
    }
}

impl Recording {
    /// Какая доля готова: и расчёта, и записи.
    pub fn share(&self) -> f32 {
        let counted = self.course.progress().share();
        let reels = self.told.reels.load(Ordering::Relaxed).max(1);
        let written = (self.told.written() as f32 / reels as f32).min(1.0);
        COUNTING * counted + (1.0 - COUNTING) * written
    }

    /// Чем кончилось. `None` — ещё идёт. Отвечает один раз: дальше спрашивать не о чем.
    pub fn outcome(&self) -> Option<Result<(), KeepFailure>> {
        let mut own = self
            .told
            .outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        own.take()
    }

    /// Видеокарта нужна глазам: ради файла пока не считают и не читают. Посчитанное остаётся.
    pub fn hold(&self, is_held: bool) {
        if self.told.is_held.swap(is_held, Ordering::AcqRel) != is_held {
            self.office.nudge();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.told.is_left.store(true, Ordering::Release);
        self.office.nudge();
    }
}
