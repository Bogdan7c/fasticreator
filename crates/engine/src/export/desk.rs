//! Одна очередь экспорта на всю программу.
use super::{
    Attempt, ExportJobId, ExportQueue, ExportRunner,
    queue::{ExportSnapshot, NotEnlisted},
};
#[cfg(any(test, feature = "test-support"))]
use super::{ExportRequest, ExportValidationError};
use crate::{cache_gate::CacheGates, cache_making::Shelved, coder::Coder};
#[cfg(any(test, feature = "test-support"))]
use crate::{model::project::Project, shelves::Shelves};
#[cfg(any(test, feature = "test-support"))]
use media_engine::films::FilmStyle;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// В очередь ставят и окно, и клиенты ядра: видеоблок у видеокарты один, и два ролика разом он не запишет. Копия указывает
/// на ту же очередь.
#[derive(Clone)]
pub struct ExportDesk {
    queue: Arc<Mutex<ExportQueue>>,
    followers: Arc<Mutex<Vec<Follower>>>,
    readers: Arc<Mutex<Vec<Reader>>>,
    /// У кого-то ли кодер, пока видео не пишут.
    is_lent: Arc<AtomicBool>,
}

/// Кому рассказать, что экспорт начинается или кончился.
type Follower = Arc<dyn Fn() + Send + Sync>;

/// Кто рисует по той же полке, которую пополняет экспорт.
type Reader = Arc<dyn Fn(&Shelved) + Send + Sync>;

impl ExportDesk {
    /// `kept` — сколько законченных экспортов помнить: каждый держит снимок своего проекта. `gates` — полки того кеша, откуда экспорт берёт готовое: их бережёт от очистки сам заказ.
    pub fn new(runner: Box<dyn ExportRunner>, kept: usize, gates: CacheGates) -> Self {
        Self {
            queue: Arc::new(Mutex::new(ExportQueue::new(runner, kept, gates))),
            followers: Arc::default(),
            readers: Arc::default(),
            is_lent: Arc::default(),
        }
    }

    /// Просит кодер. `None` — он занят: пишется или ждёт своей очереди видео, или прежний помощник ещё выходит.
    pub fn borrow_coder(&self) -> Option<Coder> {
        // Под замком очереди: заказ между вопросом и ответом не проскочит.
        let queue = self.queue();
        if queue.has_work() {
            return None;
        }
        Coder::lent_by(&self.is_lent)
    }

    /// Не отдали ли ещё кодер. Спрашивают под замком очереди.
    pub(crate) fn is_coder_lent(&self) -> bool {
        self.is_lent.load(Ordering::Acquire)
    }

    /// Зовёт, когда заказ дошёл до очереди и когда в ней стало пусто. О заказе узнают раньше, чем запустят помощника: тот, кто держит файлы, которые
    /// он откроет, успевает их отпустить. Зовут из чужого потока, без замка очереди.
    pub fn followed_by(&self, follower: impl Fn() + Send + Sync + 'static) {
        self.followers().push(Arc::new(follower));
    }

    fn followers(&self) -> MutexGuard<'_, Vec<Follower>> {
        // Список только растёт, и целым остаётся всегда.
        self.followers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Рассказывает этому всё, чем экспорт пополнил общую полку. Зовут из чужого потока, без замка очереди.
    pub fn tells_of_shelved(&self, reader: impl Fn(&Shelved) + Send + Sync + 'static) {
        self.readers().push(Arc::new(reader));
    }

    fn readers(&self) -> MutexGuard<'_, Vec<Reader>> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Двигает очередь: [`ExportQueue::advance`]. О том, чем помощник пополнил полку, здесь же узнают и те, кто по ней рисует.
    pub fn advance(&self) {
        let shelved = {
            let mut queue = self.queue();
            queue.advance();
            queue.take_shelved()
        };
        if shelved.is_empty() {
            return;
        }
        let readers = self.readers().clone();
        for own in &shelved {
            readers.iter().for_each(|reader| reader(own));
        }
    }

