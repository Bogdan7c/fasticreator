//! Лёгкие копии открытого монтажа: полка, план и всё, что не вышло.
use super::{
    planned::{Planned, Planning},
    proxies::{ProxyPlan, ProxyRules, Troubles, plan},
};
use crate::{
    file_paces::FilePaces, format_trials::FormatTrials, helper_channel::HelperFailure,
    shelves::proxy_shelf,
};
use media_engine::{
    films::{FilmFormat, FilmRecipe},
    playback::Wake,
    proxies::{ProxyPart, ProxyScale, ProxyShelf},
    timeline::Timeline,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::Receiver},
};

/// Что записано об этой видеокарте: какие форматы ей даются и с каким трудом разбираются файлы.
pub struct CardNotes {
    pub trials: FormatTrials,
    pub paces: FilePaces,
}

impl CardNotes {
    /// Записи этой программы о той видеокарте, о которой таблица.
    pub fn beside(trials: FormatTrials) -> Self {
        Self {
            paces: FilePaces::of_card(trials.card()),
            trials,
        }
    }
}

/// Где взять записи. Служба без окна открывает видеокарту поздно, и спрашивают о ней, только когда есть что считать.
pub type NotesOfCard = Arc<dyn Fn() -> Option<CardNotes> + Send + Sync>;

/// Копия указывает на ту же память.
#[derive(Clone)]
pub struct KnownProxies {
    kept: Arc<Mutex<Kept>>,
    planned: Planned<Planner>,
}

struct Kept {
    shelf: ProxyShelf,
    /// С какими форматами справилась видеокарта. Кладёт их сюда поток планов.
    trials: Option<FormatTrials>,
    /// Лучший из форматов по слову службы. Оно одно на всех, кто спрашивает: разные ответы отменяли бы друг друга без конца.
    best: Option<FilmFormat>,
    /// Последняя неудача, о которой человеку ещё не сказали.
    loss: Option<Loss>,
}

impl Kept {
    /// Пока служба молчит или её нет, отвечают сами пробы.
    fn best_format(&self) -> Option<FilmFormat> {
        self.best
            .or_else(|| self.trials.as_ref().map(FormatTrials::best))
    }
}

/// Копия, которая не вышла.
#[derive(Debug, Clone, PartialEq)]
pub struct Loss {
    pub recipe: FilmRecipe,
    pub why: HelperFailure,
}

impl KnownProxies {
    /// `notes` спрашивают в потоке планов: открыть видеокарту там можно.
    pub fn new(shelf: ProxyShelf, notes: NotesOfCard) -> Self {
        let kept = Arc::new(Mutex::new(Kept {
            shelf,
            trials: None,
            best: None,
            loss: None,
        }));
        let planned = Planned::new(Planner::fresh(&kept, notes));
        Self { kept, planned }
    }

    /// Копии программы, которая ничего не считает: ни одному монтажу они не нужны.
    pub fn absent() -> Self {
        // Размер назовёт первый же вопрос.
        let scale = ProxyScale::LongSide(0);
        let shelf = ProxyShelf::open("/nonexistent".into(), scale);
        Self::new(shelf, Arc::new(|| None))
    }

    /// Копии этой программы. `scale` — какими их просят в начале: дальше это скажет каждый вопрос.
    pub fn of_system(scale: ProxyScale, notes: NotesOfCard) -> Self {
        Self::new(proxy_shelf(scale), notes)
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        lock(&self.kept)
    }

    /// Кого звать, когда план монтажа на экране готов, пусть и прежний.
    pub fn calls(&self, wake: Wake) {
        self.planned.calls(wake);
    }

    /// Полка копий, какими их просят сейчас.
    pub fn shelf(&self) -> ProxyShelf {
        self.kept().shelf.clone()
    }

    /// Чего не хватает монтажу на экране. `None` — его там нет, и готовить копии самим не для кого.
    pub fn of_shown(&self) -> Option<Arc<ProxyPlan>> {
        self.planned.of_shown()
    }

