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
    model::project::Project,
    plan::PlaybackPlan,
    shelves::{FootageLooks, Shelves},
    timeline::build_timeline,
};
use media_engine::{
    films::{FilmFormat, FilmRecipe},
    playback::Wake,
    proxies::{ProxyPart, ProxyShelf, UsedFootage},
    timeline::Timeline,
};
use proxies::{ProxyPlan, ProxyRules, Troubles, plan};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        mpsc::{Receiver, Sender, channel},
    },
};

/// Монтаж, для которого составляют план.
#[derive(Clone)]
pub enum Montage {
    /// Тот, что собрало для показа окно.
    Shown(Arc<Timeline>),
    /// Окна нет: монтаж собирают из документа. Число растёт с каждой его версией.
    Stored(Box<Project>, u64),
}

impl PartialEq for Montage {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Shown(one), Self::Shown(other)) => Arc::ptr_eq(one, other),
            (Self::Stored(_, one), Self::Stored(_, other)) => one == other,
            _ => false,
        }
    }
}

impl Montage {
    /// Файлы, из которых сложена картинка.
    fn footage(&self) -> Vec<UsedFootage> {
        match self {
            Self::Shown(timeline) => timeline.footage(),
            Self::Stored(project, _) => {
                let Ok(plan) = PlaybackPlan::snapshot(project) else {
                    // Такой монтаж не покажет и окно.
                    return Vec::new();
                };
                let timeline = build_timeline(
                    &plan,
                    &Default::default(),
                    &SoundAutomation::default(),
                    &Shelves::of_system(FootageLooks::usual()),
                    &EffectPermits::default(),
                );
                timeline.footage()
            }
        }
    }
}

/// Что записано об этой видеокарте: какие форматы ей даются и с каким трудом разбираются файлы.
pub struct CardNotes {
    pub trials: FormatTrials,
    pub paces: FilePaces,
}

/// Где взять записи. Видеокарту служба без окна открывает поздно, и спрашивают о ней, только когда есть что считать.
pub type NotesOfCard = Arc<dyn Fn() -> Option<CardNotes> + Send + Sync>;

/// Лёгкие копии открытого монтажа: полка, план и всё, что не вышло. Копия указывает на ту же память, а считает планы её поток: он живёт, пока жива последняя.
#[derive(Clone)]
pub struct KnownProxies {
    kept: Arc<Mutex<Kept>>,
    asks: Sender<Ask>,
}

struct Kept {
    shelf: ProxyShelf,
    /// О чём спросили последним. План отстаёт от вопроса на один расчёт.
    asked: Option<Question>,
    plan: Arc<ProxyPlan>,
    trials: Option<FormatTrials>,
    calls: Vec<Wake>,
}

#[derive(Clone, PartialEq)]
struct Question {
    montage: Montage,
    rules: ProxyRules,
    shelf: ProxyShelf,
    /// Которая по счёту перемена на полке.
    edition: u64,
    /// Лучший из форматов видеокарты: меняется он с каждой пробой.
    best: Option<FilmFormat>,
}

enum Ask {
    Plan(Box<Question>),
    /// Файл померили: ответ на диске, или его не будет.
    Weighed(PathBuf),
    Lost(ProxyPart, FilmRecipe),
    /// Кеш чистили.
    Afresh,
}

impl KnownProxies {
    /// `notes` спрашивают в своём потоке и один раз: открыть видеокарту там можно.
    pub fn start(shelf: ProxyShelf, notes: NotesOfCard) -> io::Result<Self> {
        let (asks, heard) = channel();
        let kept = Arc::new(Mutex::new(Kept {
            shelf,
            asked: None,
            plan: Arc::default(),
            trials: None,
            calls: Vec::new(),
        }));
        let planner = Planner {
            kept: Arc::downgrade(&kept),
            notes,
            card: None,
            troubles: Troubles::default(),
        };
        std::thread::Builder::new()
            .name("proxy-plan".to_owned())
            .spawn(move || planner.run(&heard))?;
        Ok(Self { kept, asks })
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        lock(&self.kept)
    }

    /// Кого звать, когда план стал другим.
    pub fn calls(&self, wake: Wake) {
        self.kept().calls.push(wake);
    }

    /// Полка копий, какими их просят сейчас.
    pub fn shelf(&self) -> ProxyShelf {
        self.kept().shelf.clone()
    }

    /// Последний готовый план.
    pub fn plan(&self) -> Arc<ProxyPlan> {
        self.kept().plan.clone()
    }

    /// Чего не хватает этому монтажу. Диска здесь нет: спросили о том же — молчат, о другом — считают в своём потоке и зовут. `None` — на экране сейчас не документ, и
    /// прежний план ещё годится.
    pub fn seek(&self, montage: Option<Montage>, rules: &ProxyRules) {
        let question = {
            let mut kept = self.kept();
            if kept.shelf.look() != rules.scale {
                kept.shelf = kept.shelf.with_look(rules.scale);
            }
            let known = kept.asked.as_ref().map(|asked| asked.montage.clone());
            let Some(montage) = montage.or(known) else {
                return;
            };
            let question = Question {
                montage,
                rules: rules.clone(),
                edition: kept.shelf.edition(),
                shelf: kept.shelf.clone(),
                best: kept.trials.as_ref().map(FormatTrials::best),
            };
            if kept.asked.as_ref() == Some(&question) {
                return;
            }
            kept.asked = Some(question.clone());
            question
        };
        self.ask(Ask::Plan(Box::new(question)));
    }

    fn ask(&self, ask: Ask) {
        // Поток уходит вместе с последней копией памяти, а эта ещё жива.
        if self.asks.send(ask).is_err() {
            eprintln!("Поток, который решает, каким файлам нужны копии, упал");
        }
    }

