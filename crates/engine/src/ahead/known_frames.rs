//! Готовые кадры открытого монтажа: разбор на куски, что они стоят, что уже лежит на полках и что не вышло.
//!
//! Монтаж разбирают и цены читают в потоке планов, а окно лишь показывает ему, что на экране, и рассказывает, как шли кадры. Поэтому и на диск за готовыми кадрами окно не ходит.
use super::{
    AheadRules,
    frames::{
        FrameShelves, FramesPlan, FramesShelf, Learned, Montage, SeenVersion, Shown, Wish, plan,
    },
    planned::{Planned, Planning},
};
use crate::{
    frame_costs::{FrameCosts, Pace, SeenAs},
    model::project::Project,
};
use media_engine::{
    films::{FilmFormat, FilmStyle},
    playback::{PaceNews, Wake},
    stacks::{StackGrid, StackPrint, Survey},
    timeline::Timeline,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Столько кадров нужно увидеть, чтобы судить о куске.
const ENOUGH_FRAMES: usize = 15;
/// Сколько кадров куска может пропасть случайно.
const FORGIVEN: u64 = 2;

/// Где взять цены кадров на этой видеокарте. `None` — видеокарты нет, и готовить кадры не на чем.
pub type CostsOfCard = Arc<dyn Fn() -> Option<FrameCosts> + Send + Sync>;

/// Копия указывает на ту же память.
#[derive(Clone)]
pub struct KnownFrames {
    shelves: Arc<Mutex<FrameShelves>>,
    planned: Planned<Planner>,
    /// Просьбы об отрезках различают по номеру.
    last_asked: Arc<AtomicU64>,
}

/// Что на экране: монтаж документа, а не проба и не правка под мышью.
pub struct OnScreen<'a> {
    pub montage: &'a Arc<Timeline>,
    /// Документ этого монтажа, каким его видно.
    pub document: &'a Project,
    pub version: SeenVersion,
    pub shown: Shown,
}

impl KnownFrames {
    /// `costs` спрашивают в потоке планов: открыть видеокарту там можно.
    pub fn new(shelves: FrameShelves, costs: CostsOfCard) -> Self {
        let kept = Arc::new(Mutex::new(shelves));
        Self {
            planned: Planned::new(Planner::fresh(&kept, costs)),
            shelves: kept,
            last_asked: Arc::default(),
        }
    }

    /// Кадры программы, которая ничего не рисует впрок.
    pub fn absent() -> Self {
        Self::new(FrameShelves::absent(), Arc::new(|| None))
    }

    /// Кого звать, когда план монтажа на экране готов, пусть и прежний.
    pub fn calls(&self, wake: Wake) {
        self.planned.calls(wake);
    }

    pub fn shelves(&self) -> FrameShelves {
        lock(&self.shelves).clone()
    }

    /// Чего не хватает монтажу на экране. `None` — его там нет, или план ещё считают: судить по прежнему рано.
    pub fn settled(&self) -> Option<Arc<FramesPlan>> {
        self.planned.settled()
    }

    /// Какой монтаж планам показали последним и каким он был в окне. `None` — ещё никакого.
    pub fn last_shown(&self) -> Option<(SeenVersion, Shown)> {
        let about = self.planned.asked()?.about;
        Some((about.version, about.shown))
    }

    /// О монтаже какой версии говорит последний план. Пока не ответили ни разу — о той, о которой спросили: план тогда пуст.
    pub fn version_told(&self) -> Option<SeenVersion> {
        let question = self.planned.answered().or_else(|| self.planned.asked());
        question.map(|question| question.about.version)
    }

    /// О том ли монтаже последний план, который на экране: новый могли ещё не досчитать.
    pub fn is_of_shown(&self) -> bool {
        self.planned.is_of_shown()
    }

    /// Последний составленный план.
    pub fn plan(&self) -> Arc<FramesPlan> {
        self.planned.plan()
    }

