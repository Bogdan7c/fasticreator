//! Что готовят впрок: чего ещё нет, в каком порядке это нужно и что уже лежит готовым.
//!
//! Считать план нельзя ни в кадре окна, ни там, где решают за все службы разом: он ходит на диск за каждым файлом монтажа. Поэтому считает его свой поток
//! ([`KnownProxies`]), а спрашивают готовый ответ.
pub mod proxies;

use crate::{
    automation::SoundAutomation,
    effect_permits::EffectPermits,
    file_paces::FilePaces,
    format_trials::FormatTrials,
    helper_channel::HelperFailure,
    model::project::Project,
    plan::PlaybackPlan,
    shelves::{FootageLooks, Shelves, proxy_shelf},
    timeline::build_timeline,
};
use media_engine::{
    films::{FilmFormat, FilmRecipe},
    playback::Wake,
    proxies::{ProxyPart, ProxyScale, ProxyShelf, UsedFootage},
    timeline::Timeline,
};
use proxies::{ProxyPlan, ProxyRules, Troubles, plan};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        mpsc::{Receiver, Sender, channel},
    },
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

/// Лёгкие копии открытого монтажа: полка, план и всё, что не вышло. Копия указывает на ту же память, а считает планы её поток: заводят его на первый вопрос, и живёт он,
/// пока жива память.
#[derive(Clone)]
pub struct KnownProxies(Arc<Mutex<Kept>>);

struct Kept {
    shelf: ProxyShelf,
    notes: NotesOfCard,
    /// О чём спросило окно. `None` — монтажа на экране не было.
    asked: Option<Question>,
    plan: Arc<ProxyPlan>,
    trials: Option<FormatTrials>,
    /// Последняя неудача, о которой человеку ещё не сказали.
    loss: Option<Loss>,
    calls: Vec<Wake>,
    planner: Option<Sender<Ask>>,
    /// Сколько вопросов и новостей потоку отдали и сколько он уже учёл.
    given: u64,
    heard: u64,
}

/// Копия, которая не вышла.
#[derive(Debug, Clone, PartialEq)]
pub struct Loss {
    pub recipe: FilmRecipe,
    pub why: HelperFailure,
}

#[derive(Clone)]
struct Question {
    montage: Arc<Timeline>,
    rules: ProxyRules,
    /// Которая по счёту перемена на полке.
    edition: u64,
    /// Лучший из форматов видеокарты: меняется он с каждой пробой.
    best: Option<FilmFormat>,
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.montage, &other.montage)
            && self.rules == other.rules
            && self.edition == other.edition
            && self.best == other.best
    }
}

enum Ask {
    /// Спросило окно. О чём, лежит в [`Kept::asked`]: отвечают на последнее.
    Shown,
    /// Монтаж, которого на экране нет.
    Stored {
        project: Box<Project>,
        rules: Box<ProxyRules>,
        answer: Sender<Arc<ProxyPlan>>,
    },
    /// Файл померили: ответ на диске, или его не будет.
    Weighed(PathBuf),
    Lost(ProxyPart, FilmRecipe),
    /// Кеш чистили.
    Afresh,
}

impl KnownProxies {
    /// `notes` спрашивают в потоке, который считает планы: открыть видеокарту там можно.
    pub fn new(shelf: ProxyShelf, notes: NotesOfCard) -> Self {
        Self(Arc::new(Mutex::new(Kept {
            shelf,
            notes,
            asked: None,
            plan: Arc::default(),
            trials: None,
            loss: None,
            calls: Vec::new(),
            planner: None,
            given: 0,
            heard: 0,
        })))
    }

    /// Копии программы, которая ничего не считает: ни одному монтажу они не нужны.
    pub fn absent() -> Self {
        // Размер назовёт первый же вопрос.
        let scale = ProxyScale::LongSide(0);
        Self::new(
            ProxyShelf::open("/nonexistent".into(), scale),
            Arc::new(|| None),
        )
    }

    /// Копии этой программы. `scale` — какими их просят в начале: дальше это скажет каждый вопрос.
    pub fn of_system(scale: ProxyScale, notes: NotesOfCard) -> Self {
        Self::new(proxy_shelf(scale), notes)
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        lock(&self.0)
    }

    /// Кого звать, когда план стал другим.
    pub fn calls(&self, wake: Wake) {
        self.kept().calls.push(wake);
    }