    /// Помощник померил файл. Ответа нет — второй раз не спрашивают.
    pub fn weighed(&self, source: &Path) {
        self.ask(Ask::Weighed(source.to_owned()));
    }

    pub fn arrived(&self, part: &ProxyPart) {
        self.shelf().arrived(part);
    }

    pub fn lost(&self, part: ProxyPart, recipe: FilmRecipe) {
        self.ask(Ask::Lost(part, recipe));
    }

    /// Кеш чистили: и копии, и неудачи забываются.
    pub fn look_at_disk(&self) {
        self.shelf().look_again();
        self.ask(Ask::Afresh);
    }

    /// Открыли другой проект: прежний монтаж ничего больше не просит.
    pub fn forget_project(&self) {
        let mut kept = self.kept();
        kept.asked = None;
        kept.plan = Arc::default();
    }
}

/// Поток, который считает планы.
struct Planner {
    kept: Weak<Mutex<Kept>>,
    notes: NotesOfCard,
    card: Option<CardNotes>,
    troubles: Troubles,
}

impl Planner {
    fn run(mut self, asks: &Receiver<Ask>) {
        while let Ok(first) = asks.recv() {
            let mut question = None;
            // Пока считали прежнее, могли спросить о многом: отвечают на последнее.
            for ask in std::iter::once(first).chain(asks.try_iter()) {
                match ask {
                    Ask::Plan(asked) => question = Some(*asked),
                    Ask::Weighed(source) => self.note_pace(source),
                    Ask::Lost(part, recipe) => self.troubles.lost(part, recipe),
                    Ask::Afresh => {
                        self.troubles = Troubles::default();
                        if let Some(card) = &mut self.card {
                            card.paces.forget();
                        }
                    }
                }
            }
            let Some(kept) = self.kept.upgrade() else {
                return;
            };
            // Стало известно новое о том же монтаже.
            let question = question.or_else(|| lock(&kept).asked.clone());
            if let Some(question) = question {
                self.answer(&kept, question);
            }
        }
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

    fn answer(&mut self, kept: &Mutex<Kept>, question: Question) {
        let plan = if question.rules.in_use {
            self.plan_for(&question)
        } else {
            Some(ProxyPlan::default())
        };
        let Some(plan) = plan else {
            // О видеокарте ещё ничего не известно. Спросят снова — попробуют снова.
            let mut kept = lock(kept);
            if kept.asked.as_ref() == Some(&question) {
                kept.asked = None;
            }
            return;
        };
        let calls = {
            let mut kept = lock(kept);
            let is_about_open = kept
                .asked
                .as_ref()
                .is_some_and(|asked| asked.montage == question.montage);
            if !is_about_open {
                // Проект закрыли, пока считали, или монтаж уже другой: о нём спросили следом.
                return;
            }
            kept.trials = self.card.as_ref().map(|card| card.trials.clone());
            if *kept.plan == plan {
                return;
            }
            kept.plan = Arc::new(plan);
            kept.calls.clone()
        };
        calls.iter().for_each(|call| call());
    }

    fn plan_for(&mut self, question: &Question) -> Option<ProxyPlan> {
        let footage = question.montage.footage();
        if footage.is_empty() {
            // Ради монтажа без файлов видеокарту не открывают.
            return Some(ProxyPlan::default());
        }
        if self.card.is_none() {
            self.card = (self.notes)();
        }
        let card = self.card.as_mut()?;
        let Question { rules, shelf, .. } = question;
        let recipe = rules.writing.recipe(&card.trials);
        let how = (shelf, recipe);
        Some(plan(&footage, rules, how, &mut card.paces, &self.troubles))
    }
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
            let known = KnownProxies::start(shelf, notes).unwrap();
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
        fn montage(&self, revision: u64) -> Montage {
            let mut project = Project::new(Default::default());
            let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(5.0).unwrap()).unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new("clip.mov", streams, range.end());
            let source = source.with_path(self.file.to_str().unwrap());
            let media = project.add_source(source).unwrap();
            let track = project.add_track(TrackKind::Video, "V1");
            let clip = ClipSpec::media("clip", media, range, Time::ZERO, Speed::NORMAL);
            project.add_clip(track, clip).unwrap();
            Montage::Stored(Box::new(project), revision)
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
        bench.known.seek(Some(bench.montage(1)), &rules());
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
        assert_eq!(bench.called.load(Ordering::SeqCst), 3);
        bench.known.seek(Some(bench.montage(1)), &rules());
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(bench.called.load(Ordering::SeqCst), 3);
    }

    /// Не вышло — тем же рецептом больше не просят, а другим просят снова. Почистили кеш — забывают и это.
    #[test]
    fn a_lost_copy_is_asked_for_only_when_it_is_written_differently() {
        let bench = Bench::new("lost-proxies");
        bench.known.seek(Some(bench.montage(1)), &rules());
        bench.until("плана", |plan| *plan != ProxyPlan::default());
        bench.weigh();
        bench.until("замера", |plan| plan.progress().is_some());
        let [ProxyJob::Make { part, recipe }] = &bench.jobs()[..] else {
            panic!("ждали одной копии");
        };
        bench.known.lost(part.clone(), recipe.clone());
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
        bench.known.seek(Some(bench.montage(1)), &rules());
        bench.known.forget_project();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        let off = ProxyRules {
            in_use: false,
            ..rules()
        };
        bench.known.seek(Some(bench.montage(2)), &off);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(*bench.known.plan(), ProxyPlan::default());
        assert_eq!(bench.called.load(Ordering::SeqCst), 0);
    }
}