    /// Чего не хватает этому монтажу. Спрашивает окно, в каждом кадре. `None` — на экране сейчас не документ, и прежний план ещё годится.
    pub fn seek(&self, seen: Option<OnScreen<'_>>, rules: &AheadRules, style: FilmStyle) {
        let known = self.planned.asked();
        let about = match (seen, known) {
            (Some(seen), known) => {
                let known = known.map(|asked| asked.about);
                let known = known.filter(|about| Arc::ptr_eq(&about.montage, seen.montage));
                Asked {
                    montage: Arc::clone(seen.montage),
                    // Тот же монтаж — тот же документ: второй раз его не снимают.
                    document: known
                        .map_or_else(|| Arc::new(seen.document.clone()), |about| about.document),
                    version: seen.version,
                    shown: seen.shown,
                }
            }
            (None, Some(known)) => known.about,
            (None, None) => return,
        };
        let shelves = self.shelves();
        // Мельче кадра монтажа ролики не показывают: их делали, пока хватало меньшего размера.
        let canvas = about.montage.canvas;
        let least = rules.frames.frame_size(canvas).width;
        shelves.playback.accept_from_width(least);
        shelves.originals.accept_from_width(canvas.width);
        self.planned.seek(Question {
            wish: Wish {
                rules: rules.frames,
                in_background: rules.in_background,
                style,
                shown: about.shown,
            },
            editions: editions_of(&shelves),
            shelves,
            about,
        });
    }

    /// Как шли кадры этого монтажа с прошлого раза. Говорят об этом много раз в секунду, и плана из-за этого никто не ждёт.
    pub fn learn(&self, montage: &Arc<Timeline>, pace: PaceNews, seen: SeenAs) {
        let played = Played {
            montage: Arc::clone(montage),
            pace,
            seen,
        };
        self.planned.mention(News::Played(Box::new(played)));
    }

    /// Показ кончился: замеры пора записать.
    pub fn rests(&self) {
        self.planned.mention(News::Rests);
    }

    /// Помощник закончил взвешивать эти куски: цены на диске, или их не будет.
    pub fn weighed(&self, parts: Vec<StackPrint>, seen: SeenAs) {
        self.planned.tell(News::Weighed(parts, seen));
    }

    /// Кусок лёг на диск: пишет его другой процесс, и полка о нём ещё не знает.
    pub fn arrived(&self, shelf: FramesShelf, print: StackPrint) {
        self.shelves().of(shelf).arrived(print);
        self.planned.tell(News::Arrived);
    }

    /// То же, но что именно легло, знает только помощник.
    pub fn look_at(&self, shelf: FramesShelf) {
        self.shelves().of(shelf).look_again();
        self.planned.tell(News::Arrived);
    }

    /// Готово то, из чего рисуют: улучшенный файл, маска, накидка. Кадр, который его ждал, теперь другой, и рисовать его уже можно.
    pub fn sources_arrived(&self) {
        self.planned.tell(News::SourcesArrived);
    }

    /// Недостающее пишут теперь так: прежний формат не дался, или выбрали другой. Зовёт служба: окно могли и свернуть.
    pub fn writes_with(&self, style: FilmStyle) {
        self.planned.asks_again(|asked| asked.wish.style = style);
    }

    /// Этим форматом кусок не вышел.
    pub fn lost(&self, print: StackPrint, format: FilmFormat) {
        self.planned.tell(News::Lost(print, format));
    }

    /// Попросили кадры этих кусков, пока жив ответ. На полосе над линейкой они ждут своей очереди, даже если успевают и сами.
    pub fn asks(&self, version: SeenVersion, parts: HashSet<i64>) -> AskedFrames {
        let number = self.last_asked.fetch_add(1, Ordering::Relaxed);
        let range = AskedRange {
            version,
            parts,
            prints: HashSet::new(),
        };
        self.planned.tell(News::Asked(number, range));
        AskedFrames {
            known: self.clone(),
            number,
        }
    }

    /// Эту полку чистили: и готовое на ней, и неудачи забываются. Читает папку.
    pub fn look_at_disk(&self, shelf: FramesShelf) {
        self.shelves().of(shelf).look_again();
        self.planned.tell(News::Afresh);
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        self.planned.forget();
        self.planned.tell(News::Closed);
    }

    /// Пока проверка держит этот замок, план не досчитывается: «пересчитывают прямо сейчас» длится, сколько ей нужно.
    #[cfg(any(test, feature = "test-support"))]
    pub fn planning_gate(&self) -> Arc<Mutex<()>> {
        self.planned.gate()
    }

    /// Дальше кадры лежат здесь, а цены берут отсюда: у проверки папка своя.
    #[cfg(any(test, feature = "test-support"))]
    pub fn moves_to(&self, shelves: FrameShelves, costs: CostsOfCard) {
        *lock(&self.shelves) = shelves;
        self.planned.replaces(Planner::fresh(&self.shelves, costs));
    }
}

