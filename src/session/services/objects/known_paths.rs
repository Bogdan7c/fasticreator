//! Пути, которые ищут прямо сейчас: что уже найдено, пока предмета в документе ещё нет.
//!
//! Доля говорит, сколько осталось, а человеку важно другое: туда ли поехала рамка. Поэтому найденное видно до конца поиска. Лежит оно в памяти: спросить о нём
//! можно в каждом кадре, ни диска, ни замка ядра за этим нет. Путь держит сама работа, и кончилась она — помнить нечего.
use crate::{
    engine::object_tracking::Sought,
    model::{
        ids::ObjectId,
        tracking::{MotionPath, PathPoint, Pose},
    },
};
use kernel::Waker;
use protocol::{JobId, VariantId};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Чаще этого о найденном не рассказывают. Не настройка: видеокарта находит десятки кадров в секунду, глазу хватает и десяти, а каждый рассказ — это кадр окна и
/// путь, собранный заново целиком.
const TELLS_EVERY: Duration = Duration::from_millis(100);

/// Память о найденном. Копия — та же самая память.
#[derive(Clone, Default)]
pub struct KnownPaths(Arc<Memory>);

#[derive(Default)]
struct Memory {
    growing: Mutex<Vec<Growing>>,
    /// Растёт, когда о найденном рассказали.
    version: AtomicU64,
    /// Кого будить. Окно у программы одно.
    window: OnceLock<Waker>,
}

/// Предмет проекта, чей путь чинят.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Repaired {
    pub variant: VariantId,
    pub object: ObjectId,
    /// Поправленная рамка относительно первой: от неё трекер и отсчитывает найденное.
    pub start: Pose,
}

struct Growing {
    job: JobId,
    sought: Sought,
    /// `None` — ищут новый предмет, и его рамка — первая.
    repaired: Option<Repaired>,
    /// Всё нашли, и осталось лечь в проект. Ждать этого можно долго: человек ведёт рукой.
    is_settled: bool,
    /// Кадры от рамки до конца, по порядку времени.
    later: Vec<PathPoint>,
    /// Кадры до рамки: их ищут вторыми и от поздних к ранним.
    earlier: Vec<PathPoint>,
}

impl Growing {
    fn path(&self) -> Option<MotionPath> {
        let earlier = self.earlier.iter().rev();
        MotionPath::new(earlier.chain(&self.later).copied().collect())
    }

    /// Сперва путь идёт от рамки вперёд, потом назад. Поэтому порядок находок не меняется, сколько бы их ни прибавилось.
    fn in_order_found(&self) -> impl Iterator<Item = &PathPoint> {
        self.later.iter().chain(&self.earlier)
    }

    fn count(&self) -> usize {
        self.later.len() + self.earlier.len()
    }
}

/// Найденное одной работой, начиная с названной находки.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Сколько нашли всего.
    pub count: usize,
    pub points: Vec<PathPoint>,
}

impl KnownPaths {
    fn growing(&self) -> MutexGuard<'_, Vec<Growing>> {
        // Под замком только списки: паника соседа их не портит.
        self.0
            .growing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Кому рассказывать о находках.
    pub fn tells(&self, window: Waker) {
        let is_first = self.0.window.set(window).is_ok();
        debug_assert!(is_first, "окно у программы одно");
    }

    /// Номер рассказанного. Другой — путь пора перечитать.
    pub fn version(&self) -> u64 {
        self.0.version.load(Ordering::Acquire)
    }

    /// Что нашли по такой рамке. `None` — ещё ни одного кадра или такого не ищут. Ищут одно и то же двое — и найдут одно и то же.
    pub fn path(&self, sought: &Sought) -> Option<MotionPath> {
        let growing = self.growing();
        growing.iter().find(|own| own.sought == *sought)?.path()
    }