    /// Полка копий, какими их просят сейчас.
    pub fn shelf(&self) -> ProxyShelf {
        self.kept().shelf.clone()
    }

    /// Чего не хватает монтажу на экране. `None` — его там нет, и готовить копии самим не для кого.
    pub fn of_shown(&self) -> Option<Arc<ProxyPlan>> {
        let kept = self.kept();
        kept.asked.is_some().then(|| Arc::clone(&kept.plan))
    }

    /// Последний составленный план, о каком бы монтаже ни спрашивали.
    pub fn plan(&self) -> Arc<ProxyPlan> {
        Arc::clone(&self.kept().plan)
    }

    /// То же, но `None`, пока считают: судить по прежнему рано.
    pub fn settled(&self) -> Option<Arc<ProxyPlan>> {
        let kept = self.kept();
        (kept.given == kept.heard).then(|| Arc::clone(&kept.plan))
    }

    /// Чего не хватает этому монтажу. Диска здесь нет: спросили о том же — молчат, о другом — считают в своём потоке и зовут. `None` — на экране сейчас не документ, и
    /// прежний план ещё годится.
    pub fn seek(&self, montage: Option<&Arc<Timeline>>, rules: &ProxyRules) {
        let mut kept = self.kept();
        kept.wants(rules.scale);
        let known = kept.asked.as_ref().map(|asked| &asked.montage);
        let Some(montage) = montage.or(known).cloned() else {
            return;
        };
        let question = Question {
            montage,
            rules: rules.clone(),
            edition: kept.shelf.edition(),
            best: kept.trials.as_ref().map(FormatTrials::best),
        };
        if kept.asked.as_ref() != Some(&question) {
            kept.asked = Some(question);
            self.ask(&mut kept, Ask::Shown);
        }
    }

    /// То же о монтаже, которого на экране нет: ответ придёт один раз. Не пришёл — считать некому.
    pub fn plan_of(&self, project: Box<Project>, rules: &ProxyRules) -> Receiver<Arc<ProxyPlan>> {
        let (answer, heard) = channel();
        let mut kept = self.kept();
        kept.wants(rules.scale);
        let rules = Box::new(rules.clone());
        let ask = Ask::Stored {
            project,
            rules,
            answer,
        };
        self.ask(&mut kept, ask);
        heard
    }

    fn ask(&self, kept: &mut Kept, ask: Ask) {
        let planner = match &kept.planner {
            Some(planner) => planner,
            None => match Planner::start(Arc::downgrade(&self.0), Arc::clone(&kept.notes)) {
                Ok(planner) => kept.planner.insert(planner),
                Err(error) => {
                    eprintln!("Решать, каким файлам нужны копии, некому: {error}");
                    return;
                }
            },
        };
        if planner.send(ask).is_ok() {
            kept.given += 1;
        } else {
            // Слова паники уже в потоке ошибок. Следующий вопрос заведёт новый поток, а этот остаётся без ответа.
            kept.planner = None;
            kept.heard = kept.given;
        }
    }

    /// Помощник померил файл. Ответа нет — второй раз не спрашивают.
    pub fn weighed(&self, source: &Path) {
        self.ask(&mut self.kept(), Ask::Weighed(source.to_owned()));
    }

    pub fn arrived(&self, part: &ProxyPart) {
        let shelf = self.shelf();
        shelf.arrived(part);
        // Полку читают и без окна, а новый план оно спросит само: перемену видно по её номеру.
        self.call();
    }

    pub fn lost(&self, part: ProxyPart, recipe: FilmRecipe, why: HelperFailure) {
        let mut kept = self.kept();
        kept.loss = Some(Loss {
            recipe: recipe.clone(),
            why,
        });
        self.ask(&mut kept, Ask::Lost(part, recipe));
    }

    /// Неудача, о которой человеку ещё не сказали. Второй раз её не отдают.
    pub fn take_loss(&self) -> Option<Loss> {
        self.kept().loss.take()
    }

    /// Кеш чистили: и копии, и неудачи забываются.
    pub fn look_at_disk(&self) {
        self.shelf().look_again();
        self.ask(&mut self.kept(), Ask::Afresh);
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        let mut kept = self.kept();
        kept.asked = None;
        kept.plan = Arc::default();
        kept.loss = None;
    }