/// Просьба об отрезке, пока её исполняют.
pub struct AskedFrames {
    known: KnownFrames,
    number: u64,
}

impl Drop for AskedFrames {
    fn drop(&mut self) {
        self.known.planned.tell(News::Unasked(self.number));
    }
}

/// Монтаж, о котором спросили.
#[derive(Clone)]
struct Asked {
    montage: Arc<Timeline>,
    document: Arc<Project>,
    version: SeenVersion,
    shown: Shown,
}

#[derive(Clone)]
struct Question {
    about: Asked,
    wish: Wish,
    shelves: FrameShelves,
    /// Которые по счёту перемены на полках.
    editions: [u64; 2],
}

fn editions_of(shelves: &FrameShelves) -> [u64; 2] {
    [shelves.playback.edition(), shelves.originals.edition()]
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.about.montage, &other.about.montage)
            && self.about.version == other.about.version
            && self.wish == other.wish
            && self.shelves == other.shelves
            && self.editions == other.editions
    }
}

struct Played {
    montage: Arc<Timeline>,
    pace: PaceNews,
    seen: SeenAs,
}

/// Отрезок, о котором попросили.
struct AskedRange {
    version: SeenVersion,
    parts: HashSet<i64>,
    /// Какими эти куски были, пока на экране стояла та самая версия. Правка в стороне их не меняет.
    prints: HashSet<StackPrint>,
}

enum News {
    Played(Box<Played>),
    /// Показ кончился.
    Rests,
    Weighed(Vec<StackPrint>, SeenAs),
    /// На полке прибавилось.
    Arrived,
    /// Прибавилось того, из чего рисуют.
    SourcesArrived,
    Lost(StackPrint, FilmFormat),
    Asked(u64, AskedRange),
    Unasked(u64),
    /// Кеш чистили.
    Afresh,
    /// Проект закрыли.
    Closed,
}

struct Planner {
    shelves: Arc<Mutex<FrameShelves>>,
    from: CostsOfCard,
    costs: Option<FrameCosts>,
    /// Монтаж, который разобран последним.
    surveyed: Option<(Arc<Timeline>, Arc<Survey>)>,
    /// С тех пор прибавилось того, из чего рисуют.
    is_overdue: bool,
    /// Разбор до последней правки.
    before: Option<Arc<Survey>>,
    /// Что было известно о кусках до правок, по номерам.
    paces: HashMap<i64, Pace>,
    /// Как монтаж показывали последним.
    seen: Option<SeenAs>,
    asked: HashMap<u64, AskedRange>,
    unweighed: HashSet<StackPrint>,
    failed: HashSet<(StackPrint, FilmFormat)>,
    /// Замеры проигрывания по кускам, пока их мало для вывода.
    played: HashMap<StackPrint, Vec<Duration>>,
    missed: HashMap<StackPrint, u64>,
    /// При каких переменах полок на них отметили нужное.
    marked_at: Option<[u64; 2]>,
}