    /// То же, но `None`, пока считают: за новое берутся только по досчитанному.
    pub fn settled_of_shown(&self) -> Option<Arc<ProxyPlan>> {
        self.planned.settled_of_shown()
    }

    /// О том ли монтаже последний план, который на экране: новый могли ещё не досчитать.
    pub fn is_of_shown(&self) -> bool {
        self.planned.is_of_shown()
    }

    /// Последний составленный план, о каком бы монтаже ни спрашивали.
    pub fn plan(&self) -> Arc<ProxyPlan> {
        self.planned.plan()
    }

    /// То же, но `None`, пока считают: судить по прежнему рано.
    pub fn settled(&self) -> Option<Arc<ProxyPlan>> {
        self.planned.settled()
    }

    /// Чего не хватает этому монтажу. Спрашивает окно, в каждом кадре. `None` — на экране сейчас не документ, и прежний план ещё годится.
    pub fn seek(&self, montage: Option<&Arc<Timeline>>, rules: &ProxyRules) {
        let known = || self.planned.asked().map(|asked| asked.montage);
        if let Some(montage) = montage.cloned().or_else(known) {
            self.planned.seek(self.question(montage, rules));
        }
    }

    /// То же о монтаже, которого на экране нет: ответ придёт один раз. Не пришёл — видеокарты нет.
    pub fn plan_of(&self, montage: Arc<Timeline>, rules: &ProxyRules) -> Receiver<Arc<ProxyPlan>> {
        self.planned.ask_once(self.question(montage, rules))
    }

    /// Что вышло по [`plan_of`](Self::plan_of): без окна чтения рассказывают об этом. Зовут, убедившись, что проект тот же.
    pub fn planned(&self, plan: &Arc<ProxyPlan>) {
        self.planned.shows_unasked(plan);
    }

    fn question(&self, montage: Arc<Timeline>, rules: &ProxyRules) -> Question {
        let mut kept = self.kept();
        if kept.shelf.look() != rules.scale {
            // Копии другого размера лежат на той же полке отдельно.
            kept.shelf = kept.shelf.with_look(rules.scale);
        }
        Question {
            montage,
            rules: rules.clone(),
            edition: kept.shelf.edition(),
            shelf: kept.shelf.clone(),
            best: kept.best_format(),
        }
    }

    /// Помощник померил файл. Ответа нет — второй раз не спрашивают.
    pub fn weighed(&self, source: &Path) {
        self.planned.tell(News::Weighed(source.to_owned()));
    }

    pub fn arrived(&self, part: &ProxyPart) {
        self.shelf().arrived(part);
        // План пересчитают сразу: от готового зависит следующее дело, а кадра окна можно и не дождаться.
        let is_shown = self
            .planned
            .asks_again(|asked| asked.edition = asked.shelf.edition());
        if !is_shown {
            self.planned.call();
        }
    }

    /// Лучший из форматов видеокарты теперь этот. Зовёт служба: окно могли и свернуть.
    pub fn writes_with(&self, best: FilmFormat) {
        self.kept().best = Some(best);
        self.planned.asks_again(|asked| asked.best = Some(best));
    }

    pub fn lost(&self, part: ProxyPart, recipe: FilmRecipe, why: HelperFailure) {
        self.kept().loss = Some(Loss {
            recipe: recipe.clone(),
            why,
        });
        self.planned.tell(News::Lost(part, recipe));
    }

    /// Неудача, о которой человеку ещё не сказали. Второй раз её не отдают.
    pub fn take_loss(&self) -> Option<Loss> {
        self.kept().loss.take()
    }

    /// С полки убрали лишнее: что на ней осталось, смотрят заново. Неудачи помнят дальше.
    pub fn look_again(&self) {
        self.shelf().look_again();
        self.planned
            .asks_again(|asked| asked.edition = asked.shelf.edition());
    }

