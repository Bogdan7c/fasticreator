//! Стабилизация в общем ряду: сама ищет, кому убрать тряску, не бросает замер из-за ползунка и отвечает всем, кто ждёт.
use super::{
    card::{LiveShop, live_kit},
    *,
};
use crate::{
    engine::{
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        shelves::steady_shelf,
        steady_making::{
            SteadyAsk,
            fake::{FakeSteadyMaking, SteadyProgress},
        },
    },
    model::{
        ids::{ClipId, ObjectId},
        knowledge::Told,
        media::{FileContent, MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind, TrackingEdit},
        settings::FrameSize,
        steadiness::{Steadiness, SteadyMode, SteadyPicture},
        time::TimeRange,
        tracking::{
            MotionPath,
            scene::{Scene, path},
        },
    },
    session::services::objects::{ObjectMeans, Objects, steady::study::STUDY},
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::{
    error::EngineError,
    steady::{EdgePart, Hold, Steadied, SteadyBy},
};

/// Монтаж с одним роликом и тот, кто изучает его камеру.
struct Studio {
    bench: Bench,
    making: FakeSteadyMaking,
    gates: CacheGates,
    clip: ClipId,
    object: ObjectId,
}

impl Studio {
    fn new() -> Self {
        let making = FakeSteadyMaking::default();
        let gates = CacheGates::default();
        let bench = Bench::with(|tools| {
            let means = ObjectMeans::default().steadied_by(fake::steady(&making));
            tools.objects = Objects::new(means, &gates);
        });
        let scene = Scene::new();
        let (clip, object) = (scene.clip, scene.object);
        bench.host.open(Opened::new(scene.project)).unwrap();
        Self {
            bench,
            making,
            gates,
            clip,
            object,
        }
    }

    /// У клипа убирают тряску, и так сильно.
    fn smooths(&self, strength: f32) {
        self.wants(Steadiness::default().with_strength(strength));
    }

    fn wants(&self, wish: Steadiness) {
        self.bench.person(EditorCommand::SetClipSteadiness {
            clip: self.clip,
            steadiness: Some(wish),
        });
    }

    fn until(&self, what: &str, is_so: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}; ход: {}",
                self.progress()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Что о ходе слышит программа.
    fn progress(&self) -> Value {
        let input = json!({ "clip": format!("clip:{}", self.clip.value()) });
        let told = self
            .bench
            .reads(self.bench.owner, "stabilize.progress", input);
        told.unwrap()[0].clone()
    }

    /// Что документ этой ветки знает о пути камеры.
    fn told_in(&self, variant: VariantId) -> Told<SteadyPicture> {
        let open = self.bench.host.everywhere();
        let mut documents = open.documents.iter();
        let own = documents.find(|own| own.variant == variant).unwrap();
        let ask = SteadyAsk::all_of(&own.document).remove(0);
        own.knowledge.steady_pictures().told(&ask.question)
    }

    /// Ждёт, пока идущий замер сверит входы уже после последней правки. Сверяют их не чаще раза в 50 мс: вдвое больший срок и ещё два шага после него значат, что сверка
    /// была, как бы ни была занята машина.
    fn lets_inputs_be_checked(&self) {
        std::thread::sleep(Duration::from_millis(100));
        let steps = || self.making.state().steps;
        let before = steps();
        self.until("сверки входов", || steps() > before + 1);
    }

    fn is(&self, state: &str) {
        self.until(state, || self.progress()["state"] == state);
    }

    fn answers(&self, progress: SteadyProgress) {
        self.making.state().progress = Some(progress);
    }

    fn asked(&self) -> usize {
        self.making.state().asked.len()
    }

    fn measured(&self) -> usize {
        self.making.state().measured.len()
    }

    /// Правка, до которой стабилизации нет дела: метка на линейке.
    fn edits_beside(&self) {
        let at = Time::ZERO;
        self.bench.person(EditorCommand::AddMarker { at });
    }

    /// Просьба о клипе: так просит и чужая программа.
    fn orders(&self, link: Link) -> JobId {
        let input = json!({ "clip": format!("clip:{}", self.clip.value()) });
        self.bench.orders(link, STUDY, input)
    }
}

fn path_of(zoom: f64) -> SteadyProgress {
    SteadyProgress::Ready(Arc::new(Steadied::shifted([0.0; 2], zoom, None)))
}

/// Ползунок силы ведут, пока ролик ещё измеряют. Замер от силы не зависит и доходит до конца один раз, а путь придумывают уже для последней.
#[test]
fn a_slider_never_drops_the_measurement() {
    let studio = Studio::new();
    studio.making.state().measuring = Some(0.25);
    studio.answers(path_of(1.1));
    studio.smooths(20.0);
    studio.until("замера", || studio.progress()["progress"] == 0.25);
    for strength in [40.0, 60.0] {
        studio.smooths(strength);
        studio.is("working");
        studio.lets_inputs_be_checked();
    }
    // И штатив держат по тому же замеру.
    studio.wants(Steadiness::default().with_mode(SteadyMode::Tripod));
    studio.lets_inputs_be_checked();
    studio.smooths(80.0);
    studio.lets_inputs_be_checked();
    studio.is("working");
    assert_eq!((studio.measured(), studio.asked()), (1, 0));
    studio.making.state().measuring = None;
    studio.is("ready");
    let told = studio.progress();
    assert_eq!((&told["zoom"], &told["unseen"]), (&json!(1.1), &json!(0.0)));
    {
        let state = studio.making.state();
        let last = state.asked.last().unwrap();
        // Сила восемьдесят: окно — её квадрат от двух секунд.
        let Hold::Smooth { window } = last.wish.hold else {
            panic!("{last:?}");
        };
        assert!((window - 1.28).abs() < 1e-6, "{window}");
        assert_eq!(state.measured.len(), 1);
    }
    // И дальше ролика больше не смотрят.
    let before = studio.asked();
    studio.smooths(30.0);
    studio.until("нового пути", || studio.asked() > before);
    studio.is("ready");
    assert_eq!(studio.measured(), 1);
}

/// Круг потока служб начат при прежнем проекте, а кончается, когда в новом по просьбе человека уже всё посчитано. Опоздавший круг не стирает посчитанное:
/// ни замерять, ни придумывать путь заново не идут.
#[test]
fn a_round_begun_in_the_former_project_does_not_wipe_what_the_new_one_knows() {
    let studio = Studio::new();
    studio.answers(path_of(1.1));
    // Поток служб встаёт со снимком прежнего проекта в руках.
    let round = studio.bench.holds_next_settings_read();
    let scene = Scene::new();
    studio.bench.host.open(Opened::new(scene.project)).unwrap();
    studio.smooths(50.0);
    let job = studio.orders(studio.bench.owner);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    let studied = (studio.measured(), studio.asked());
    round.open();
    // Два круга следом: в них поток служб уже знает о новом проекте и кончил всё, что в нём заказал.
    studio.bench.holds_next_settings_read().open();
    studio.bench.holds_next_settings_read().open();
    studio.is("ready");
    assert_eq!((studio.measured(), studio.asked()), studied);
}

/// Счёт упал и ничего о себе не сказал. Второй раз за него сами не берутся, поэтому клип не ждёт, а говорит, что не вышло. По просьбе пробуют снова.
#[test]
fn a_crashed_study_is_a_failure_and_not_a_wait() {
    let studio = Studio::new();
    studio.making.state().crashes = true;
    studio.answers(path_of(1.1));
    studio.smooths(50.0);
    studio.is("failed");
    studio.edits_beside();
    studio.bench.quiet(STUDY);
    assert_eq!((studio.measured(), studio.asked()), (1, 0));
    studio.making.state().crashes = false;
    let job = studio.orders(studio.bench.owner);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    studio.is("ready");
    // Ролик уже измерен, и упал сам ответ: для другой силы путь придумывают заново.
    studio.making.state().crashes = true;
    studio.smooths(20.0);
    studio.is("failed");
    studio.making.state().crashes = false;
    studio.smooths(30.0);
    studio.is("ready");
}

/// Держать не за что. Это тоже ответ: документ его знает, сама служба второй раз не пробует, а программа просит — и пробуют снова.
#[test]
fn a_hopeless_clip_is_left_alone_until_asked() {
    let studio = Studio::new();
    studio.answers(SteadyProgress::Failed(EngineError::NothingToTrack));
    studio.smooths(50.0);
    studio.is("failed");
    let told = studio.progress();
    assert_eq!(told["refusal"]["details"]["why"], "nothing_to_track");
    let asked = studio.asked();
    studio.edits_beside();
    studio.bench.quiet(STUDY);
    assert_eq!(studio.asked(), asked);

    studio.answers(path_of(1.2));
    let guest = studio
        .bench
        .guest("helper", &[Right::ReadProject, Right::EditDirectly]);
    let ended = studio.bench.ended(studio.orders(guest));
    let JobState::Done { result } = ended else {
        panic!("просьба не исполнена: {ended:?}");
    };
    let result = result.unwrap();
    assert_eq!(
        (&result["studied"], &result["path"]["zoom"]),
        (&json!(true), &json!(1.2))
    );
    studio.is("ready");
    assert_eq!(studio.measured(), 2, "прежнему замеру не поверили");

    // Стабилизации нет — и просить не о чем.
    studio.bench.person(EditorCommand::SetClipSteadiness {
        clip: studio.clip,
        steadiness: None,
    });
    let input = json!({ "clip": format!("clip:{}", studio.clip.value()) });
    let refusal = studio.bench.acts(guest, STUDY, input).unwrap_err();
    assert_eq!(reason(&refusal), "clip.not_steadied");
    assert_eq!(studio.progress(), Value::Null);
}

/// Кадр держит предмет. Мерить тут нечего, а путь предмета — часть просьбы: поправили его — считают заново.
#[test]
fn a_held_object_is_an_input() {
    let studio = Studio::new();
    studio.answers(path_of(1.0));
    studio.wants(Steadiness::default().with_mode(SteadyMode::Object(studio.object)));
    studio.is("ready");
    assert_eq!((studio.measured(), studio.asked()), (0, 1));
    assert!(matches!(
        studio.making.state().asked[0].by,
        SteadyBy::Object { .. }
    ));
    // Предмет нашли заново, и стоит он теперь чуть правее.
    let mut points = path().points().to_vec();
    for point in &mut points {
        point.pose.place.x += 0.01;
    }
    let mend = TrackingEdit::Mend {
        object: studio.object,
        path: MotionPath::new(points).unwrap(),
        checked: None,
    };
    studio.bench.person(EditorCommand::EditTracking(mend));
    studio.until("нового пути", || studio.asked() == 2);
    studio.is("ready");
}

/// Краёв нет, и картинку приближают сильнее. Легли на диск все — путь считают заново; легли не все — ждут остальных.
#[test]
fn edges_that_arrive_make_a_better_path() {
    let studio = Studio::new();
    let part = |number| EdgePart {
        source: "street.mp4".into(),
        profile: None,
        number,
    };
    studio.making.state().lacking = vec![part(0), part(1)];
    studio.answers(path_of(1.3));
    studio.smooths(50.0);
    studio.is("ready");
    let steady = studio.bench.engine.objects().steady();
    assert_eq!(steady.lacking_edges(), [part(0), part(1)]);
    studio.answers(path_of(1.1));
    assert!(!steady.edges_arrived(&part(0)));
    assert!(!steady.edges_arrived(&part(7)), "этого никто не ждал");
    studio.making.state().lacking.clear();
    assert!(steady.edges_arrived(&part(1)));
    studio.bench.engine.afresh().ask_again();
    studio.until("нового пути", || studio.progress()["zoom"] == 1.1);
    assert!(steady.lacking_edges().is_empty());
    assert_eq!((studio.measured(), studio.asked()), (1, 2));
}

/// Путь камеры готов, а файл под тем же именем стал другим видео. Прежний под новое не ложится и на время: вопрос теперь о другом файле. Новый считают без просьбы.
#[test]
fn a_ready_path_is_not_laid_over_another_film() {
    let studio = Studio::new();
    studio.answers(path_of(1.3));
    studio.smooths(50.0);
    studio.is("ready");
    let told = || studio.told_in(VariantId::MAIN);
    assert!(matches!(told(), Told::Exact(Some(_))));
    studio.making.state().progress = None;
    let source = studio.bench.document().media_sources()[0].clone();
    let found = FileContent::new(source.streams(), source.duration()).unwrap();
    let found = found.with_frame_size(source.frame_size().unwrap()).unwrap();
    studio.bench.person(EditorCommand::RenewMediaSource {
        media: source.id(),
        found: Some(found),
    });
    assert!(
        matches!(told(), Told::NotReady),
        "прежний путь под новым видео"
    );
    assert_ne!(studio.progress()["state"], "ready");
    studio.answers(path_of(1.1));
    studio.until("нового пути", || studio.progress()["zoom"] == 1.1);
    assert!(matches!(told(), Told::Exact(Some(_))));
}

/// Кусок лёг на диск, как раз пока придумывали путь без него. Второй раз о нём не скажут, а путь всё равно считают заново.
#[test]
fn an_edge_that_arrives_in_the_middle_of_an_answer_counts() {
    let studio = Studio::new();
    let part = EdgePart {
        source: "street.mp4".into(),
        profile: None,
        number: 0,
    };
    studio.making.state().lacking = vec![part.clone()];
    studio.answers(SteadyProgress::Working(0.5));
    studio.smooths(50.0);
    studio.until("счёта", || studio.asked() == 1);
    let steady = studio.bench.engine.objects().steady();
    assert!(!steady.edges_arrived(&part), "ждать его ещё некому");
    studio.answers(path_of(1.3));
    studio.until("второго счёта", || studio.asked() == 2);
    studio.is("ready");
}

/// Кеш очистили. Прежний путь остаётся на экране, пока его не посчитают заново: краёв, на которые он надеется, на диске уже нет.
#[test]
fn cleared_shelves_are_counted_anew() {
    let studio = Studio::new();
    studio.answers(path_of(1.1));
    studio.smooths(50.0);
    studio.is("ready");
    studio.answers(SteadyProgress::Working(0.5));
    let before = studio.asked();
    studio.gates.clears(&[CacheKind::Edges], || ());
    studio.bench.engine.afresh().all();
    studio.until("нового счёта", || studio.asked() > before);
    // Прежний ещё показывают, но подтвердить по нему уже ничего нельзя: каким выйдет новый, неизвестно.
    studio.is("working");
    let former = studio.told_in(VariantId::MAIN);
    assert!(matches!(former, Told::Rough(_)), "{former:?}");
    studio.answers(path_of(1.4));
    studio.until("нового пути", || studio.progress()["zoom"] == 1.4);
    let told = studio.told_in(VariantId::MAIN);
    assert!(matches!(told, Told::Exact(Some(_))), "{told:?}");
}

/// В двух ветках плавность разная, а штатив один и тот же: сила для него ничего не значит. Считают его один раз, и отвечают обеим. Пришла третья ветка, когда ответ уже есть, —
/// отвечают и ей, а снова не считают.
#[test]
fn one_answer_serves_every_branch() {
    let studio = Studio::new();
    studio.answers(path_of(1.1));
    let tripod = |strength: f32| {
        let wish = Steadiness::default().with_strength(strength);
        wish.with_mode(SteadyMode::Tripod)
    };
    let others = [("One", 80.0), ("Two", 90.0)].map(|(name, strength)| {
        let own = studio.bench.branch(name);
        (own, strength)
    });
    studio.answers(SteadyProgress::Working(0.5));
    studio.wants(tripod(20.0));
    studio.until("счёта", || studio.asked() == 1);
    let [(second, strong), (third, strongest)] = others;
    studio.bench.goes_to(second);
    studio.wants(tripod(strong));
    studio.answers(path_of(1.1));
    let is_told = |variant| matches!(studio.told_in(variant), Told::Exact(Some(_)));
    studio.until("ответа двум веткам", || {
        is_told(VariantId::MAIN) && is_told(second)
    });
    studio.bench.goes_to(third);
    studio.wants(tripod(strongest));
    studio.until("ответа третьей", || is_told(third));
    assert_eq!((studio.measured(), studio.asked()), (1, 1));
}

/// Замер начали для ветки, которую потом убрали. Главной он нужен по-прежнему.
#[test]
fn a_measurement_outlives_the_branch_it_began_for() {
    let studio = Studio::new();
    studio.answers(path_of(1.1));
    studio.making.state().measuring = Some(0.25);
    let aside = studio.bench.branch("Aside");
    studio.bench.goes_to(aside);
    studio.smooths(50.0);
    studio.until("замера", || studio.measured() == 1);
    studio.bench.goes_to(VariantId::MAIN);
    studio.smooths(50.0);
    studio.bench.removes(aside);
    studio.until("нового замера", || studio.measured() == 2);
    studio.making.state().measuring = None;
    studio.is("ready");
    assert_eq!(studio.measured(), 2);
}

/// Ползунок ещё держат: в документе новой силы нет, а ответ на неё уже нужен. Отпустили — и о ненужных больше не помнят.
#[test]
fn what_is_under_the_hand_is_answered_too() {
    let studio = Studio::new();
    studio.answers(path_of(1.1));
    studio.smooths(50.0);
    studio.is("ready");
    let turn = studio.bench.host.everywhere().project;
    let mut dragged = studio.bench.document();
    let asks = |document: &Project| SteadyAsk::all_of(document);
    let command = EditorCommand::SetClipSteadiness {
        clip: studio.clip,
        steadiness: Some(Steadiness::default().with_strength(90.0)),
    };
    let known = studio.bench.host.everywhere().documents[0]
        .knowledge
        .clone();
    let place = crate::model::project::Place::MAIN;
    crate::editor::apply_to(
        &mut dragged,
        place,
        command,
        crate::editor::Basis::AsShown(&known),
    )
    .unwrap();
    let ask = asks(&dragged).remove(0);
    let steady = studio.bench.engine.objects().steady();
    assert!(steady.holds(turn, vec![ask.clone()]));
    assert!(!steady.holds(turn, vec![ask.clone()]), "просьба та же");
    studio.bench.engine.afresh().ask_again();
    let is_answered = |ask: &SteadyAsk| {
        let open = studio.bench.host.everywhere();
        let known = open.documents[0].knowledge.steady_pictures();
        known.settled(&ask.question).is_some()
    };
    studio.until("ответа под рукой", || is_answered(&ask));
    assert!(is_answered(&asks(&studio.bench.document())[0]));

    assert!(steady.holds(turn, Vec::new()));
    studio.smooths(10.0);
    studio.is("ready");
    studio.until("забытого", || !is_answered(&ask));
}

/// Проект открылся раньше, чем окно одолжило видеокарту. Отказ был не о клипе: карта появилась — за него берутся сами.
#[test]
fn a_card_that_comes_later_is_not_missed() {
    let making = FakeSteadyMaking::default();
    making.state().progress = Some(path_of(1.1));
    let has_card = Arc::<AtomicBool>::default();
    let tried = Arc::<AtomicUsize>::default();
    let bench = Bench::with(|tools| {
        let (real, has_card, tried) = (fake::steady(&making), has_card.clone(), tried.clone());
        let means = ObjectMeans::default().steadied_by(Arc::new(move |underway| {
            tried.fetch_add(1, Ordering::SeqCst);
            if has_card.load(Ordering::SeqCst) {
                real(underway)
            } else {
                Err(Refusal::new(RefusalCode::Failed).because(kernel::reasons::ENGINE_NOT_HERE))
            }
        }));
        tools.objects = Objects::new(means, &CacheGates::default());
    });
    let scene = Scene::new();
    let clip = scene.clip;
    bench.host.open(Opened::new(scene.project)).unwrap();
    bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until("первой попытки", &|| {
        tried.load(Ordering::SeqCst) == 1
    });
    bench.quiet(STUDY);
    let at = Time::ZERO;
    bench.person(EditorCommand::AddMarker { at });
    bench.quiet(STUDY);
    assert_eq!(tried.load(Ordering::SeqCst), 1, "без карты и не пробуют");

    has_card.store(true, Ordering::SeqCst);
    bench.engine.objects().card_is_here();
    bench.engine.afresh().all();
    let input = json!({ "clip": format!("clip:{}", clip.value()) });
    until("пути", &|| {
        let told = bench.reads(bench.owner, "stabilize.progress", input.clone());
        told.unwrap()[0]["state"] == "ready"
    });
}

/// Карта появилась как раз тогда, когда служба шла за ней и уже получила отказ. Записан он позже, чем о карте сказали, и второй раз не скажут.
#[test]
fn a_card_that_comes_in_the_middle_of_a_refusal_is_not_missed() {
    let making = FakeSteadyMaking::default();
    making.state().progress = Some(path_of(1.1));
    let refusing = Gate::default();
    let bench = Bench::with(|tools| {
        let steady = fake::refused_once(fake::steady(&making), &refusing);
        let means = ObjectMeans::default().steadied_by(steady);
        tools.objects = Objects::new(means, &CacheGates::default());
    });
    let scene = Scene::new();
    let clip = scene.clip;
    bench.host.open(Opened::new(scene.project)).unwrap();
    bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });
    refusing.wait_for_work();
    bench.engine.objects().card_is_here();
    bench.engine.afresh().all();
    refusing.open();
    let deadline = Instant::now() + PATIENCE;
    while making.state().asked.is_empty() {
        assert!(Instant::now() < deadline, "о карте забыли");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Настоящий замер настоящего ролика. Полку замеров очищают посреди него и потом ещё раз, когда путь готов: и на диске, и под рукой пусто. Поэтому смотрят ролик заново, и замер
/// снова лежит на своём месте, а не только в памяти.
#[test]
fn a_cleared_shelf_leaves_nothing_in_the_hand() {
    let shared = media_engine::test_support::media(
        "steady-cleared.avi",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=3 -pix_fmt yuv420p -c:v rawvideo",
    );
    // Ролик свой, а не общий с соседними прогонами: по нему называется и замер, и чужой прогон стёр бы его посреди этого.
    let folder = TempDir::new("steady-cleared");
    let film = folder.file("film.avi");
    std::fs::copy(shared, &film).unwrap();
    let kit = live_kit(&folder);
    let gates = CacheGates::default();
    let bench = Bench::with(|tools| {
        tools.workshop = Arc::new(LiveShop(kit));
        tools.objects = Objects::new(ObjectMeans::default(), &gates);
    });
    let (project, clip) = shot(&film);
    bench.host.open(Opened::new(project)).unwrap();
    bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });

    let ask = SteadyAsk::all_of(&bench.document()).remove(0);
    let SteadyBy::Camera(filmed) = &ask.need.by else {
        unreachable!("держат не предмет");
    };
    let record = steady_shelf(0).record_of(filmed).unwrap();
    let progress = || {
        let input = json!({ "clip": format!("clip:{}", clip.value()) });
        let told = bench.reads(bench.owner, "stabilize.progress", input);
        told.unwrap()[0].clone()
    };
    let until = |what: &str, is_so: &dyn Fn(&Value) -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so(&progress()) {
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}; {}",
                progress()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let clears = || {
        gates.clears(&[CacheKind::CameraMotion], || {
            // Посреди замера на полке ещё ничего и не лежит.
            let _ = std::fs::remove_file(&record);
        });
        bench.engine.afresh().all();
    };
    let is_ready = |told: &Value| told["state"] == "ready";
    until("половины замера", &|told| {
        told["progress"].as_f64().is_some_and(|share| share > 0.2)
    });
    clears();
    until("пути", &is_ready);
    assert!(record.is_file(), "замер не лёг на диск");
    clears();
    until("нового пути", &|told| {
        is_ready(told) && record.is_file()
    });
    std::fs::remove_file(&record).unwrap();
}

