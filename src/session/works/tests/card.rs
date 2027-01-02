//! Кому и когда достаётся видеокарта и как ею считают.
use super::*;
use crate::{
    engine::{
        format_trials::FormatTrials,
        ports::{Kit, Workshop},
        shelves::Shelves,
    },
    export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, RunEvent},
    model::time::TimeRange,
};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU32},
};
use underway::Eyes;

/// Окно, в котором ничего не происходит уже минуту.
pub(super) fn still() -> attention::Sight {
    attention::Sight {
        at: Duration::from_secs(60),
        version: 1,
        is_in_hand: false,
        is_playing: false,
        awaits_frame: false,
        looked_at: Default::default(),
    }
}

/// Тяжёлая работа стоит на паузе, пока идёт показ, и встаёт со своей рукой: будят её сразу, как только показ кончился, а не когда выйдет
/// срок. Отменить её можно и во сне.
#[test]
fn a_heavy_work_sleeps_until_the_card_is_free() {
    let mut watched = None;
    let bench = Bench::with(|tools| {
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), 1);
        // Словам окна верят дольше, чем длится проверка: проснуться по сроку здесь нельзя.
        tools.attention = attention::Attention::trusting(desk, PATIENCE * 10);
        watched = Some(tools.attention.clone());
    });
    let attention = watched.unwrap();
    let playing = || attention::Sight {
        is_playing: true,
        ..still()
    };
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    let is_paused = |state: &JobState| *state == JobState::Paused;
    bench.wait(drawing, "паузы", is_paused);
    attention.watch(still());
    bench.draws.wait_for_work();
    let state = bench.job(drawing).state;
    assert!(is_running(&state), "пауза кончилась: {state:?}");
    bench.draws.open();
    assert!(matches!(bench.ended(drawing), JobState::Done { .. }));

    attention.watch(attention::Sight {
        is_in_hand: true,
        ..still()
    });
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    let session = bench.host.session();
    session.cancel_job(bench.owner, drawing).unwrap();
    assert_eq!(bench.ended(drawing), JobState::Cancelled);

    // Пока работа спала, вход стал другим: проснувшись, она уходит, а не рисует прежнее.
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    bench.turns_down();
    attention.watch(still());
    assert_eq!(bench.ended(drawing), JobState::Outdated);
    assert_eq!(
        bench.drawn.load(Ordering::SeqCst),
        1,
        "рисовала лишь первая"
    );
}

/// Работа впрок уступает очередь той, которую заказали позже, но ждут.
#[test]
fn what_is_waited_for_goes_before_work_ahead() {
    let bench = Bench::new();
    let session = bench.host.session();
    let busy = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(busy, "начала", is_running);
    let ahead = bench.orders(bench.owner, "frame.prepare", json!({}));
    let awaited = bench.orders(bench.owner, "sound.ignore", json!({}));
    session.cancel_job(bench.owner, busy).unwrap();
    bench.ignores.wait_for_work();
    let state = bench.job(ahead).state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    bench.ignores.open();
    assert!(matches!(bench.ended(awaited), JobState::Done { .. }));
    bench.draws.open();
    assert!(matches!(bench.ended(ahead), JobState::Done { .. }));
}

/// Мастерская с видеокартой. Как улучшать кадры, она узнаёт сама и по-нынешнему.
pub(super) struct LiveShop(pub(super) Kit);

/// Программная карта и полки в своей папке.
pub(super) fn live_kit(folder: &TempDir) -> Kit {
    let (gpu, neural) = fake::card();
    Kit {
        gpu,
        neural,
        shelves: Shelves::within(folder.file("shelves")),
        prepared: Default::default(),
        trials: FormatTrials::within(folder.file("trials"), "test card"),
        overheard: Default::default(),
        solids: None,
    }
}

impl Workshop for LiveShop {
    fn kit(&self) -> Result<Kit, Refusal> {
        Ok(self.0.clone())
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(self.0.shelves.clone())
    }
}

/// Служба, которая рассказывает, как её попросили чистить кадры.
struct Cleaning;