    /// Файл переписали под прежним именем: копии, замер и неудачи прежнего к нему не относятся.
    pub fn file_is_replaced(&self, source: &Path) {
        self.look_again();
        self.planned.tell(News::Replaced(source.to_owned()));
    }

    /// Кеш чистили: и копии, и неудачи забываются.
    pub fn look_at_disk(&self) {
        self.shelf().look_again();
        self.planned.tell(News::Afresh);
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        self.planned.forget();
        self.planned.tell(News::Closed);
        self.kept().loss = None;
    }

    /// Дальше копии лежат здесь, а записи берут отсюда: у проверки папка своя.
    #[cfg(any(test, feature = "test-support"))]
    pub fn moves_to(&self, shelf: ProxyShelf, notes: NotesOfCard) {
        self.kept().shelf = shelf;
        self.planned.replaces(Planner::fresh(&self.kept, notes));
    }
}

#[derive(Clone)]
struct Question {
    montage: Arc<Timeline>,
    rules: ProxyRules,
    shelf: ProxyShelf,
    /// Которая по счёту перемена на полке.
    edition: u64,
    /// Лучший из форматов видеокарты: меняется он с каждой пробой.
    best: Option<FilmFormat>,
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.montage, &other.montage)
            && self.rules == other.rules
            && self.shelf == other.shelf
            && self.edition == other.edition
            && self.best == other.best
    }
}

enum News {
    /// Файл померили: ответ на диске, или его не будет.
    Weighed(PathBuf),
    Lost(ProxyPart, FilmRecipe),
    /// Под этим именем теперь другой файл.
    Replaced(PathBuf),
    /// Кеш чистили.
    Afresh,
    /// Проект закрыли.
    Closed,
}

struct Planner {
    kept: Arc<Mutex<Kept>>,
    notes: NotesOfCard,
    card: Option<CardNotes>,
    troubles: Troubles,
}

impl Planner {
    fn fresh(
        kept: &Arc<Mutex<Kept>>,
        notes: NotesOfCard,
    ) -> impl Fn() -> Self + Send + Sync + 'static {
        let kept = Arc::clone(kept);
        move || Self {
            kept: Arc::clone(&kept),
            notes: Arc::clone(&notes),
            card: None,
            troubles: Troubles::default(),
        }
    }

    /// Записи о видеокарте. `None` — её нет.
    fn card(&mut self) -> Option<&mut CardNotes> {
        if self.card.is_none() {
            let card = (self.notes)()?;
            lock(&self.kept).trials = Some(card.trials.clone());
            self.card = Some(card);
        }
        self.card.as_mut()
    }
}

impl Planning for Planner {
    type Question = Question;
    type Plan = ProxyPlan;
    type News = News;

    const NAME: &'static str = "proxy-plan";

    fn is_about(one: &Question, other: &Question) -> bool {
        Arc::ptr_eq(&one.montage, &other.montage)
    }

    fn note(&mut self, news: News) {
        match news {
            News::Weighed(source) => {
                let Some(card) = &mut self.card else {
                    return;
                };
                card.paces.refresh(&source);
                if card.paces.of(&source).is_none() {
                    self.troubles.not_weighed(source);
                }
            }
            News::Lost(part, recipe) => self.troubles.lost(part, recipe),
            News::Replaced(source) => {
                self.troubles.forget_file(&source);
                if let Some(card) = &mut self.card {
                    card.paces.refresh(&source);
                }
            }
            // Причину могли и устранить: в другом проекте с тем же файлом пробуют снова.
            News::Closed => self.troubles = Troubles::default(),
            News::Afresh => {
                self.troubles = Troubles::default();
                if let Some(card) = &mut self.card {
                    card.paces.forget();
                }
            }
        }
    }

