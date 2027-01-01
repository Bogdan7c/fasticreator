//! Что помнят о физике, сохранённой файлом: ни диска, ни видеокарты здесь нет. Копия — о том же самом.
use super::{keep::Counting, waiting::Awaited};
use crate::engine::{ahead::KnownKept, solids::folder_beside};
use media_engine::playback::Wake;
use protocol::{Place, Refusal};
use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

#[derive(Clone, Default)]
pub struct KnownPhysics {
    /// Что лежит от монтажа на экране.
    pub kept: KnownKept,
    own: Arc<Own>,
}

#[derive(Default)]
struct Own {
    now: Mutex<Now>,
    /// Кого будить, когда проект переехал или его записали.
    keeper: OnceLock<Wake>,
}

#[derive(Default)]
struct Now {
    /// Какая доля файла готова. `None` — ничего не пишут.
    working: Option<f32>,
    /// Чего ждёт запись. `None` — ничего: её не просили или уже пишут.
    awaited: Option<Awaited>,
    /// Имена файлов, вместо которых записали новые: падение на бумаге у них то же, а силуэты или звук с тех пор другие.
    replaced: HashSet<OsString>,
    /// Имена файлов, которые записала эта программа, пока проект открыт.
    written: HashSet<OsString>,
    problem: Option<Problem>,
    trips: Vec<Trip>,
    /// Сколько было переездов.
    counted: u64,
    /// Сколько раз проект записали и после которой записи уже прибрали.
    saved: u64,
    tidied: u64,
}

/// Почему не вышло последнее, о чём просили.
struct Problem {
    /// О каком монтаже просили. `None` — обо всём проекте.
    about: Option<Place>,
    refusal: Refusal,
}

/// Физика осталась у прежнего файла проекта.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    /// Который это переезд по счёту: туда и обратно ездят не один раз.
    pub number: u64,
    /// Прежний файл проекта.
    pub project: PathBuf,
    /// Папка рядом с ним.
    pub from: PathBuf,
    pub to: PathBuf,
    pub start: Start,
}

/// Кто его начинает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Проект переехал только что: физика едет за ним сама.
    ByItself,
    /// О нём прочли в файле проекта: прошлый раз не довезли. Папка бывает и на чужом диске, поэтому без просьбы не начинают.
    WhenAsked,
}

/// Пока оно живо, окно показывает, что пишут.
pub(super) struct Working<'a>(&'a KnownPhysics);

impl KnownPhysics {
    fn now(&self) -> MutexGuard<'_, Now> {
        // Здесь только готовые значения: упавший хозяин их не портит.
        self.own.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кого будить, когда узнали новое.
    pub fn calls(&self, wake: Wake) {
        // Служба, которая возит файлы, у программы одна.
        let _ = self.own.keeper.set(wake);
    }

    fn call(&self) {
        if let Some(wake) = self.own.keeper.get() {
            wake();
        }
    }

    pub fn working(&self) -> Option<f32> {
        self.now().working
    }

    /// Чего ждёт запись и сколько этого уже готово.
    pub fn awaited(&self) -> Option<Awaited> {
        self.now().awaited
    }

    /// Файл на месте. `others` — остальные с тем же падением на бумаге: те из них, что записали здесь же, он заменил, и уйдут они после записи проекта, как и всё лишнее. Чужие могли посчитать на
    /// другом компьютере, и там они, может быть, нужны.
    pub(super) fn stands(&self, file: &Path, counting: Counting, others: &[PathBuf]) {
        let Some(name) = file.file_name() else {
            return;
        };
        let mut now = self.now();
        let others = others.iter().filter_map(|own| own.file_name());
        let former: Vec<_> = others.filter(|own| now.written.contains(*own)).collect();
        now.replaced
            .extend(former.into_iter().map(ToOwned::to_owned));
        // К прежнему могли и вернуться: теперь нужен он.
        now.replaced.remove(name);
        if counting == Counting::DoneNow {
            now.written.insert(name.to_owned());
        }
    }

    pub(super) fn replaced(&self) -> HashSet<OsString> {
        self.now().replaced.clone()
    }

    /// Почему не вышло последнее, о чём просили. Беда другого монтажа к этому не относится: и ответ на неё здесь был бы не о том.
    pub fn problem_of(&self, montage: &Place) -> Option<Refusal> {
        let now = self.now();
        let problem = now.problem.as_ref()?;
        let is_about = problem.about.as_ref().is_none_or(|about| about == montage);
        is_about.then(|| problem.refusal.clone())
    }

    /// То же, о чём бы ни просили.
    #[cfg(test)]
    pub fn problem(&self) -> Option<Refusal> {
        Some(self.now().problem.as_ref()?.refusal.clone())
    }

