//! Кому и когда достаётся видеокарта и как ею считают.
use super::*;
use crate::engine::{
    ports::{Kit, Workshop},
    shelves::Shelves,
};

/// Окно, в котором ничего не происходит уже минуту.
fn still() -> attention::Sight {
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
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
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
struct LiveShop(Kit);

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
        proof::Trial::Beside
    }
}

/// Полки работа получает такими, какими их просили в миг заказа, а не такими, какие они у мастерской сейчас.
#[test]
fn the_kit_improves_frames_as_it_was_ordered() {
    let (gpu, neural) = fake::card();
    let folder = TempDir::new("kit-looks");
    let kit = Kit {
        gpu,
        neural,
        shelves: Shelves::within(folder.file("shelves")),
        prepared: Default::default(),
        overheard: Default::default(),
    };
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