    /// Что нашла эта работа, начиная с находки номер `from`, но не больше стольких. Место отсчитано от первой рамки предмета, как в готовом пути. `None` — она
    /// ничего не ищет.
    pub(super) fn found_by(&self, job: JobId, from: usize, most: usize) -> Option<Found> {
        let growing = self.growing();
        let own = growing.iter().find(|own| own.job == job)?;
        let points = own.in_order_found().skip(from).take(most);
        let counted = |point: &PathPoint| PathPoint {
            pose: own
                .repaired
                .map_or(point.pose, |own| point.pose.counted_from(&own.start)),
            ..*point
        };
        Some(Found {
            count: own.count(),
            points: points.map(counted).collect(),
        })
    }

    /// Работа берётся за поиск нового предмета.
    pub(super) fn begin(&self, job: JobId, sought: Sought) -> OwnPath {
        self.own(&mut self.growing(), job, sought, None)
    }

    /// Работа берётся за починку. Ищут для одного предмета по очереди; ошибка — какая работа за него уже взялась. Найденное, которое ждёт своей правки, не мешает: ляжет оно на
    /// тот же кусок — у второй станет другим вход.
    pub(super) fn begin_repair(
        &self,
        job: JobId,
        sought: Sought,
        repaired: Repaired,
    ) -> Result<OwnPath, JobId> {
        let mut growing = self.growing();
        let whose = (repaired.variant, repaired.object);
        let is_same = |own: Repaired| (own.variant, own.object) == whose;
        let is_busy = |own: &&Growing| !own.is_settled && own.repaired.is_some_and(is_same);
        let busy = growing.iter().find(is_busy);
        if let Some(busy) = busy {
            return Err(busy.job);
        }
        Ok(self.own(&mut growing, job, sought, Some(repaired)))
    }

    fn own(
        &self,
        growing: &mut Vec<Growing>,
        job: JobId,
        sought: Sought,
        repaired: Option<Repaired>,
    ) -> OwnPath {
        growing.push(Growing {
            job,
            sought,
            repaired,
            is_settled: false,
            later: Vec::new(),
            earlier: Vec::new(),
        });
        OwnPath {
            job,
            known: self.clone(),
            told: Mutex::new(Told {
                at: None,
                has_news: false,
            }),
        }
    }

    fn tell(&self) {
        self.0.version.fetch_add(1, Ordering::AcqRel);
        if let Some(window) = self.0.window.get() {
            window.wake();
        }
    }
}

/// Путь, который ищет одна работа. Пока он у неё в руках, его видят; отпустила — забывают.
pub(super) struct OwnPath {
    job: JobId,
    known: KnownPaths,
    told: Mutex<Told>,
}

struct Told {
    at: Option<Instant>,
    has_news: bool,
}

impl OwnPath {
    /// Нашёлся ещё один кадр. Первым всегда приходит кадр с рамкой: всё, что раньше него, — путь назад.
    pub fn add(&self, point: PathPoint) {
        let mut growing = self.known.growing();
        let Some(own) = growing.iter_mut().find(|own| own.job == self.job) else {
            return;
        };
        let seed = own.later.first();
        if seed.is_some_and(|seed| point.from < seed.from) {
            own.earlier.push(point);
        } else {
            own.later.push(point);
        }
        drop(growing);
        self.told().has_news = true;
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Рассказывает о найденном, если есть о чём и с прошлого раза прошло достаточно. Зовут то и дело, пока ищут, в том числе пока ждут: иначе последние находки перед
    /// остановкой так и остались бы нерассказанными.
    pub fn tell(&self) {
        let is_due = {
            let mut told = self.told();
            let now = Instant::now();
            let is_due = told
                .at
                .is_none_or(|at| now.duration_since(at) >= TELLS_EVERY);
            let is_due = is_due && told.has_news;
            if is_due {
                *told = Told {
                    at: Some(now),
                    has_news: false,
                };
            }
            is_due
        };
        if is_due {
            self.known.tell();
        }
    }

    /// Искать больше нечего.
    pub fn settle(&self) {
        let mut growing = self.known.growing();
        let own = growing.iter_mut().filter(|own| own.job == self.job);
        own.for_each(|own| own.is_settled = true);
    }

    /// Всё найденное, по порядку времени. `None` — ничего.
    pub fn path(&self) -> Option<MotionPath> {
        let growing = self.known.growing();
        growing.iter().find(|own| own.job == self.job)?.path()
    }
}

impl Drop for OwnPath {
    fn drop(&mut self) {
        self.known.growing().retain(|own| own.job != self.job);
        self.known.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ids::MediaId,
        mask::MaskVector,
        time::{Time, TimeSpan},
        tracking::{Outline, Pose, Trust},
    };

