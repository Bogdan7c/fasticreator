//! Чья очередь к помощнику кеша: он один, а нужен и тому, чего ждёт человек, и работе впрок.
use super::{
    pieces::Piece,
    stopwatch::{Stopwatch, Timing},
};
use crate::{
    model::{ear::HeardSounds, knowledge::Knowledge, steadiness::SteadyPictures},
    session::{services::media::cache::CacheShelf, works::attention::Attention},
};
use kernel::ProjectTurn;
use media_engine::time::MediaRange;
use protocol::{Revision, VariantId};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

/// Что бросают ради просьбы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drops {
    /// Лёгкие копии и готовые кадры. Кусок файла без шума или с деталями доделывают: на нём бывают и минуты работы.
    LightWork,
    /// Всё, что начато.
    Everything,
}

/// Сколько просьб ждёт помощника прямо сейчас. Служба, которая готовит впрок, видит их и уступает: нового не начинает, а начатое бросает.
#[derive(Clone, Default)]
pub(super) struct Urgent(Arc<Asked>);

#[derive(Default)]
struct Asked {
    waiting: AtomicUsize,
    /// Сколько из них бросают всё.
    drop_everything: AtomicUsize,
    /// Кому рассказать, что просьб прибавилось или не осталось.
    attention: OnceLock<Attention>,
}

/// Просьба, пока её не исполнили или не сняли.
pub struct Waits {
    asked: Arc<Asked>,
    drops: Drops,
}

impl Urgent {
    /// Помощник нужен этой просьбе. Держат ответ вместе с поручением: уйдёт оно, чем бы ни кончилось, — уйдёт и просьба.
    pub fn waits(&self, drops: Drops) -> Waits {
        self.0.waiting.fetch_add(1, Ordering::AcqRel);
        if drops == Drops::Everything {
            self.0.drop_everything.fetch_add(1, Ordering::AcqRel);
        }
        self.0.stir();
        Waits {
            asked: Arc::clone(&self.0),
            drops,
        }
    }

    /// `None` — никто не ждёт.
    pub fn drops(&self) -> Option<Drops> {
        if self.0.drop_everything.load(Ordering::Acquire) > 0 {
            Some(Drops::Everything)
        } else {
            let is_waited_for = self.0.waiting.load(Ordering::Acquire) > 0;
            is_waited_for.then_some(Drops::LightWork)
        }
    }

    /// Через кого звать того, кто решает, чего службам не хватает. Служба узнаёт его, когда её спрашивают впервые, а до этого уступать и некому.
    pub fn tells(&self, attention: &Attention) {
        self.0.attention.get_or_init(|| attention.clone());
    }
}

impl Asked {
    fn stir(&self) {
        if let Some(attention) = self.attention.get() {
            attention.stir();
        }
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        if self.drops == Drops::Everything {
            self.asked.drop_everything.fetch_sub(1, Ordering::AcqRel);
        }
        self.asked.waiting.fetch_sub(1, Ordering::AcqRel);
        self.asked.stir();
    }
}

/// Что мешает готовить впрок или торопит, кроме показа и экспорта. Знает об этом только окно.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Obstacles {
    /// Какой проект на экране. Открыли другой — планы ещё мгновение говорят о прежнем, и верить им нельзя. `None` — окна нет.
    pub shows: Option<ProjectTurn>,
    /// Открыты настройки, и запись копий ещё описывают: полслова в ключах кодера — не выбор.
    pub is_being_set_up: bool,
    /// Программа сама читает файлы: замер рядом с ней солгал бы, а верили бы ему всегда.
    pub reads_files: bool,
    /// Этот отрезок проверяют по исходникам: улучшенные файлы и кадры нужны без ожидания покоя, и ради них копию бросают.
    pub checks: Option<MediaRange>,
    /// На экране не документ, а правка под мышью или проба: какие кадры понадобятся, решать рано.
    pub shows_a_try: bool,
    /// Ищут путь камеры: с ним картинка станет другой.
    pub is_steadying: bool,
}

impl Obstacles {
    /// Есть ли среди них такое, что кончится и без окна.
    pub(super) const fn are_passing(self) -> bool {
        self.reads_files || self.shows_a_try || self.is_steadying
    }
}

/// Чем помощник занят по делу, за которое служба взялась.
#[derive(Clone, Debug)]
pub struct Running {
    pub piece: Arc<Piece>,
    /// Готовая доля дела.
    pub progress: f32,
    /// Сколько оно займёт. `None` — судить ещё не по чему.
    pub timing: Option<Timing>,
}