impl craft::Craft for Cleaning {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "frame.clean",
            summary: "Рассказывает, как чистят кадры.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let look = underway.kit()?.shelves.clean.look();
        let told = [("neighbours".to_owned(), json!(look.neighbours))];
        Ok(craft::Made::told(serde_json::Map::from_iter(told)))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Полки работа получает такими, какими их просили в миг заказа, а не такими, какие они у мастерской сейчас.
#[test]
fn the_kit_improves_frames_as_it_was_ordered() {
    let folder = TempDir::new("kit-looks");
    let kit = live_kit(&folder);
    let bench = Bench::serving(Arc::new(Of(Cleaning)), |tools| {
        tools.workshop = Arc::new(LiveShop(kit));
    });
    let live = bench.chosen.lock().unwrap().looks.noise.neighbours;
    bench.chosen.lock().unwrap().looks.noise.neighbours = live - 1;
    let job = bench.orders(bench.owner, "frame.clean", json!({}));
    let JobState::Done { result } = bench.ended(job) else {
        panic!("комплекта не дали");
    };
    assert_eq!(result.unwrap()["neighbours"], live - 1);
}

/// Служба, которая пишет плёнку и держит её под замком. Вторым в неё писать нельзя.
pub(super) struct Shooting {
    pub film: PathBuf,
    pub shot: Arc<AtomicU32>,
    pub is_enough: Arc<AtomicBool>,
}

pub(super) fn opened(film: &Path) -> File {
    let options = File::options().create(true).append(true).open(film);
    options.unwrap()
}

impl craft::Craft for Shooting {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "frame.shoot",
            summary: "Пишет плёнку, пока не хватит.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        let mut film: Option<File> = None;
        while !self.is_enough.load(Ordering::SeqCst) {
            match underway.wait_for_eyes() {
                Eyes::Free => {
                    film.get_or_insert_with(|| {
                        let film = opened(&self.film);
                        film.lock().unwrap();
                        film
                    });
                    self.shot.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(1));
                }
                Eyes::Exporting => {
                    film = None;
                    if !underway.wait_until_free(Duration::ZERO) {
                        break;
                    }
                }
                Eyes::Stop => break,
            }
        }
        Ok(craft::Made::told(Default::default()))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Экспорт начался, пока работа считала или пока спала из-за показа. И так и так плёнку ему отпускают, а пишет в неё после этого он один. Кончился экспорт — работа
/// открывает её снова и доделывает своё. А ради одного показа плёнку не закрывают.
#[test]
fn a_film_is_let_go_before_an_export_opens_it() {
    for is_asleep in [false, true] {
        let runner = FakeRunner::default();
        let desk = ExportDesk::alone(Box::new(runner.clone()), 1);
        // Проснуться по сроку здесь нельзя: словам окна верят дольше, чем длится проверка.
        let attention = attention::Attention::trusting(desk.clone(), PATIENCE * 10);
        let folder = TempDir::new("shooting");
        let film = folder.file("film");
        let (shot, is_enough) = (Arc::<AtomicU32>::default(), Arc::<AtomicBool>::default());
        let shooting = Shooting {
            film: film.clone(),
            shot: Arc::clone(&shot),
            is_enough: Arc::clone(&is_enough),
        };
        let bench = Bench::serving(Arc::new(Of(shooting)), |tools| {
            tools.attention = attention.clone();
        });
        let until = |what: &str, is_so: &dyn Fn() -> bool| {
            let deadline = Instant::now() + PATIENCE;
            while !is_so() {
                assert!(Instant::now() < deadline, "не дождались: {what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let is_free = || opened(&film).try_lock().is_ok();
        let job = bench.orders(bench.owner, "frame.shoot", json!({}));
        until("начала съёмки", &|| {
            shot.load(Ordering::SeqCst) > 0
        });
        if is_asleep {
            attention.watch(attention::Sight {
                is_playing: true,
                ..still()
            });
            bench.wait(job, "паузы", |state| *state == JobState::Paused);
            assert!(!is_free(), "ради показа плёнку не закрывают");
        }

        let document = bench.document();
        let settings = document.settings();
        let request = ExportRequest {
            output: folder.file("film.mp4"),
            publishing: Default::default(),
            range: TimeRange::new(Time::ZERO, document.content_duration()).unwrap(),
            frame_size: settings.frame_size(),
            frame_rate: settings.frame_rate(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            audio: ExportAudio::Include,
            spare: Default::default(),
            row: None,
            frame: None,
        };
        let shelves = Shelves::within("/nonexistent");
        let submitted = desk.submit(request, &document, Default::default(), &shelves);
        submitted.unwrap();
        desk.advance();
        // Так открывает плёнку помощник экспорта: ждёт, пока её отпустят.
        let own = opened(&film);
        until("плёнки", &|| own.try_lock().is_ok());
        bench.wait(job, "паузы", |state| *state == JobState::Paused);
        let before = shot.load(Ordering::SeqCst);
        attention.watch(still());
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(shot.load(Ordering::SeqCst), before, "пишет один экспорт");

        own.unlock().unwrap();
        runner.send(RunEvent::Finished);
        desk.advance();
        until("продолжения", &|| {
            shot.load(Ordering::SeqCst) > before
        });
        bench.wait(job, "хода", is_running);
        assert!(!is_free());
        is_enough.store(true, Ordering::SeqCst);
        assert!(matches!(bench.ended(job), JobState::Done { .. }));
        assert!(is_free());
    }
}