impl Planner {
    fn fresh(
        shelves: &Arc<Mutex<FrameShelves>>,
        from: CostsOfCard,
    ) -> impl Fn() -> Self + Send + Sync + 'static {
        let shelves = Arc::clone(shelves);
        move || Self {
            shelves: Arc::clone(&shelves),
            from: Arc::clone(&from),
            costs: None,
            surveyed: None,
            is_overdue: false,
            before: None,
            paces: HashMap::new(),
            seen: None,
            asked: HashMap::new(),
            unweighed: HashSet::new(),
            failed: HashSet::new(),
            played: HashMap::new(),
            missed: HashMap::new(),
            marked_at: None,
        }
    }

    /// Разбирает монтаж, если он другой, а в прежнем — куски, которые ждали готового. `None` — спросили уже о следующем.
    fn survey(
        &mut self,
        montage: &Arc<Timeline>,
        is_stale: &dyn Fn() -> bool,
    ) -> Option<Arc<Survey>> {
        if let Some((known, survey)) = &mut self.surveyed
            && Arc::ptr_eq(known, montage)
        {
            // Правкой это не считают, и разбор до неё остаётся прежним.
            if std::mem::take(&mut self.is_overdue)
                && let Some(fresh) = survey.again(montage)
            {
                *survey = Arc::new(fresh);
                self.marked_at = None;
            }
            return Some(Arc::clone(survey));
        }
        let survey = Arc::new(Survey::until(montage, is_stale)?);
        self.is_overdue = false;
        self.remember_paces();
        let known = self
            .surveyed
            .replace((Arc::clone(montage), Arc::clone(&survey)));
        let known = known.map(|(_, survey)| survey);
        if known.as_ref() != Some(&survey) {
            self.before = known;
        }
        self.marked_at = None;
        Some(survey)
    }

    fn remember_paces(&mut self) {
        let (Some((_, survey)), Some(costs), Some(seen)) = (&self.surveyed, &self.costs, self.seen)
        else {
            return;
        };
        for part in &survey.parts {
            let pace = part.whole().and_then(|print| costs.of(print, seen));
            if let Some(pace) = pace {
                self.paces.insert(part.number, pace);
            }
        }
    }

    /// Отмечает на полках, какие ролики нужны этому монтажу, а какие ему больше не подойдут: по отметкам уборка решает, что выбросить первым.
    fn mark_needed(&mut self, shelves: &FrameShelves, survey: &Survey) {
        let editions = editions_of(shelves);
        if self.marked_at != Some(editions) {
            shelves.playback.keep_needed(survey);
            shelves.originals.keep_needed(survey);
            self.marked_at = Some(editions);
        }
    }

    /// Стали показывать иначе: что тяжёлым было, могло полегчать.
    fn is_shown(&mut self, seen: SeenAs) {
        let before = self.seen.replace(seen);
        if before.is_some_and(|before| before.footage != seen.footage) {
            self.paces.clear();
        }
    }

    /// Запоминает, как шли кадры. Ответ — стало ли о каком-нибудь куске известно новое.
    fn learn(&mut self, news: &Played) -> bool {
        self.is_shown(news.seen);
        let surveyed = self.surveyed.as_ref();
        // Пока новый монтаж разбирают, о старом судить поздно, а о новом рано.
        let surveyed = surveyed.filter(|(montage, _)| Arc::ptr_eq(montage, &news.montage));
        let (Some((montage, survey)), Some(costs)) = (surveyed, &mut self.costs) else {
            return false;
        };
        let grid = StackGrid::of(montage);
        let print_at = |at| {
            let (part, _) = grid.place(at);
            survey.parts.get(usize::try_from(part).ok()?)?.whole()
        };
        let mut is_news = false;
        let mut note = |print, pace| {
            let before = costs.of(print, news.seen);
            costs.played(print, news.seen, pace);
            is_news |= costs.of(print, news.seen) != before;
        };
        for cost in &news.pace.costs {
            let Some(print) = print_at(cost.at) else {
                continue;
            };
            let times = self.played.entry(print).or_default();
            times.push(cost.time);
            if times.len() >= ENOUGH_FRAMES {
                note(print, typical(times));
            }
        }
        for missed in &news.pace.missed {
            let Some(print) = print_at(missed.at) else {
                continue;
            };
            let count = self.missed.entry(print).or_default();
            *count += missed.frames;
            if *count > FORGIVEN {
                note(print, Pace::Stumbles);
            }
        }
        is_news
    }

    /// Показ кончился: замеры пора записать.
    fn save(&mut self) {
        self.played.clear();
        self.missed.clear();
        if let Some(costs) = &mut self.costs {
            costs.save_played();
        }
    }
}

impl Planning for Planner {
    type Question = Question;
    type Plan = FramesPlan;
    type News = News;

    const NAME: &'static str = "frames-plan";

    fn is_about(one: &Question, other: &Question) -> bool {
        Arc::ptr_eq(&one.about.montage, &other.about.montage)
    }

    fn overhear(&mut self, news: News) -> bool {
        match news {
            News::Played(played) => self.learn(&played),
            News::Rests => {
                self.save();
                false
            }
            other => {
                self.note(other);
                true
            }
        }
    }

    fn note(&mut self, news: News) {
        match news {
            News::Played(played) => drop(self.learn(&played)),
            News::Rests => self.save(),
            News::Weighed(parts, seen) => {
                let Some(costs) = &mut self.costs else {
                    return;
                };
                costs.refresh();
                let unknown = parts.into_iter();
                let unknown = unknown.filter(|print| costs.of(*print, seen).is_none());
                self.unweighed.extend(unknown);
            }
            // Считать заново велит уже сама новость.
            News::Arrived => {}
            News::SourcesArrived => self.is_overdue = true,
            News::Lost(print, format) => {
                self.failed.insert((print, format));
            }
            News::Asked(number, range) => {
                self.asked.insert(number, range);
            }
            News::Unasked(number) => {
                self.asked.remove(&number);
            }
            News::Afresh => {
                self.unweighed.clear();
                self.failed.clear();
            }
            News::Closed => {
                self.save();
                (self.surveyed, self.before) = (None, None);
                self.paces.clear();
                self.asked.clear();
                self.unweighed.clear();
                self.failed.clear();
                self.marked_at = None;
                let shelves = lock(&self.shelves).clone();
                // Ненужное другому монтажу не устарело, а просто чужое.
                shelves.playback.forget_montage();
                shelves.originals.forget_montage();
            }
        }
    }

