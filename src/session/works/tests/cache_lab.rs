//! Стенд служб, которым нужен помощник кеша: сам помощник подставной, а ряд, очередь видео, кодер под расписку и память служб настоящие.
use super::{card::still, *};
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop, fake::FakeMaker},
    engine::{
        ahead::{
            CardNotes, KnownFrames, KnownProxies, OnScreen,
            frames::{FrameShelves, SeenVersion, Shown, WhichFrames},
            timeline_of,
        },
        cache_care::CacheCare,
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        file_paces::FilePaces,
        format_trials::FormatTrials,
        frame_costs::FrameCosts,
        ports::{ForFile, Kit, Workshop},
        shelves::Shelves,
        steady_making::fake::FakeSteadyMaking,
    },
    export::ExportJobId,
    media::Reading,
    model::per_row::Whereabouts,
    session::services::{
        ahead::{
            Ahead, KnownAhead, Makers, Making,
            physics::place::NoHome,
            told::PROGRESS,
            turns::{Answers, Obstacles},
            unseen::Assembling,
        },
        media::cache::CacheShelf,
        objects::{ObjectMeans, Objects},
    },
    workspace::ProxySettings,
};
use kernel::Frozen;
use media_engine::{proxies::ProxyShelf, stacks::StackShelf};
use protocol::Place;
use std::path::Path;

const CARD: &str = "test card";

/// Мастерская без видеокарты, но с её записями: помощник открывает карту сам.
struct Notes {
    trials: FormatTrials,
    shelves: Shelves,
}

impl Workshop for Notes {
    fn kit(&self) -> Result<Kit, Refusal> {
        fake::NoCard::default().kit()
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(self.shelves.clone())
    }

    fn for_file(&self) -> Result<ForFile, Refusal> {
        Ok(ForFile {
            shelves: self.shelves()?,
            prepared: Default::default(),
            trials: self.trials.clone(),
        })
    }
}

pub(super) struct Lab {
    pub bench: Bench,
    pub maker: FakeMaker,
    pub attention: attention::Attention,
    pub desk: ExportDesk,
    pub exports: FakeRunner,
    pub folder: TempDir,
    /// Полки улучшенных файлов: одни у окна и у служб.
    pub shelves: Shelves,
    /// Чистить кеш проверка может и сама.
    pub gates: CacheGates,
    /// Кто убирает тряску: он и говорит, каких краёв не хватает.
    pub steady: FakeSteadyMaking,
    /// Кто собирает монтаж, которого окно не показало.
    pub assemblies: Assemblies,
    /// Читает ли окно файлы ради миниатюр и лент.
    pub reading: Reading,
    /// Таблица форматов: у окна и у служб она одна.
    trials: FormatTrials,
}

/// Монтаж собирают по-настоящему, но без видеокарты.
#[derive(Clone, Default)]
pub(super) struct Assemblies {
    times: Arc<AtomicUsize>,
    pub fails: Arc<AtomicBool>,
    /// Ворота, у которых стоит сборка. Нет — она идёт сразу.
    pub gate: Arc<Mutex<Option<Gate>>>,
}

impl Assemblies {
    /// Сколько раз его собирали.
    pub fn times(&self) -> usize {
        self.times.load(Ordering::Acquire)
    }

    fn assembling(&self) -> Assembling {
        let (own, real) = (self.clone(), fake::assembling());
        Arc::new(move |frozen, place, underway| {
            own.times.fetch_add(1, Ordering::AcqRel);
            let gate = own.gate.lock().unwrap().clone();
            gate.iter().for_each(Gate::pass);
            if own.fails.load(Ordering::Acquire) {
                return Err(Refusal::new(RefusalCode::Failed));
            }
            real(frozen, place, underway)
        })
    }
}

/// Словам окна верят дольше, чем длится проверка: проснуться по сроку тогда нельзя.
const SPEAKS: Duration = PATIENCE.saturating_mul(10);

impl Lab {
    pub fn new() -> Self {
        let maker = FakeMaker::default();
        Self::made_of(maker.clone(), fake::making(&maker), SPEAKS)
    }

    /// То же, но окно, едва показав монтаж, свернули: верят ему всего столько.
    pub fn trusting(trust: Duration) -> Self {
        let maker = FakeMaker::default();
        Self::made_of(maker.clone(), fake::making(&maker), trust)
    }

    /// То же, но плёнки пишет вот этот.
    pub fn with_making(making: Making) -> Self {
        Self::made_of(FakeMaker::default(), making, SPEAKS)
    }