    /// Дальше копии лежат здесь, а записи берут отсюда: у проверки папка своя.
    #[cfg(any(test, feature = "test-support"))]
    pub fn moves_to(&self, shelf: ProxyShelf, notes: NotesOfCard) {
        let mut kept = self.kept();
        (kept.shelf, kept.notes) = (shelf, notes);
        (kept.asked, kept.planner) = (None, None);
        kept.heard = kept.given;
    }

    fn call(&self) {
        let calls = self.kept().calls.clone();
        calls.iter().for_each(|call| call());
    }
}

impl Kept {
    /// Копии другого размера лежат на той же полке отдельно.
    fn wants(&mut self, scale: ProxyScale) {
        if self.shelf.look() != scale {
            self.shelf = self.shelf.with_look(scale);
        }
    }
}

/// Поток, который считает планы.
struct Planner {
    kept: Weak<Mutex<Kept>>,
    notes: NotesOfCard,
    card: Option<CardNotes>,
    troubles: Troubles,
}

/// Монтаж не с экрана и кому о нём ответить.
type Stored = (Box<Project>, Box<ProxyRules>, Sender<Arc<ProxyPlan>>);

impl Planner {
    fn start(kept: Weak<Mutex<Kept>>, notes: NotesOfCard) -> std::io::Result<Sender<Ask>> {
        let (asks, heard) = channel();
        let planner = Self {
            kept,
            notes,
            card: None,
            troubles: Troubles::default(),
        };
        let thread = std::thread::Builder::new().name("proxy-plan".to_owned());
        thread.spawn(move || planner.run(&heard))?;
        Ok(asks)
    }

    fn run(mut self, asks: &Receiver<Ask>) {
        while let Ok(first) = asks.recv() {
            let mut stored = Vec::new();
            let mut heard = 0;
            // Пока считали прежнее, могли спросить о многом: об экране отвечают на последнее.
            for ask in std::iter::once(first).chain(asks.try_iter()) {
                heard += 1;
                stored.extend(self.take(ask));
            }
            for (project, rules, answer) in stored {
                let Some(plan) = self.of_stored(&project, &rules) else {
                    continue;
                };
                // Спросивший мог и уйти.
                let _ = answer.send(Arc::new(plan));
            }
            let Some(kept) = self.kept.upgrade() else {
                return;
            };
            self.answer(&kept, heard);
        }
    }

    /// Учитывает новость. Ответ — монтаж не с экрана, о котором спросили.
    fn take(&mut self, ask: Ask) -> Option<Stored> {
        match ask {
            Ask::Shown => {}
            Ask::Stored {
                project,
                rules,
                answer,
            } => return Some((project, rules, answer)),
            Ask::Weighed(source) => self.note_pace(source),
            Ask::Lost(part, recipe) => self.troubles.lost(part, recipe),
            Ask::Afresh => {
                self.troubles = Troubles::default();
                if let Some(card) = &mut self.card {
                    card.paces.forget();
                }
            }
        }
        None
    }

    fn note_pace(&mut self, source: PathBuf) {
        let Some(card) = &mut self.card else {
            return;
        };
        card.paces.refresh(&source);
        if card.paces.of(&source).is_none() {
            self.troubles.not_weighed(source);
        }
    }

    /// Составляет план того, что на экране. Новости меняют его, даже когда монтаж прежний.
    fn answer(&mut self, kept: &Mutex<Kept>, heard: u64) {
        let (question, shelf) = {
            let kept = lock(kept);
            (kept.asked.clone(), kept.shelf.clone())
        };
        let plan = question.as_ref().and_then(|question| {
            let footage = question.montage.footage();
            self.plan_for(&footage, &question.rules, &shelf)
        });
        let calls = {
            let mut kept = lock(kept);
            kept.heard += heard;
            kept.trials = self.card.as_ref().map(|card| card.trials.clone());
            let is_about_open = match (&kept.asked, &question) {
                (Some(asked), Some(own)) => Arc::ptr_eq(&asked.montage, &own.montage),
                // Проект закрыли, пока считали, или монтаж уже другой: о нём спросили следом.
                _ => false,
            };
            let Some(plan) = plan.filter(|plan| is_about_open && *kept.plan != *plan) else {
                return;
            };
            kept.plan = Arc::new(plan);
            kept.calls.clone()
        };
        calls.iter().for_each(|call| call());
    }