    fn sought(at: i64) -> Sought {
        Sought {
            source: MediaId::from_value(1),
            drawn_at: Time::from_ticks(at),
            outline: Outline {
                center: MaskVector::ZERO,
                size: MaskVector::new(0.2, 0.1),
                rotation: 0.0,
            },
            span: TimeSpan::new(Time::ZERO, Time::from_ticks(100)),
        }
    }

    fn point(at: i64) -> PathPoint {
        let pose = Pose {
            place: MaskVector::ZERO,
            scale: 1.0,
            rotation: 0.0,
        };
        PathPoint {
            from: Time::from_ticks(at),
            pose,
            surface: sought(at).outline.corners_at(&pose),
            is_surface_sure: true,
            trust: Trust::Sure,
        }
    }

    fn moments(points: &[PathPoint]) -> Vec<i64> {
        points.iter().map(|point| point.from.ticks()).collect()
    }

    /// Путь идёт от рамки вперёд, потом назад. Человек видит его по порядку времени, а программа дочитывает находки с того места, где остановилась, и ни одной не
    /// теряет. Кончилась работа — помнить нечего.
    #[test]
    fn a_growing_path_is_read_whole_and_in_pieces() {
        let known = KnownPaths::default();
        let (job, neighbour) = (JobId(7), JobId(8));
        let own = known.begin(job, sought(50));
        let other = known.begin(neighbour, sought(0));
        assert_eq!(known.path(&sought(50)), None, "ещё ни одного кадра");
        [50, 60, 70].into_iter().for_each(|at| own.add(point(at)));
        other.add(point(0));
        let first = known.found_by(job, 0, 2).unwrap();
        assert_eq!((first.count, moments(&first.points)), (3, vec![50, 60]));
        [40, 30].into_iter().for_each(|at| own.add(point(at)));
        let rest = known.found_by(job, 2, 100).unwrap();
        assert_eq!((rest.count, moments(&rest.points)), (5, vec![70, 40, 30]));
        let whole = known.path(&sought(50)).unwrap();
        assert_eq!(moments(whole.points()), [30, 40, 50, 60, 70]);
        assert_eq!(own.path(), Some(whole));
        assert!(known.found_by(job, 5, 100).unwrap().points.is_empty());
        drop(own);
        assert_eq!(known.path(&sought(50)), None);
        assert_eq!(known.found_by(job, 0, 100), None);
        assert_eq!(known.found_by(neighbour, 0, 100).unwrap().count, 1);
    }

    /// О каждом кадре не рассказывают, но и последние находки не теряются: о них скажут, как только выйдет срок.
    #[test]
    fn news_are_told_now_and_then_but_never_lost() {
        let known = KnownPaths::default();
        let own = known.begin(JobId(1), sought(0));
        own.tell();
        assert_eq!(known.version(), 0, "рассказывать нечего");
        own.add(point(0));
        own.tell();
        assert_eq!(known.version(), 1);
        for at in 1..50 {
            own.add(point(at));
            own.tell();
        }
        assert!(known.version() < 10, "{}", known.version());
        let before = known.version();
        std::thread::sleep(TELLS_EVERY);
        own.tell();
        own.tell();
        assert_eq!(known.version(), before + 1);
        drop(own);
        assert_eq!(known.version(), before + 2);
    }
}