    fn made_of(maker: FakeMaker, making: Making, trust: Duration) -> Self {
        let folder = TempDir::new("cache-lab");
        let exports = FakeRunner::default();
        let care = CacheCare::of(folder.path().join("cache"));
        let gates = care.gates().clone();
        let desk = ExportDesk::new(Box::new(exports.clone()), 1, gates.clone());
        let attention = attention::Attention::trusting(desk.clone(), trust);
        let (assemblies, reading) = (Assemblies::default(), Reading::default());
        attention.knows_reading(reading.clone());
        let trials = FormatTrials::within(folder.path().join("trials"), CARD);
        let proxies = {
            let (trials, paces) = (trials.clone(), folder.path().join("paces"));
            let scale = ProxySettings::default().scale();
            let shelf = ProxyShelf::open(folder.path().join("proxies"), scale);
            let notes = move || {
                Some(CardNotes {
                    trials: trials.clone(),
                    paces: FilePaces::within(paces.clone(), CARD),
                })
            };
            KnownProxies::new(shelf, Arc::new(notes))
        };
        let shelves = Shelves::within(folder.path().join("shelves"));
        let frames = {
            let cache = folder.path().join("cache");
            let open = |kind: CacheKind| StackShelf::open(cache.join(kind.folder()));
            let costs = folder.path().join("costs");
            let shelves = FrameShelves {
                playback: open(CacheKind::Frames),
                originals: open(CacheKind::Originals),
            };
            KnownFrames::new(
                shelves,
                Arc::new(move || Some(FrameCosts::within(costs.clone(), CARD))),
            )
        };
        let steady = FakeSteadyMaking::default();
        let bench = Bench::with(|tools| {
            let means = ObjectMeans::default().steadied_by(fake::steady(&steady));
            tools.objects = Objects::new(means, &gates);
            tools.media.memory.cache = CacheShelf::new(&care, tools.afresh.clone());
            tools.media.cache = care;
            tools.attention = attention.clone();
            tools.workshop = Arc::new(Notes {
                trials: trials.clone(),
                shelves: shelves.clone(),
            });
            let makers = Makers {
                making,
                assembling: assemblies.assembling(),
                ..fake::makers()
            };
            let known = (proxies, frames);
            tools.ahead = Ahead::new(makers, known, Arc::new(NoHome), &gates, &attention);
        });
        // Готовые кадры нужны не каждой проверке, и просят их отдельно.
        bench.chosen.lock().unwrap().ahead.frames.which = WhichFrames::Nothing;
        Self {
            bench,
            maker,
            attention,
            desk,
            exports,
            folder,
            shelves,
            gates,
            steady,
            assemblies,
            reading,
            trials,
        }
    }

    /// Окно показывает открытый монтаж, и рука в нём спокойна.
    pub fn shows(&self) {
        self.attention.watch(still());
        let montage = timeline_of(&self.bench.document(), &self.shelves);
        let montage = Arc::new(montage.unwrap());
        let known = self.known();
        known.films.learn(&self.trials);
        // Как и окно: сперва говорят, какой проект открыт, потом показывают монтаж.
        known.opens(self.bench.host.everywhere().project);
        let answers = Answers::of(&self.opened().knowledge);
        known.preparing.has_shown(answers);
        let rules = self.bench.chosen.lock().unwrap().proxies.clone();
        known.proxies.seek(Some(&montage), &rules);
        let format = self.trials_of_helper().best();
        let document = self.bench.document();
        let seen = Some((&montage, &document));
        known.footage.seek(seen, &self.shelves, format);
        let frozen = self.opened();
        let seen = OnScreen {
            montage: &montage,
            document: &frozen.document,
            version: SeenVersion {
                variant: frozen.variant,
                revision: frozen.revision,
                place: frozen.document.place(),
            },
            shown: Shown {
                size: montage.canvas,
                footage: Default::default(),
            },
        };
        let rules = self.bench.chosen.lock().unwrap().ahead;
        let style = rules.style(&self.trials_of_helper());
        known.frames.seek(Some(seen), &rules, style);
    }

    /// Открытый монтаж, каким его знает ядро.
    pub fn opened(&self) -> Frozen {
        let everywhere = self.bench.host.everywhere();
        let mut open = everywhere.documents.into_iter();
        let shown = open.find(|own| own.variant == everywhere.shown);
        shown.unwrap()
    }