/// Монтаж из одного ролика в три секунды.
fn shot(film: &std::path::Path) -> (Project, ClipId) {
    let length = Time::try_from_secs_f64(3.0).unwrap();
    let spec = MediaSourceSpec::new("shot", MediaStreams::only(MediaKind::Video), length)
        .with_video_frame_size(FrameSize::new(320, 180).unwrap())
        .with_path(film.to_str().unwrap());
    let mut project = Project::new(Default::default());
    let source = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let clip = ClipSpec::media("shot", source, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, clip).unwrap();
    (project, clip)
}

/// Настоящий ролик заменили посреди настоящего замера. Клип не остаётся с отказом: служба сама смотрит новый, и замер лежит под его именем.
#[test]
fn a_film_replaced_in_the_middle_is_studied_anew_by_itself() {
    let sources = ["testsrc2", "testsrc"].map(|picture| {
        media_engine::test_support::media(
            &format!("steady-{picture}.avi"),
            &format!("-f lavfi -i {picture}=s=320x180:r=30:d=3 -pix_fmt yuv420p -c:v rawvideo"),
        )
    });
    let folder = TempDir::new("steady-replaced");
    let film = folder.file("film.avi");
    std::fs::copy(&sources[0], &film).unwrap();
    let kit = live_kit(&folder);
    let bench = Bench::with(|tools| {
        tools.workshop = Arc::new(LiveShop(kit));
        tools.objects = Objects::new(ObjectMeans::default(), &CacheGates::default());
    });
    let (project, clip) = shot(&film);
    bench.host.open(Opened::new(project)).unwrap();
    bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });
    let ask = SteadyAsk::all_of(&bench.document()).remove(0);
    let SteadyBy::Camera(filmed) = &ask.need.by else {
        unreachable!("держат не предмет");
    };
    let record = || steady_shelf(0).record_of(filmed).unwrap();
    let former = record();
    let until = |what: &str, is_so: &dyn Fn(&Value) -> bool| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let input = json!({ "clip": format!("clip:{}", clip.value()) });
            let told = bench.reads(bench.owner, "stabilize.progress", input);
            let told = told.unwrap()[0].clone();
            if is_so(&told) {
                return;
            }
            assert!(Instant::now() < deadline, "не дождались: {what}; {told}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until("половины замера", &|told| {
        told["progress"].as_f64().is_some_and(|share| share > 0.2)
    });
    media_engine::test_support::replace_file(&film, &sources[1]);
    until("пути", &|told| told["state"] == "ready");
    assert_ne!(record(), former);
    assert!(record().is_file() && !former.exists());
    std::fs::remove_file(record()).unwrap();
}

