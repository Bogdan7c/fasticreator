//! Подписки на замеры видеокарты.
//!
//! Замеры видит каждый, кто на них подписан: никто ни у кого ничего не отбирает. Видеокарта
//! меряет, только пока хоть одна подписка просит, поэтому последнему уходящему не нужно ничего
//! выключать.
use crate::{lane::Lane, queue::Gpu, timing::Timing};
use std::{
    collections::VecDeque,
    num::NonZeroUsize,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Подписка. Копит замеры записей, начатых, пока она просила; уходит вместе со значением.
#[must_use = "без подписки видеокарта ничего не меряет"]
pub struct TimingFeed {
    reader: Arc<Reader>,
    profiler: Arc<Profiler>,
}

/// Что накопилось с прошлого раза.
#[derive(Clone, Debug, Default)]
pub struct TimingNews {
    /// От старых к новым. Каждый замер один на всех подписчиков.
    pub timings: Vec<Arc<Timing>>,
    /// Сколько замеров вытеснили более новые, потому что подписчик долго не приходил.
    pub lost: u64,
}

impl TimingFeed {
    /// Сколько замеров хватает читателю, который приходит на каждом кадре: две секунды проигрывания.
    pub const USUAL_DEPTH: NonZeroUsize = NonZeroUsize::new(120).unwrap();

    /// Забирает накопленное этой подпиской. Чужие подписки этого не замечают.
    pub fn take(&self) -> TimingNews {
        let mut ready = self.reader.ready();
        TimingNews {
            timings: ready.timings.drain(..).collect(),
            lost: std::mem::take(&mut ready.lost),
        }
    }

    /// Новые записи больше не меряет, но замеры уже начатых ещё придут.
    pub fn pause(&self) {
        self.profiler.leave(&self.reader);
    }

    /// Снова просит мерить. Второй раз подряд ничего не меняет.
    pub fn resume(&self) {
        self.profiler.join(&self.reader);
    }
}

impl Drop for TimingFeed {
    fn drop(&mut self) {
        self.profiler.leave(&self.reader);
    }
}

/// Что отложено для одного подписчика.
struct Reader {
    ready: Mutex<Ready>,
    depth: NonZeroUsize,
    lanes: Box<[Lane]>,
}

#[derive(Default)]
struct Ready {
    timings: VecDeque<Arc<Timing>>,
    lost: u64,
}

impl Reader {
    fn ready(&self) -> MutexGuard<'_, Ready> {
        self.ready.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, timing: Arc<Timing>) {
        let mut ready = self.ready();
        if ready.timings.len() == self.depth.get() {
            ready.timings.pop_front();
            ready.lost += 1;
        }
        ready.timings.push_back(timing);
    }
}

/// Все, кто просил мерить запись, когда она начиналась.
#[derive(Clone)]
pub(crate) struct Audience(Arc<[Arc<Reader>]>);

impl Audience {
    /// Отдаёт один замер всем сразу.
    pub(crate) fn tell(&self, timing: Timing) {
        let timing = Arc::new(timing);
        for reader in self.0.iter() {
            reader.add(timing.clone());
        }
    }
}

/// Кто сейчас просит замеры.
#[derive(Default)]
pub(crate) struct Profiler {
    /// Число просящих по полосам. Его смотрит каждая запись, поэтому без замка.
    asking: [AtomicUsize; Lane::ALL.len()],
    readers: Mutex<Vec<Arc<Reader>>>,
}

impl Profiler {
    fn readers(&self) -> MutexGuard<'_, Vec<Arc<Reader>>> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None`: мерить эту полосу сейчас не для кого.
    pub(crate) fn audience(&self, lane: Lane) -> Option<Audience> {
        if self.asking[lane as usize].load(Ordering::Acquire) == 0 {
            return None;
        }
        let readers = self.readers();
        let asking = readers.iter().filter(|reader| reader.lanes.contains(&lane));
        let asking: Arc<[Arc<Reader>]> = asking.cloned().collect();
        (!asking.is_empty()).then_some(Audience(asking))
    }

    fn count(&self, readers: &[Arc<Reader>]) {
        for lane in Lane::ALL {
            let asking = readers.iter().filter(|reader| reader.lanes.contains(&lane));
            self.asking[lane as usize].store(asking.count(), Ordering::Release);
        }
    }

    fn join(&self, reader: &Arc<Reader>) {
        let mut readers = self.readers();
        if !readers.iter().any(|known| Arc::ptr_eq(known, reader)) {
            readers.push(reader.clone());
        }
        self.count(&readers);
    }

    fn leave(&self, reader: &Arc<Reader>) {
        let mut readers = self.readers();
        readers.retain(|known| !Arc::ptr_eq(known, reader));
        self.count(&readers);
    }

    fn watch(self: &Arc<Self>, lanes: &[Lane], depth: NonZeroUsize) -> TimingFeed {
        let feed = TimingFeed {
            reader: Arc::new(Reader {
                ready: Mutex::default(),
                depth,
                lanes: lanes.into(),
            }),
            profiler: self.clone(),
        };
        feed.resume();
        feed
    }
}

/// Одна подписка внутри самого [`Gpu`]: ею пользуются проверки и примеры, которым второй читатель не нужен.
#[derive(Default)]
pub(crate) struct BuiltInFeed(Mutex<Option<TimingFeed>>);

impl BuiltInFeed {
    fn feed(&self) -> MutexGuard<'_, Option<TimingFeed>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Gpu {
    /// Подписывается на замеры всех полос. Подписка держит не больше `depth` последних: забытая не съест память.
    pub fn watch_timings(&self, depth: NonZeroUsize) -> TimingFeed {
        self.watch_lanes(&Lane::ALL, depth)
    }

    /// То же, но только для названных полос. Отметки времени читает тот поток, который отправляет работу, и
    /// некоторые драйверы заставляют его ждать всю очередь. Кому звук не нужен, тот не должен заставлять ждать его.
    pub fn watch_lanes(&self, lanes: &[Lane], depth: NonZeroUsize) -> TimingFeed {
        self.profiler().watch(lanes, depth)
    }

    /// Включает замеры для единственного читателя, [`Gpu::take_timings`]. Рабочий код подписывается сам:
    /// [`Gpu::watch_timings`].
    pub fn set_profiling(&self, profiling: bool) {
        let mut feed = self.built_in_feed().feed();
        match (&*feed, profiling) {
            (Some(feed), true) => feed.resume(),
            (Some(feed), false) => feed.pause(),
            (None, true) => *feed = Some(self.watch_timings(TimingFeed::USUAL_DEPTH)),
            (None, false) => {}
        }
    }

    /// Забирает замеры, которые включил [`Gpu::set_profiling`], от старых к новым. Подписок не трогает.
    pub fn take_timings(&self) -> Vec<Arc<Timing>> {
        let feed = self.built_in_feed().feed();
        feed.as_ref()
            .map(|feed| feed.take().timings)
            .unwrap_or_default()
    }
}