/// Ответы служб, от которых зависит картинка. Пришёл путь камеры или звук, под который клип движется, — монтаж уже не тот, хотя его никто не трогал.
#[derive(Clone, PartialEq)]
pub struct Answers {
    steady: SteadyPictures,
    heard: HeardSounds,
}

impl Answers {
    pub fn of(knowledge: &Knowledge) -> Self {
        Self {
            steady: knowledge.steady_pictures().clone(),
            heard: knowledge.heard().clone(),
        }
    }
}

/// Ветка и её правка.
pub(super) type Version = (VariantId, Revision);

/// За что помощник уже взялся и что ему мешает. Копия — о том же самом.
#[derive(Clone, Default)]
pub struct Preparing(Arc<Mutex<Now>>);

#[derive(Default)]
struct Now {
    obstacles: Obstacles,
    /// С какими ответами служб собран монтаж, который показали планам.
    shown_with: Option<Answers>,
    /// О монтаже какой версии просили последним: когда окна нет, ответы о готовности — о нём.
    asked_about: Option<Version>,
    /// Сколько места кешу можно занять по нынешним настройкам. В поручении настройки — на миг просьбы, а предел меняют как раз затем, чтобы она пошла дальше.
    cache_limit: Option<u64>,
    begun: Option<Begun>,
}

struct Begun {
    piece: Arc<Piece>,
    progress: f32,
    watch: Stopwatch,
}

impl Preparing {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Окно рассказывает об этом в каждом кадре. Ответ — изменилось ли что-нибудь.
    pub fn meets(&self, obstacles: Obstacles) -> bool {
        std::mem::replace(&mut self.now().obstacles, obstacles) != obstacles
    }

    pub fn obstacles(&self) -> Obstacles {
        self.now().obstacles
    }

    /// Окно молчит, и помехи называет служба. Заговорило в этот самый миг — верят ему: сказанное им стоит под тем же замком.
    pub(super) fn revises(
        &self,
        is_silent: impl FnOnce() -> bool,
        revise: impl FnOnce(Obstacles) -> Obstacles,
    ) {
        let mut now = self.now();
        if is_silent() {
            now.obstacles = revise(now.obstacles);
        }
    }

    /// Планам показали монтаж, собранный с этими ответами.
    pub fn has_shown(&self, answers: Answers) {
        self.now().shown_with = Some(answers);
    }

    /// Собран ли с ними показанный монтаж.
    pub(super) fn is_shown_with(&self, answers: &Answers) -> bool {
        self.now().shown_with.as_ref() == Some(answers)
    }

    /// Просят о монтаже этой версии.
    pub(super) fn is_asked_about(&self, version: Version) {
        self.now().asked_about = Some(version);
    }

    pub(super) fn asked_about(&self) -> Option<Version> {
        self.now().asked_about
    }

    /// Проект закрыли: о его версиях больше не говорят.
    pub(super) fn forget_project(&self) {
        let mut now = self.now();
        (now.shown_with, now.asked_about) = (None, None);
    }

    pub(super) fn limits_cache(&self, limit: u64) {
        self.now().cache_limit = Some(limit);
    }

    /// Уборка сделала всё, что могла, а места нет: готовить дальше — значит выбрасывать нужное.
    pub fn is_cache_full(&self, cache: &CacheShelf) -> bool {
        let limit = self.now().cache_limit;
        limit.is_some_and(|limit| cache.is_full(limit))
    }

    /// Чем помощник занят. `None` — ничем: дело, до которого он ещё не дошёл, ждёт в ряду.
    pub fn running(&self) -> Option<Running> {
        let now = self.now();
        now.begun.as_ref().map(|begun| Running {
            piece: Arc::clone(&begun.piece),
            progress: begun.progress,
            timing: begun.watch.timing(),
        })
    }

    pub(super) fn begins(&self, piece: &Arc<Piece>) {
        self.now().begun = Some(Begun {
            piece: Arc::clone(piece),
            progress: 0.0,
            watch: Stopwatch::started(Instant::now()),
        });
    }

    pub(super) fn holds(&self, is_held: bool) {
        if let Some(begun) = &mut self.now().begun {
            begun.watch.hold(is_held, Instant::now());
        }
    }

    pub(super) fn did(&self, share: f32) {
        if let Some(begun) = &mut self.now().begun {
            begun.progress = share;
            begun.watch.note(share, Instant::now());
        }
    }

    /// Помощник вышел. Ответ — сколько заняло дело, если об этом есть что сказать.
    pub(super) fn ends(&self) -> Option<Timing> {
        self.now().begun.take()?.watch.timing()
    }
}