    /// Видеокарта свободна: ждавшие её узнают об этом сразу, а не со следующего взгляда.
    pub(crate) fn tell_if_empty(&self) {
        let is_empty = !self.queue().has_work();
        if is_empty {
            self.tell_followers();
        }
    }

    fn tell_followers(&self) {
        // Зовут без замка: тот, кого позвали, вправе спросить стол о чём угодно.
        let followers = self.followers().clone();
        followers.iter().for_each(|follower| follower());
    }

    /// Очередь под замком. Держат его мгновение: кодирует помощник, а здесь только список и снимки.
    pub fn queue(&self) -> MutexGuard<'_, ExportQueue> {
        // Упавший хозяин очереди её не портит: правки в ней неделимы.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Записывает заказанные видео, все или ни одного. Ошибка — какие по счёту делят свой файл с другим.
    pub(crate) fn enlist(
        &self,
        snapshots: Vec<ExportSnapshot>,
    ) -> Result<Vec<Enlisted>, Vec<usize>> {
        let snapshots: Vec<_> = snapshots.into_iter().map(Arc::new).collect();
        let begun = self.queue().enlist(snapshots.clone())?;
        self.tell_followers();
        let begun = begun.into_iter().zip(snapshots);
        Ok(begun
            .map(|((id, attempt), snapshot)| Enlisted {
                id,
                attempt,
                snapshot,
                desk: self.clone(),
            })
            .collect())
    }

    /// То же для повтора.
    pub(crate) fn enlist_again(
        &self,
        id: ExportJobId,
        snapshot: ExportSnapshot,
    ) -> Result<Enlisted, NotEnlisted> {
        let snapshot = Arc::new(snapshot);
        let attempt = self.queue().enlist_again(id, Arc::clone(&snapshot))?;
        self.tell_followers();
        Ok(Enlisted {
            id,
            attempt,
            snapshot,
            desk: self.clone(),
        })
    }
}

/// Заказ, до которого очередь ядра уже дошла: проверкам, которым важен сам экспорт, ядро ни к чему.
#[cfg(any(test, feature = "test-support"))]
impl ExportDesk {
    /// Стол, рядом с которым никто не чистит кеш.
    pub fn alone(runner: Box<dyn ExportRunner>, kept: usize) -> Self {
        Self::new(runner, kept, CacheGates::default())
    }

    pub fn submit(
        &self,
        request: ExportRequest,
        project: &Project,
        prepared: FilmStyle,
        shelves: &Shelves,
    ) -> Result<ExportJobId, ExportValidationError> {
        let submitted = self.queue().submit(request, project, prepared, shelves)?;
        self.tell_followers();
        Ok(submitted)
    }
}

/// Заказанное видео в общем списке. Живёт вместе с заказом: не приняли его — уходит и строка. А принятый и отменённый раньше, чем начали, остаётся в списке отменённым: [`Self::stays_cancelled`].
pub(crate) struct Enlisted {
    id: ExportJobId,
    attempt: Attempt,
    snapshot: Arc<ExportSnapshot>,
    desk: ExportDesk,
}

impl Enlisted {
    pub const fn id(&self) -> ExportJobId {
        self.id
    }

    pub const fn attempt(&self) -> &Attempt {
        &self.attempt
    }

    pub fn snapshot(&self) -> &Arc<ExportSnapshot> {
        &self.snapshot
    }

    /// Заказ приняли, а потом отменили, пока он ждал. Строку человек видел и вправе повторить. Начатого это не касается.
    pub fn stays_cancelled(&self) {
        self.desk.queue().cancel_waiting(&self.attempt);
    }
}

impl Drop for Enlisted {
    fn drop(&mut self) {
        self.desk.queue().withdraw(&self.attempt);
        self.desk.tell_if_empty();
    }
}
