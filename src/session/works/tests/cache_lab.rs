//! Стенд служб, которым нужен помощник кеша: сам помощник подставной, а ряд, очередь видео, кодер под расписку и память служб настоящие.
use super::*;
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop, fake::FakeMaker},
    engine::{
        ahead::{CardNotes, KnownProxies},
        file_paces::FilePaces,
        format_trials::FormatTrials,
        ports::{ForFile, Kit, Workshop},
        shelves::Shelves,
    },
    export::ExportJobId,
    session::services::ahead::{Ahead, KnownAhead, Makers},
    workspace::ProxySettings,
};
use media_engine::proxies::ProxyShelf;
use protocol::Place;

const CARD: &str = "test card";

/// Мастерская без видеокарты, но с её записями: помощник открывает карту сам.
struct Notes(FormatTrials);

impl Workshop for Notes {
    fn kit(&self) -> Result<Kit, Refusal> {
        fake::NoCard::default().kit()
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(Shelves::within("/nonexistent"))
    }

    fn for_file(&self) -> Result<ForFile, Refusal> {
        Ok(ForFile {
            shelves: self.shelves()?,
            prepared: Default::default(),
            trials: self.0.clone(),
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
}

impl Lab {
    pub fn new() -> Self {
        let folder = TempDir::new("cache-lab");
        let exports = FakeRunner::default();
        let desk = ExportDesk::new(Box::new(exports.clone()), 1);
        // Проснуться по сроку здесь нельзя: словам окна верят дольше, чем длится проверка.
        let attention = attention::Attention::trusting(desk.clone(), PATIENCE * 10);
        let maker = FakeMaker::default();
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
        let bench = Bench::with(|tools| {
            tools.attention = attention.clone();
            tools.workshop = Arc::new(Notes(trials));
            let makers = Makers {
                making: fake::making(&maker),
                ..fake::makers()
            };
            tools.ahead = Ahead::new(makers, proxies, &attention);
        });
        Self {
            bench,
            maker,
            attention,
            desk,
            exports,
            folder,
        }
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

    pub fn orders_a_video(&self) -> ExportJobId {
        sleepers::order_a_video(&self.desk, &self.bench.document(), &self.folder)
    }
}

pub(super) fn until(what: &str, is_so: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