    pub(super) fn begins(&self) -> Working<'_> {
        let mut now = self.now();
        now.problem = None;
        now.working = Some(0.0);
        Working(self)
    }

    /// Чем кончилось то, о чём просили. `about` — какой монтаж назвали.
    pub(super) fn ended<T>(&self, about: Option<&Place>, outcome: &Result<T, Refusal>) {
        self.now().problem = outcome.as_ref().err().map(|refusal| Problem {
            about: about.cloned(),
            refusal: refusal.clone(),
        });
    }

    /// Открыли другой проект: прежняя беда не о нём.
    pub fn forget_problem(&self) {
        self.now().problem = None;
    }

    /// Всё, что дальше спросят, — о другом проекте. Доля записи прежнего больше не растёт: её работе велено уйти, а новая начнётся только после неё.
    pub(in crate::session::services::ahead) fn forget_project(&self) {
        self.kept.forget_project();
        let mut now = self.now();
        now.problem = None;
        now.working = None;
        now.awaited = None;
        now.replaced.clear();
        now.written.clear();
    }

    /// Открыли проект из файла `file`. `left_at` — прежние файлы проекта, от которых физика ещё не доехала: так записано в нём самом. Диска здесь нет.
    pub fn opens(&self, file: Option<&Path>, left_at: &[PathBuf]) {
        let mut now = self.now();
        now.trips.clear();
        now.tidied = now.saved;
        let Some(file) = file else {
            return;
        };
        for from in left_at {
            now.departs(from, folder_beside(file), Start::WhenAsked);
        }
    }

    /// Проект теперь живёт в файле `to`, а жил в `from`. Диска здесь нет: зовёт это тот, кто проект сохранил.
    pub fn has_moved(&self, from: &Path, to: &Path) {
        let to = folder_beside(to);
        if folder_beside(from) == to {
            return;
        }
        {
            let mut now = self.now();
            // Недовезённое едет дальше прямо со своего места: туда, где проект был между делом, писать больше не нам.
            for trip in std::mem::take(&mut now.trips) {
                if trip.from != to {
                    now.departs(&trip.project, to.clone(), trip.start);
                }
            }
            now.departs(from, to, Start::ByItself);
        }
        self.call();
    }

    /// Проект записан: теперь видно, что рядом с ним лишнее.
    pub fn is_saved(&self) {
        self.now().saved += 1;
        self.call();
    }

    /// После которой записи ещё не прибирали.
    pub(super) fn untidied(&self) -> Option<u64> {
        let now = self.now();
        (now.saved > now.tidied).then_some(now.saved)
    }

    pub(super) fn is_tidied(&self, saved: u64) {
        let mut now = self.now();
        now.tidied = now.tidied.max(saved);
    }

    /// Ждёт ли что-нибудь, за что берутся сами.
    #[cfg(test)]
    pub fn has_errands(&self) -> bool {
        let trips = self.trips();
        self.untidied().is_some() || trips.iter().any(|trip| trip.start == Start::ByItself)
    }

    /// Переезды, которых ещё не было.
    pub fn trips(&self) -> Vec<Trip> {
        self.now().trips.clone()
    }

    pub(super) fn has_arrived(&self, trip: &Trip) {
        self.now().trips.retain(|own| own != trip);
    }
}

impl Now {
    fn departs(&mut self, project: &Path, to: PathBuf, start: Start) {
        let from = folder_beside(project);
        if from == to || self.trips.iter().any(|own| own.from == from) {
            return;
        }
        self.counted += 1;
        self.trips.push(Trip {
            number: self.counted,
            project: project.to_owned(),
            from,
            to,
            start,
        });
    }
}

impl Working<'_> {
    /// Ждёт вот этого. `None` — всё на месте, и начали писать.
    pub fn waits_for(&self, awaited: Option<Awaited>) {
        let mut now = self.0.now();
        // Проект мог смениться: о новом эта работа не говорит.
        if now.working.is_some() {
            now.awaited = awaited;
        }
    }

    pub fn did(&self, share: f32) {
        if let Some(known) = &mut self.0.now().working {
            *known = share;
        }
    }
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now();
        now.working = None;
        now.awaited = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Открыли другой проект: недописанное и беда прежнего о нём не говорят, а опоздавшая доля не возвращается.
    #[test]
    fn a_new_project_does_not_see_the_former_writing() {
        let known = KnownPhysics::default();
        let writing = known.begins();
        writing.did(0.5);
        known.forget_project();
        writing.did(0.9);
        assert_eq!(known.working(), None);
        assert!(known.problem().is_none());
    }

    /// Первый переезд не удался, а проект сохранили ещё раз: физику везут прямо с первого места, и второе её не дожидается. Вернулись на прежнее место — везти оттуда нечего.
    #[test]
    fn an_unfinished_trip_goes_on_from_where_it_began() {
        let known = KnownPhysics::default();
        let [one, two, three] = ["/a/one.x", "/a/two.x", "/b/three.x"].map(Path::new);
        known.has_moved(one, two);
        known.has_moved(two, three);
        let trips = |known: &KnownPhysics| -> Vec<(PathBuf, PathBuf)> {
            let trips = known.trips().into_iter();
            trips.map(|trip| (trip.from, trip.to)).collect()
        };
        let [first, second, third] = [one, two, three].map(folder_beside);
        let expected = [
            (first.clone(), third.clone()),
            (second.clone(), third.clone()),
        ];
        assert_eq!(trips(&known), expected);
        known.has_moved(three, one);
        assert_eq!(trips(&known), [(second, first.clone()), (third, first)]);

        // Открыли проект, в файле которого о недовезённом записано: сам он в дорогу не пускается.
        known.opens(Some(two), &[one.to_owned()]);
        let [trip] = &known.trips()[..] else {
            panic!("переезд один");
        };
        assert_eq!(trip.start, Start::WhenAsked);
        known.opens(None, &[]);
        assert!(known.trips().is_empty());
    }
}