    /// Окна нет: монтаж собирают из документа.
    fn of_stored(&mut self, project: &Project, rules: &ProxyRules) -> Option<ProxyPlan> {
        let (shelf, is_shown) = {
            let kept = self.kept.upgrade()?;
            let kept = lock(&kept);
            (kept.shelf.clone(), kept.asked.is_some())
        };
        let timeline = timeline_of(project);
        let footage = timeline.map(|own| own.footage()).unwrap_or_default();
        let plan = self.plan_for(&footage, rules, &shelf)?;
        if !is_shown {
            // Спросят, как идут дела, — рассказать больше не о чем.
            let kept = self.kept.upgrade()?;
            lock(&kept).plan = Arc::new(plan.clone());
        }
        Some(plan)
    }

    /// `None` — видеокарты нет. Спросят снова — попробуют снова.
    fn plan_for(
        &mut self,
        footage: &[UsedFootage],
        rules: &ProxyRules,
        shelf: &ProxyShelf,
    ) -> Option<ProxyPlan> {
        if footage.is_empty() || !rules.in_use {
            // Ради такого видеокарту не открывают.
            return Some(ProxyPlan::default());
        }
        if self.card.is_none() {
            self.card = (self.notes)();
        }
        let card = self.card.as_mut()?;
        let recipe = rules.writing.recipe(&card.trials);
        let how = (shelf, recipe);
        Some(plan(footage, rules, how, &mut card.paces, &self.troubles))
    }
}

/// Монтаж, собранный ради одного вопроса, какие файлы в нём видны: ни улучшений, ни физики, ни звука он не знает. `None` — такой не покажет и окно.
pub fn timeline_of(project: &Project) -> Option<Timeline> {
    let plan = PlaybackPlan::snapshot(project).ok()?;
    Some(build_timeline(
        &plan,
        &Default::default(),
        &SoundAutomation::default(),
        &Shelves::of_system(FootageLooks::usual()),
        &EffectPermits::default(),
    ))
}

fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    // Перемены в памяти неделимы: упавший хозяин её не портит.
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::{proxies::ProxyJob, *};
    use crate::{
        file_paces::FileNote,
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            project::{ClipSpec, Speed, TrackKind},
            time::{Time, TimeRange},
        },
        test_support::{DirectEdits as _, TempDir},
    };
    use media_engine::{
        proxies::{FilePace, ProxyScale},
        time::MediaTime,
    };
    use proxies::{ProxyFiles, ProxyWriting};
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
            Arc::new(timeline_of(&self.project()).unwrap())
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
        bench.known.seek(None, &rules());
        bench.until("готового", |plan| {
            plan.in_order(MediaTime::ZERO).is_empty()
        });
        // Три плана и готовая копия.
        assert_eq!(bench.called.load(Ordering::SeqCst), 4);
        bench.known.seek(Some(&montage), &rules());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(bench.called.load(Ordering::SeqCst), 4);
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

    /// Открыли другой проект — прежний монтаж ничего больше не просит, даже если его как раз считали. Копии выключили — и диск никто не трогает.
    #[test]
    fn a_closed_project_asks_for_nothing() {
        let bench = Bench::new("closed-proxies");
        bench.known.seek(Some(&bench.montage()), &rules());
        bench.known.forget_project();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        let off = ProxyRules {
            in_use: false,
            ..rules()
        };
        bench.known.seek(Some(&bench.montage()), &off);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        assert_eq!(bench.called.load(Ordering::SeqCst), 0);
    }

    /// О монтаже, которого на экране нет, отвечают один раз и только спросившему: план того, что показано, остаётся на месте.
    #[test]
    fn a_stored_montage_gets_its_own_answer() {
        let bench = Bench::new("stored-proxies");
        let ask = || {
            let project = Box::new(bench.project());
            let answer = bench.known.plan_of(project, &rules());
            answer.recv_timeout(Duration::from_secs(20)).unwrap()
        };
        let alone = ask();
        assert!(alone.has_work());
        assert_eq!(bench.known.plan(), alone, "больше рассказать не о чем");
        assert_eq!(bench.known.of_shown(), None, "и сами за неё не берутся");
        let empty = Arc::new(timeline_of(&Project::new(Default::default())).unwrap());
        bench.known.seek(Some(&empty), &rules());
        bench.until("пустого плана", |plan| !plan.has_work());
        assert!(ask().has_work());
        assert!(!bench.known.plan().has_work());
    }
}