    fn plan(&mut self, question: &Question, is_stale: &dyn Fn() -> bool) -> Option<FramesPlan> {
        let Question {
            about,
            wish,
            shelves,
            ..
        } = question;
        if self.costs.is_none() {
            self.costs = Some((self.from)()?);
        }
        let survey = self.survey(&about.montage, is_stale)?;
        self.is_shown(wish.shown.seen());
        self.mark_needed(shelves, &survey);
        for range in self.asked.values_mut() {
            if range.version == about.version {
                let parts = survey.parts.iter();
                let parts = parts.filter(|part| range.parts.contains(&part.number));
                range.prints = parts.filter_map(|part| part.whole()).collect();
            }
        }
        let asked = self.asked.values();
        let asked = asked.flat_map(|range| range.prints.iter().copied());
        let montage = Montage {
            version: about.version,
            document: &about.document,
            survey: &survey,
            before: self.before.as_deref(),
            grid: StackGrid::of(&about.montage),
            rate: about.montage.frame_rate,
            canvas: about.montage.canvas,
        };
        let learned = Learned {
            shelves,
            costs: self.costs.as_ref()?,
            paces: &self.paces,
            asked: &asked.collect(),
            unweighed: &self.unweighed,
            failed: &self.failed,
        };
        Some(plan(&montage, wish, &learned))
    }
}

/// Цена куска: не средняя, а та, в которую укладываются три кадра из четырёх.
fn typical(costs: &[Duration]) -> Pace {
    let mut sorted = costs.to_vec();
    sorted.sort_unstable();
    let place = (sorted.len() * 3 / 4).min(sorted.len().saturating_sub(1));
    Pace::Takes(sorted.get(place).map_or(0, |cost| cost.as_micros() as u64))
}

