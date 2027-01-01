//! Пути, которые ищут прямо сейчас: что уже найдено, пока предмета в документе ещё нет.
//!
//! Доля говорит, сколько осталось, а человеку важно другое: туда ли поехала рамка. Поэтому найденное видно до конца поиска. Лежит оно в памяти: спросить о нём
//! можно в каждом кадре, ни диска, ни замка ядра за этим нет. Путь держит сама работа, и кончилась она — помнить нечего.
use crate::model::tracking::{MotionPath, PathPoint, Pose};
use kernel::{ProjectTurn, Waker};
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

/// Поправленная рамка относительно первой: от неё трекер и отсчитывает найденное починкой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Repaired(pub Pose);

/// Кто ищет: работа, ветка и проект, для которых она это делает. Спрашивающий о другом проекте её не найдёт, хотя бы поток поиска ещё и не ушёл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seeker {
    pub job: JobId,
    pub variant: VariantId,
    /// `None` — работа не о проекте; у поиска такой не бывает.
    pub project: Option<ProjectTurn>,
}

struct Growing {
    seeker: Seeker,
    /// `None` — ищут новый предмет, и его рамка — первая.
    repaired: Option<Repaired>,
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

    /// Что уже нашла эта работа. `None` — ещё ни одного кадра или она ничего не ищет.
    pub fn path_of(&self, job: JobId) -> Option<MotionPath> {
        let growing = self.growing();
        growing.iter().find(|own| own.seeker.job == job)?.path()
    }

    /// Что он нашёл, начиная с находки номер `from`, но не больше стольких. Место отсчитано от первой рамки предмета, как в готовом пути. `None` — такая работа в
    /// этой ветке ничего не ищет: номер угадать легко, а видеть чужую ветку можно не всякому.
    pub(super) fn found_by(&self, seeker: Seeker, from: usize, most: usize) -> Option<Found> {
        let growing = self.growing();
        let own = growing.iter().find(|own| own.seeker == seeker)?;
        let points = own.in_order_found().skip(from).take(most);
        let counted = |point: &PathPoint| PathPoint {
            pose: own.repaired.map_or(point.pose, |Repaired(start)| {
                point.pose.counted_from(&start)
            }),
            ..*point
        };
        Some(Found {
            count: own.count(),
            points: points.map(counted).collect(),
        })
    }

    /// Работа берётся за поиск нового предмета.
    pub(super) fn begin(&self, seeker: Seeker) -> OwnPath {
        self.own(&mut self.growing(), seeker, None)
    }

    /// Работа берётся за починку.
    pub(super) fn begin_repair(&self, seeker: Seeker, repaired: Repaired) -> OwnPath {
        self.own(&mut self.growing(), seeker, Some(repaired))
    }

    fn own(
        &self,
        growing: &mut Vec<Growing>,
        seeker: Seeker,
        repaired: Option<Repaired>,
    ) -> OwnPath {
        growing.push(Growing {
            seeker,
            repaired,
            later: Vec::new(),
            earlier: Vec::new(),
        });
        OwnPath {
            seeker,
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
    seeker: Seeker,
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
        let Some(own) = growing.iter_mut().find(|own| own.seeker == self.seeker) else {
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

    /// Всё найденное, по порядку времени. `None` — ничего.
    pub fn path(&self) -> Option<MotionPath> {
        let growing = self.known.growing();
        growing.iter().find(|own| own.seeker == self.seeker)?.path()
    }
}

impl Drop for OwnPath {
    fn drop(&mut self) {
        self.known.growing().retain(|own| own.seeker != self.seeker);
        self.known.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        mask::MaskVector,
        time::Time,
        tracking::{Outline, Pose, Trust},
    };

    const fn outline() -> Outline {
        Outline {
            center: MaskVector::ZERO,
            size: MaskVector::new(0.2, 0.1),
            rotation: 0.0,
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
            surface: outline().corners_at(&pose),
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
        let of = |job| Seeker {
            job,
            variant: VariantId::MAIN,
            project: Some(ProjectTurn::FIRST),
        };
        let own = known.begin(of(job));
        let other = known.begin(of(neighbour));
        assert_eq!(known.path_of(job), None, "ещё ни одного кадра");
        [50, 60, 70].into_iter().for_each(|at| own.add(point(at)));
        other.add(point(0));
        let first = known.found_by(of(job), 0, 2).unwrap();
        assert_eq!((first.count, moments(&first.points)), (3, vec![50, 60]));
        [40, 30].into_iter().for_each(|at| own.add(point(at)));
        let rest = known.found_by(of(job), 2, 100).unwrap();
        assert_eq!((rest.count, moments(&rest.points)), (5, vec![70, 40, 30]));
        let whole = known.path_of(job).unwrap();
        assert_eq!(moments(whole.points()), [30, 40, 50, 60, 70]);
        assert_eq!(own.path(), Some(whole));
        assert!(known.found_by(of(job), 5, 100).unwrap().points.is_empty());
        let elsewhere = Seeker {
            variant: VariantId(2),
            ..of(job)
        };
        assert_eq!(known.found_by(elsewhere, 0, 100), None, "ветка другая");
        let later = Seeker {
            project: None,
            ..of(job)
        };
        assert_eq!(known.found_by(later, 0, 100), None, "проект другой");
        drop(own);
        assert_eq!(known.path_of(job), None);
        assert_eq!(known.found_by(of(job), 0, 100), None);
        assert_eq!(known.found_by(of(neighbour), 0, 100).unwrap().count, 1);
    }

    /// О каждом кадре не рассказывают, но и последние находки не теряются: о них скажут, как только выйдет срок.
    #[test]
    fn news_are_told_now_and_then_but_never_lost() {
        let known = KnownPaths::default();
        let own = known.begin(Seeker {
            job: JobId(1),
            variant: VariantId::MAIN,
            project: Some(ProjectTurn::FIRST),
        });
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