/// То же глазами службы: замена — не неудача клипа, и просить никого не надо.
#[test]
fn a_replaced_film_is_no_failure_of_the_clip() {
    let folder = TempDir::new("steady-no-failure");
    let film = folder.file("film.mp4");
    std::fs::write(&film, "video").unwrap();
    let making = FakeSteadyMaking::default();
    making.state().progress = Some(path_of(1.1));
    making.state().unmeasurable = Some(EngineError::SourceChanged(film.clone()));
    let bench = Bench::with(|tools| {
        let means = ObjectMeans::default().steadied_by(fake::steady(&making));
        tools.objects = Objects::new(means, &CacheGates::default());
    });
    let (project, clip) = shot(&film);
    bench.host.open(Opened::new(project)).unwrap();
    bench.person(EditorCommand::SetClipSteadiness {
        clip,
        steadiness: Some(Steadiness::default()),
    });
    let state = || {
        let input = json!({ "clip": format!("clip:{}", clip.value()) });
        let told = bench.reads(bench.owner, "stabilize.progress", input);
        told.unwrap()[0]["state"].as_str().unwrap().to_owned()
    };
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}; {}",
                state()
            );
            assert_ne!(state(), "failed", "замену приняли за неудачу");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until("замера", &|| !making.state().measured.is_empty());
    making.state().unmeasurable = None;
    std::fs::write(&film, "another video").unwrap();
    until("пути", &|| state() == "ready");
}

/// Камеру изучают.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let studio = Studio::new();
    studio.answers(SteadyProgress::Working(0.5));
    studio.smooths(50.0);
    studio.until("доли", || studio.progress()["state"] == "working");
    let input = json!({ "clip": format!("clip:{}", studio.clip.value()) });
    let [told] = switching.switched(&studio.bench, [("stabilize.progress", input)]);
    assert_ne!(told[0]["state"], "working", "{told}");
}