fn lock(shelves: &Mutex<FrameShelves>) -> MutexGuard<'_, FrameShelves> {
    // Перемены неделимы: упавший хозяин их не портит.
    shelves.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ahead::{
            frames::{FrameJob, FrameRules, FrameScale, Readiness, Verdict, WhichFrames},
            timeline_of,
        },
        frame_costs::Footage,
        model::{
            fixtures::{Fixture, FixtureId},
            ids::ClipId,
            knowledge::Knowledge,
        },
        shelves::Shelves,
        test_support::{DirectEdits as _, TempDir},
    };
    use media_engine::{
        films::FilmQuality,
        playback::{FrameCost, Missed},
        stacks::{OUTDATED_MARK, StackOrder},
        time::{MediaRange, MediaTime},
        timeline::PixelSize,
    };
    use protocol::{Revision, VariantId};
    use std::{
        path::PathBuf,
        sync::atomic::AtomicUsize,
        time::{Duration, Instant},
    };

    const CARD: &str = "test card";

    struct Bench {
        home: TempDir,
        known: KnownFrames,
        called: Arc<AtomicUsize>,
        film: Project,
        montage: Arc<Timeline>,
        revision: u64,
        footage: Footage,
    }

    impl Bench {
        /// Монтаж длиной больше трёх кусков, и рука в нём спокойна.
        fn new(name: &str) -> Self {
            let home = TempDir::new(name);
            let shelves = FrameShelves {
                playback: media_engine::stacks::StackShelf::open(home.path().join("frames")),
                originals: media_engine::stacks::StackShelf::open(home.path().join("originals")),
            };
            let costs = home.path().join("costs");
            let known = KnownFrames::new(
                shelves,
                Arc::new(move || Some(FrameCosts::within(costs.clone(), CARD))),
            );
            let called = Arc::<AtomicUsize>::default();
            let heard = Arc::clone(&called);
            known.calls(Arc::new(move || {
                heard.fetch_add(1, Ordering::SeqCst);
            }));
            let film = Fixture::load(FixtureId::MixedMedia).into_project();
            Self {
                montage: montage_of(&film),
                home,
                known,
                called,
                film,
                revision: 1,
                footage: Footage::Originals,
            }
        }

        fn version(&self) -> SeenVersion {
            SeenVersion {
                variant: VariantId(1),
                revision: Revision(self.revision),
                place: self.film.place(),
            }
        }

        fn shown(&self) -> Shown {
            Shown {
                size: PixelSize {
                    width: 1280,
                    height: 720,
                },
                footage: self.footage,
            }
        }

        fn seek(&self, which: WhichFrames) {
            let seen = OnScreen {
                montage: &self.montage,
                document: &self.film,
                version: self.version(),
                shown: self.shown(),
            };
            self.known
                .seek(Some(seen), &rules(which), FilmStyle::default());
        }

        /// План того, что на экране.
        fn plan(&self, which: WhichFrames) -> Arc<FramesPlan> {
            self.seek(which);
            self.settled()
        }

        fn settled(&self) -> Arc<FramesPlan> {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(plan) = self.known.settled() {
                    return plan;
                }
                assert!(Instant::now() < deadline, "плана так и нет");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// Номера кусков каждого дела, по порядку.
        fn order(&self, which: WhichFrames, at: f64) -> Vec<Vec<i64>> {
            let jobs = self.plan(which).in_order(MediaTime::from_secs_f64(at));
            let jobs = jobs.into_iter().map(|job| match job {
                FrameJob::Render(_, order) => vec![order.part],
                FrameJob::Weigh { parts, .. } => parts.into_iter().map(|(part, _)| part).collect(),
            });
            jobs.collect()
        }

        /// Помощник взвесил все куски: у каждого своя цена в миллисекундах, а о ком молчат, тот не вышел.
        fn weigh(&self, costs: &[(i64, u64)]) {
            let plan = self.plan(WhichFrames::WhatIsSlow);
            let mut helper = FrameCosts::within(self.home.path().join("costs"), CARD);
            let seen = self.shown().seen();
            for (part, cost) in costs {
                let print = plan.part(*part).unwrap().whole;
                helper.weighed(print, seen, Duration::from_millis(*cost));
            }
            helper.save_weighed();
            let parts = plan.within(whole()).map(|part| part.whole).collect();
            self.known.weighed(parts, seen);
        }

        /// Помощник дописал ролик.
        fn renders(&self, shelf: FramesShelf, order: &StackOrder) {
            let folder = self.film_of(shelf, order.print);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("film"), "film").unwrap();
            let (width, height) = (order.size.width, order.size.height);
            let about =
                format!(r#"{{"width":{width},"height":{height},"frames":90,"is_solid":true}}"#);
            std::fs::write(folder.join("about"), about).unwrap();
            self.known.arrived(shelf, order.print);
        }

        fn film_of(&self, shelf: FramesShelf, print: StackPrint) -> PathBuf {
            let shelf = match shelf {
                FramesShelf::Playback => "frames",
                FramesShelf::Originals => "originals",
            };
            let name = format!("{:016x}", print.number());
            self.home.path().join(shelf).join(name)
        }

        fn edits(&mut self, clip: ClipId, opacity: f32) {
            let mut style = self.film.clip(clip).unwrap().style().clone();
            style.opacity = opacity;
            let nothing = Knowledge::default();
            self.film.set_clip_style(clip, style, &nothing).unwrap();
            self.montage = montage_of(&self.film);
            self.revision += 1;
        }
    }

    fn montage_of(film: &Project) -> Arc<Timeline> {
        Arc::new(timeline_of(film, &Shelves::within("/nonexistent")).unwrap())
    }

    fn whole() -> MediaRange {
        MediaRange::new(MediaTime::ZERO, MediaTime::from_secs_f64(1000.0))
    }

    fn rules(which: WhichFrames) -> AheadRules {
        AheadRules {
            in_background: true,
            format: None,
            quality: FilmQuality::Balanced,
            frames: FrameRules {
                which,
                slow_percent: 70,
                scale: FrameScale::AsMontage,
            },
        }
    }

    fn renders(plan: &FramesPlan) -> Vec<StackOrder> {
        let jobs = plan.in_order(MediaTime::ZERO).into_iter();
        let jobs = jobs.map(|job| match job {
            FrameJob::Render(FramesShelf::Playback, order) => order,
            other => panic!("ждали кадров: {other:?}"),
        });
        jobs.collect()
    }

    /// Сперва узнают цену, рисуют только тяжёлое, а что не взвесилось — второй раз не спрашивают.
    #[test]
    fn only_what_is_slow_is_rendered() {
        let bench = Bench::new("known-frames-slow");
        let count = bench
            .plan(WhichFrames::WhatIsSlow)
            .count(Verdict::Unweighed) as i64;
        assert!(count >= 3, "монтаж слишком короток: {count}");
        let all: Vec<i64> = (0..count).collect();
        assert_eq!(
            bench.order(WhichFrames::WhatIsSlow, 0.0)[0],
            all[..all.len().min(8)]
        );
        // Кадр стоит не меньше 33 мс, и медленным он считается с 70 % этого времени.
        bench.weigh(&[(0, 5), (1, 90)]);
        assert_eq!(bench.order(WhichFrames::WhatIsSlow, 0.0), [[1]]);
        assert_eq!(
            bench.order(WhichFrames::OnlyAsked, 0.0),
            Vec::<Vec<i64>>::new()
        );
        assert_eq!(
            bench.order(WhichFrames::Nothing, 0.0),
            Vec::<Vec<i64>>::new()
        );
        let plan = bench.plan(WhichFrames::WhatIsSlow);
        let order = renders(&plan)[0];
        assert!(plan.still_wants(&FrameJob::Render(FramesShelf::Playback, order)));
        let strip = plan.readiness(Some((order.print, 0.5)));
        assert_eq!(strip[0].1, Readiness::Rendering(0.5));
        bench.renders(FramesShelf::Playback, &order);
        let plan = bench.plan(WhichFrames::WhatIsSlow);
        assert_eq!(plan.in_order(MediaTime::ZERO), []);
        assert_eq!(plan.readiness(None)[0].1, Readiness::Ready);
        assert_eq!(bench.plan(WhichFrames::Nothing).readiness(None), []);
    }

    /// Ближнее к плейхеду нужнее, а впереди него — нужнее, чем позади. Не вышло — тем же форматом не пробуют, пока кеш не почистят.
    #[test]
    fn what_is_near_the_playhead_goes_first() {
        let bench = Bench::new("known-frames-order");
        let parts = bench.order(WhichFrames::Everything, 4.0);
        assert_eq!(parts[..2], [vec![1], vec![2]]);
        assert_eq!(parts.last(), Some(&vec![0]));
        let first = renders(&bench.plan(WhichFrames::Everything))[0];
        bench.known.lost(first.print, first.style.format);
        assert_ne!(renders(&bench.settled())[0], first);
        bench.known.look_at_disk(FramesShelf::Playback);
        assert_eq!(renders(&bench.plan(WhichFrames::Everything))[0], first);
    }

    /// Правка портит только свои куски, а отмена находит прежние готовыми. Ненужное помечают: уборка выбросит его первым.
    #[test]
    fn an_edit_spoils_its_own_parts_only() {
        let mut bench = Bench::new("known-frames-edit");
        let orders = renders(&bench.plan(WhichFrames::Everything));
        for order in &orders {
            bench.renders(FramesShelf::Playback, order);
        }
        assert_eq!(
            bench.order(WhichFrames::Everything, 0.0),
            Vec::<Vec<i64>>::new()
        );
        let clip = bench.film.tracks()[0].clips()[0].id();
        let before = bench.film.clip(clip).unwrap().style().opacity;
        bench.edits(clip, 50.0);
        let changed = renders(&bench.plan(WhichFrames::Everything));
        assert!(!changed.is_empty() && changed.len() < orders.len());
        let part = usize::try_from(changed[0].part).unwrap();
        let mark = bench
            .film_of(FramesShelf::Playback, orders[part].print)
            .join(OUTDATED_MARK);
        assert!(mark.exists());
        bench.edits(clip, before);
        assert_eq!(
            bench.order(WhichFrames::Everything, 0.0),
            Vec::<Vec<i64>>::new()
        );
        assert!(!mark.exists(), "снова нужен");
        // Другому проекту эти ролики не устарели, а просто чужие.
        bench.known.forget_project();
        bench.film = Project::new(Default::default());
        bench.montage = montage_of(&bench.film);
        assert_eq!(
            bench.order(WhichFrames::Everything, 0.0),
            Vec::<Vec<i64>>::new()
        );
        assert!(!mark.exists());
    }

    /// Кадры, которые теряются на глазах, говорят сами за себя. А о мелочах, из-за которых ничего не меняется, никого не зовут.
    #[test]
    fn playback_itself_shows_what_is_slow() {
        let bench = Bench::new("known-frames-played");
        bench.weigh(&[(0, 5), (1, 5), (2, 5)]);
        bench.plan(WhichFrames::WhatIsSlow);
        let called = bench.called.load(Ordering::SeqCst);
        let seen = bench.shown().seen();
        let missed = |frames| PaceNews {
            costs: Vec::new(),
            missed: vec![Missed {
                at: MediaTime::from_secs_f64(7.0),
                frames,
            }],
        };
        bench.known.learn(&bench.montage, missed(1), seen);
        bench.known.rests();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(bench.called.load(Ordering::SeqCst), called);
        bench.known.learn(&bench.montage, missed(9), seen);
        let costs = (0..20).map(|number| FrameCost {
            at: MediaTime::from_secs_f64(f64::from(number) / 30.0),
            time: Duration::from_millis(80),
        });
        let slow = PaceNews {
            costs: costs.collect(),
            missed: Vec::new(),
        };
        bench.known.learn(&bench.montage, slow, seen);
        let deadline = Instant::now() + Duration::from_secs(20);
        while bench.known.plan().count(Verdict::Wanted) < 2 {
            assert!(Instant::now() < deadline, "замеров не услышали");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(bench.order(WhichFrames::WhatIsSlow, 0.0), [[0], [2]]);
        // Показ кончился, и об этом помнят после перезапуска.
        bench.known.rests();
        let print = bench.known.plan().part(2).unwrap().whole;
        let costs = || FrameCosts::within(bench.home.path().join("costs"), CARD);
        while costs().of(print, seen) != Some(Pace::Stumbles) {
            assert!(Instant::now() < deadline, "замеры не записаны");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Отрезок попросили: его куски ждут, хотя сами по себе никому не нужны. Правка в стороне просьбы не отменяет, и кончается она вместе с работой.
    #[test]
    fn asked_parts_wait_in_sight_while_somebody_makes_them() {
        let mut bench = Bench::new("known-frames-asked");
        bench.plan(WhichFrames::OnlyAsked);
        let asked = bench.known.asks(bench.version(), HashSet::from([1, 2]));
        assert_eq!(bench.order(WhichFrames::OnlyAsked, 0.0), [[1], [2]]);
        bench.revision += 1;
        assert_eq!(bench.order(WhichFrames::OnlyAsked, 0.0), [[1], [2]]);
        assert_eq!(bench.plan(WhichFrames::Nothing).count(Verdict::Wanted), 0);
        drop(asked);
        assert_eq!(
            bench.order(WhichFrames::OnlyAsked, 0.0),
            Vec::<Vec<i64>>::new()
        );
    }

    /// Проверка по исходникам рисует в полном размере и лучшим качеством, что бы ни стояло в настройках, и только свой отрезок.
    #[test]
    fn originals_are_rendered_for_their_range_only() {
        let bench = Bench::new("known-frames-originals");
        let range = MediaRange::new(MediaTime::from_secs_f64(3.5), MediaTime::from_secs_f64(6.5));
        let plan = bench.plan(WhichFrames::Nothing);
        let jobs = plan.originals_within(range);
        let [
            FrameJob::Render(FramesShelf::Originals, first),
            FrameJob::Render(_, second),
        ] = &jobs[..]
        else {
            panic!("ждали двух кусков: {jobs:?}");
        };
        assert_eq!((first.part, second.part), (1, 2));
        assert_eq!(first.style.quality, FilmQuality::High);
        assert_eq!(first.size, bench.montage.canvas);
        let first = *first;
        bench.renders(FramesShelf::Originals, &first);
        let plan = bench.plan(WhichFrames::Nothing);
        assert_eq!(plan.originals_within(range).len(), 1);
        let strip = plan.originals_readiness(range, Some((second.print, 0.25)));
        let strip: Vec<_> = strip.into_iter().map(|(_, state)| state).collect();
        assert_eq!(strip, [Readiness::Ready, Readiness::Rendering(0.25)]);
        assert_eq!(
            plan.count(Verdict::Ready),
            0,
            "обычному показу они не нужны"
        );
    }

    /// Видеокарты нет — готовить не на чем, и ждать ответа незачем.
    #[test]
    fn without_a_card_nothing_is_planned() {
        let bench = Bench::new("known-frames-no-card");
        bench
            .known
            .moves_to(FrameShelves::absent(), Arc::new(|| None));
        assert_eq!(*bench.plan(WhichFrames::Everything), FramesPlan::default());
    }
}