    fn plan(&mut self, question: &Question, _: &dyn Fn() -> bool) -> Option<ProxyPlan> {
        let Question {
            montage,
            rules,
            shelf,
            ..
        } = question;
        let footage = montage.footage();
        if footage.is_empty() || !rules.in_use {
            // Ради такого видеокарту не открывают.
            return Some(ProxyPlan::default());
        }
        self.card()?;
        let card = self.card.as_mut()?;
        let how = (shelf, rules.writing.recipe(&card.trials));
        Some(plan(&footage, rules, how, &mut card.paces, &self.troubles))
    }
}

fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    // Перемены в памяти неделимы: упавший хозяин её не портит.
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ahead::{
            proxies::{ProxyFiles, ProxyJob, ProxyWriting},
            timeline_of,
        },
        file_paces::FileNote,
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            project::{ClipSpec, Project, Speed, TrackKind},
            time::{Time, TimeRange},
        },
        shelves::Shelves,
        test_support::{DirectEdits as _, TempDir},
    };
    use media_engine::{
        proxies::{FilePace, ProxyScale},
        time::MediaTime,
    };
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, Instant},
    };

    struct Bench {
        home: TempDir,
        known: KnownProxies,
        called: Arc<AtomicUsize>,
        file: PathBuf,
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let home = TempDir::new(name);
            let file = home.path().join("clip.mov");
            std::fs::write(&file, "video").unwrap();
            let shelf = ProxyShelf::open(home.path().join("proxies"), rules().scale);
            let (trials, paces) = (home.path().join("trials"), home.path().join("paces"));
            let notes: NotesOfCard = Arc::new(move || {
                Some(CardNotes {
                    trials: FormatTrials::within(trials.clone(), "card"),
                    paces: FilePaces::within(paces.clone(), "card"),
                })
            });
            let known = KnownProxies::new(shelf, notes);
            let called = Arc::<AtomicUsize>::default();
            let heard = Arc::clone(&called);
            known.calls(Arc::new(move || {
                heard.fetch_add(1, Ordering::SeqCst);
            }));
            Self {
                home,
                known,
                called,
                file,
            }
        }

        /// Монтаж из пяти секунд этого файла.
        fn project(&self) -> Project {
            let mut project = Project::new(Default::default());
            let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(5.0).unwrap()).unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new("clip.mov", streams, range.end());
            let source = source.with_path(self.file.to_str().unwrap());
            let media = project.add_source(source).unwrap();
            let track = project.add_track(TrackKind::Video, "V1");
            let clip = ClipSpec::media("clip", media, range, Time::ZERO, Speed::NORMAL);
            project.add_clip(track, clip).unwrap();
            project
        }

        fn montage(&self) -> Arc<Timeline> {
            Arc::new(timeline_of(&self.project(), &Shelves::within("/nonexistent")).unwrap())
        }

        fn until(&self, what: &str, is_so: impl Fn(&ProxyPlan) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !is_so(&self.known.plan()) {
                assert!(Instant::now() < deadline, "не дождались: {what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn jobs(&self) -> Vec<ProxyJob> {
            self.known.plan().in_order(MediaTime::ZERO)
        }

        fn weigh(&self) {
            let mut paces = FilePaces::within(self.home.path().join("paces"), "card");
            let pace = FilePace {
                takes: Duration::from_millis(30),
                frame: Duration::from_millis(40),
            };
            paces.remember(&self.file, FileNote::Takes(pace)).unwrap();
            self.known.weighed(&self.file);
        }
    }

    fn rules() -> ProxyRules {
        ProxyRules {
            in_use: true,
            files: ProxyFiles::Heavy,
            footage_share: 0.5,
            scale: ProxyScale::LongSide(640),
            writing: ProxyWriting {
                coder: None,
                rate: FilmRecipe::default().rate,
                key_every: 1,
                options: String::new(),
            },
            always: Vec::new(),
            never: Vec::new(),
        }
    }

    /// Файл меряют, потом пишут копию; о каждой перемене плана зовут, а о том же самом второй раз не считают.
    #[test]
    fn a_plan_follows_what_is_learned() {
        let bench = Bench::new("known-proxies");
        let montage = bench.montage();
        assert_eq!(bench.known.of_shown(), None);
        bench.known.seek(Some(&montage), &rules());
        assert_eq!(bench.known.settled(), None, "ещё считают");
        bench.until("плана", |plan| *plan != ProxyPlan::default());
        assert!(matches!(bench.jobs()[..], [ProxyJob::Weigh { .. }]));
        bench.weigh();
        bench.until("замера", |plan| plan.progress().is_some());
        let [ProxyJob::Make { part, .. }] = &bench.jobs()[..] else {
            panic!("ждали одной копии: {:?}", bench.jobs());
        };
        bench.known.shelf().keep_unmade(part).unwrap();
        bench.known.arrived(part);
        // Окно молчит, а план всё равно новый.
        bench.until("готового", |plan| {
            plan.in_order(MediaTime::ZERO).is_empty()
        });
        assert_eq!(bench.called.load(Ordering::SeqCst), 3, "по разу на план");
        // Первый вопрос задали раньше, чем узнали видеокарту: вопрос теперь другой, и отвечают на него ещё раз, но только один.
        for _ in 0..2 {
            bench.known.seek(None, &rules());
            bench.known.seek(Some(&montage), &rules());
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(bench.called.load(Ordering::SeqCst), 4);
        }
        assert_eq!(bench.known.settled(), bench.known.of_shown());
    }

    /// Не вышло — тем же рецептом больше не просят, а другим просят снова. Почистили кеш — забывают и это.
    #[test]
    fn a_lost_copy_is_asked_for_only_when_it_is_written_differently() {
        let bench = Bench::new("lost-proxies");
        bench.known.seek(Some(&bench.montage()), &rules());
        bench.until("плана", |plan| *plan != ProxyPlan::default());
        bench.weigh();
        bench.until("замера", |plan| plan.progress().is_some());
        let [ProxyJob::Make { part, recipe }] = &bench.jobs()[..] else {
            panic!("ждали одной копии");
        };
        let why = HelperFailure::from("No space".to_owned());
        bench.known.lost(part.clone(), recipe.clone(), why.clone());
        let loss = bench.known.take_loss().unwrap();
        assert_eq!((&loss.recipe, &loss.why), (recipe, &why));
        assert_eq!(bench.known.take_loss(), None, "говорят один раз");
        bench.until("неудачи", |plan| *plan == ProxyPlan::default());
        let mut other = rules();
        other.writing.key_every = 9;
        bench.known.seek(None, &other);
        bench.until("другого рецепта", |plan| {
            plan.progress().is_some()
        });
        bench.known.seek(None, &rules());
        bench.until("прежнего рецепта", |plan| {
            *plan == ProxyPlan::default()
        });
        bench.known.look_at_disk();
        bench.until("чистого кеша", |plan| plan.progress().is_some());
    }

    /// Файл переписали под прежним именем: его меряют и копируют заново, даже если прежний не дался, а готовая копия прежнего ему не подходит.
    #[test]
    fn a_rewritten_file_starts_over() {
        let bench = Bench::new("rewritten-proxies");
        bench.known.seek(Some(&bench.montage()), &rules());
        bench.until("плана", |plan| *plan != ProxyPlan::default());
        bench.weigh();
        bench.until("замера", |plan| plan.progress().is_some());
        let [ProxyJob::Make { part, recipe }] = &bench.jobs()[..] else {
            panic!("ждали одной копии");
        };
        bench.known.shelf().keep_unmade(part).unwrap();
        bench.known.arrived(part);
        bench.until("готового", |plan| {
            plan.in_order(MediaTime::ZERO).is_empty()
        });
        let is_weighed_again = |plan: &ProxyPlan| {
            let jobs = plan.in_order(MediaTime::ZERO);
            matches!(jobs[..], [ProxyJob::Weigh { .. }])
        };
        std::fs::write(&bench.file, "another video").unwrap();
        bench.known.file_is_replaced(&bench.file);
        bench.until("нового замера", is_weighed_again);
        // Теперь не дался и он: о следующем это не говорит ничего.
        bench.known.weighed(&bench.file);
        bench.until("отказа", |plan| *plan == ProxyPlan::default());
        let why = HelperFailure::from("Broken".to_owned());
        bench.known.lost(part.clone(), recipe.clone(), why);
        std::fs::write(&bench.file, "the third video").unwrap();
        bench.known.file_is_replaced(&bench.file);
        bench.until("третьего замера", is_weighed_again);
        bench.weigh();
        bench.until("третьей копии", |plan| {
            matches!(plan.in_order(MediaTime::ZERO)[..], [ProxyJob::Make { .. }])
        });
    }

    /// Открыли другой проект — прежний монтаж ничего больше не просит, даже если его как раз считали. Копии выключили — и диск никто не трогает.
    #[test]
    fn a_closed_project_asks_for_nothing() {
        let bench = Bench::new("closed-proxies");
        bench.known.seek(Some(&bench.montage()), &rules());
        bench.known.forget_project();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        assert_eq!(bench.called.load(Ordering::SeqCst), 0, "ждать некому");
        let off = ProxyRules {
            in_use: false,
            ..rules()
        };
        bench.known.seek(Some(&bench.montage()), &off);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        assert!(!bench.home.path().join("trials").exists());
    }

    /// Окно спрашивает в каждом кадре, служба после каждого ответа говорит, каким форматом пишут. Видеокарту ради монтажа без единого файла не открывали, и о
    /// формате окно само не знает. Разойдись они в этом, каждый отменял бы вопрос другого, а готовый план звал бы новый кадр: окно рисовало бы без остановки.
    #[test]
    fn a_window_and_a_service_do_not_argue_about_the_format() {
        let bench = Bench::new("proxies-in-peace");
        let titles_only = Project::new(Default::default());
        let titles_only = timeline_of(&titles_only, &Shelves::within("/nonexistent"));
        let titles_only = Arc::new(titles_only.unwrap());
        let off = ProxyRules {
            in_use: false,
            ..rules()
        };
        for (montage, rules) in [(titles_only, rules()), (bench.montage(), off)] {
            for _ in 0..6 {
                bench.known.seek(Some(&montage), &rules);
                std::thread::sleep(Duration::from_millis(10));
                bench.known.writes_with(FilmFormat::Av1);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // О каждом монтаже — раз, и ещё раз, когда о формате узнали впервые.
        let answers = bench.called.load(Ordering::SeqCst);
        assert!(answers <= 3, "одно и то же посчитали {answers} раз");
    }

    /// О монтаже, которого на экране нет, отвечают один раз и только спросившему: план того, что показано, остаётся на месте.
    #[test]
    fn a_stored_montage_gets_its_own_answer() {
        let bench = Bench::new("stored-proxies");
        let ask = || {
            let answer = bench.known.plan_of(bench.montage(), &rules());
            answer.recv_timeout(Duration::from_secs(20)).unwrap()
        };
        let alone = ask();
        assert!(alone.has_work());
        assert!(
            !bench.known.plan().has_work(),
            "сам ответ ничего не показывает"
        );
        bench.known.planned(&alone);
        assert_eq!(bench.known.plan(), alone, "больше рассказать не о чем");
        assert_eq!(bench.known.of_shown(), None, "и сами за неё не берутся");
        let empty = Arc::new(
            timeline_of(
                &Project::new(Default::default()),
                &Shelves::within("/nonexistent"),
            )
            .unwrap(),
        );
        bench.known.seek(Some(&empty), &rules());
        bench.until("пустого плана", |plan| !plan.has_work());
        assert!(ask().has_work());
        assert!(!bench.known.plan().has_work());
    }
}
