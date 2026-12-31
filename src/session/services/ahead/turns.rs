//! Чья очередь к помощнику кеша: он один, а нужен и тому, чего ждёт человек, и работе впрок.
use crate::session::works::attention::Attention;
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

/// Сколько просьб ждёт помощника прямо сейчас. Служба, которая готовит впрок, видит их и уступает: начатое бросает и нового не начинает.
#[derive(Clone, Default)]
pub(super) struct Urgent(Arc<Asked>);

#[derive(Default)]
struct Asked {
    waiting: AtomicUsize,
    /// Кому рассказать, что просьб прибавилось или не осталось.
    attention: OnceLock<Attention>,
}

/// Просьба, пока её не исполнили или не сняли.
pub struct Waits(Arc<Asked>);

impl Urgent {
    /// Помощник нужен этой просьбе. Держат ответ вместе с поручением: уйдёт оно, чем бы ни кончилось, — уйдёт и просьба.
    pub fn waits(&self) -> Waits {
        self.0.waiting.fetch_add(1, Ordering::AcqRel);
        self.0.stir();
        Waits(Arc::clone(&self.0))
    }

    pub fn is_waited_for(&self) -> bool {
        self.0.waiting.load(Ordering::Acquire) > 0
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
        self.0.waiting.fetch_sub(1, Ordering::AcqRel);
        self.0.stir();
    }
}

/// Что мешает готовить впрок, кроме показа и экспорта. Знает об этом только окно.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Obstacles {
    /// Открыты настройки, и запись копий ещё описывают: полслова в ключах кодера — не выбор.
    pub is_being_set_up: bool,
    /// Кеш полон, и убирать из него больше нечего.
    pub is_cache_full: bool,
    /// Программа сама читает файлы: замер рядом с ней солгал бы, а верили бы ему всегда.
    pub reads_files: bool,
    /// Помощник нужен самому окну для дела, которое важнее копий.
    pub window_needs_helper: bool,
    /// И ждать этого дела человек не должен: начатое бросают.
    pub window_cannot_wait: bool,
}

impl Obstacles {
    /// Нельзя ли сейчас начинать новое.
    pub const fn stop_new(self) -> bool {
        self.is_being_set_up || self.is_cache_full || self.window_needs_helper
    }
}

/// За что помощник уже взялся и что ему мешает. Копия — о том же самом.
#[derive(Clone, Default)]
pub struct Preparing(Arc<Mutex<Now>>);

#[derive(Default)]
struct Now {
    obstacles: Obstacles,
    /// Чем занят помощник: ключ дела, за которое служба взялась сама.
    begun: Option<String>,
}

/// Пока помощник занят этим делом.
pub(super) struct Begun(Preparing);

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

    pub(super) fn begins(&self, key: String) -> Begun {
        self.now().begun = Some(key);
        Begun(self.clone())
    }

    pub(super) fn begun(&self) -> Option<String> {
        self.now().begun.clone()
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        self.0.now().begun = None;
    }
}