    /// Какие кадры монтажа готовить впрок.
    pub fn wants(&self, which: WhichFrames) {
        self.bench.chosen.lock().unwrap().ahead.frames.which = which;
    }

    /// Чего быть не должно, тому дают время случиться.
    pub fn stays_with(&self, started: usize) {
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(self.started(), started);
    }

    pub fn meets(&self, obstacles: Obstacles) {
        assert!(self.known().preparing.meets(obstacles));
        self.attention.stir();
    }

    /// Кеш заполняется под самый предел, и убрать из него нечего: файл свежий. Или предел поднимают, и место появляется.
    pub fn fills_cache(&self, is_full: bool) {
        let cutouts = self.folder.path().join("cache");
        let cutouts = cutouts.join(CacheKind::Cutouts.folder());
        std::fs::create_dir_all(&cutouts).unwrap();
        std::fs::write(cutouts.join("00000000000000aa"), [0; 1_000]).unwrap();
        let limit = if is_full { 1_000 } else { 1_000_000_000 };
        self.bench.chosen.lock().unwrap().media.cache.limit = limit;
        let cache = self.bench.engine.cache();
        cache.has_grown();
        until("предел услышан", || {
            cache.usage().is_some() && self.known().preparing.is_cache_full(cache) == is_full
        });
    }

    pub fn known(&self) -> &KnownAhead {
        self.bench.engine.ahead()
    }

    pub fn started(&self) -> usize {
        self.maker.state().started.len()
    }

    /// Ждёт, пока помощнику отдадут такое по счёту дело, и говорит какое.
    pub fn waits_for(&self, number: usize) -> CacheTask {
        until("дела помощнику", || self.started() >= number);
        self.maker.state().started[number - 1].clone()
    }

    pub fn ends(&self, outcome: Result<(), Stop>) {
        self.maker.state().events.push(CacheEvent::Ended(outcome));
        until("помощник услышан", || {
            self.maker.state().events.is_empty()
        });
    }

    pub fn fails(&self) {
        self.ends(Err(Stop::from("No such encoder".to_owned())));
    }

    /// Записи той же видеокарты, какими их видит помощник: он пишет их из своего процесса.
    pub fn trials_of_helper(&self) -> FormatTrials {
        FormatTrials::within(self.folder.path().join("trials"), CARD)
    }

    pub fn paces_of_helper(&self) -> FilePaces {
        FilePaces::within(self.folder.path().join("paces"), CARD)
    }

    /// Что отвечает это чтение хозяину.
    pub fn reads(&self, query: &str) -> Vec<Value> {
        let session = self.bench.host.session();
        let read = Request::Read(protocol::Read {
            query: query.to_owned(),
            input: json!({}),
            place: Place::root(VariantId::MAIN),
            state: Default::default(),
            at: None,
            page: None,
        });
        match session.handle(self.bench.owner, RequestId(7), read) {
            ServerMessage::Page { page, .. } => match page.items {
                Value::Array(items) => items,
                other => panic!("ждали список: {other:?}"),
            },
            other => panic!("ждали страницу: {other:?}"),
        }
    }

    /// Числа чтения `cache.progress` о нынешнем монтаже: каждая строка так о себе и говорит. План считают в своём потоке, и пока он о прежнем, чтение честно это признаёт: тогда ждут.
    pub fn counts_of_now(&self) -> Vec<Value> {
        let mut rows = Vec::new();
        until("планов нынешнего монтажа", || {
            rows = self.reads(PROGRESS);
            rows.iter().all(|row| row["montage"]["is_current"] == true)
        });
        rows.iter_mut().for_each(|row| {
            row.as_object_mut().unwrap().remove("montage").unwrap();
        });
        rows
    }

    /// Файл переписывают мимо программы. Ждут, пока об этом узнает документ.
    pub fn rewrites(&self, file: &Path) {
        let revisions = || {
            let document = self.bench.document();
            let sources = document.media_sources().iter();
            let revisions = sources.map(|source| source.content_key().revision());
            revisions.collect::<Vec<_>>()
        };
        let before = revisions();
        let pages = self.bench.engine.pages();
        until("первого взгляда", || {
            matches!(pages.whereabouts(file), Whereabouts::At(_))
        });
        std::fs::write(file, "another film").unwrap();
        until("новости о файле", || revisions() != before);
    }

    pub fn orders_a_video(&self) -> ExportJobId {
        sleepers::order_a_video(&self.desk, &self.bench.document(), &self.folder)
    }
}

pub(super) fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
