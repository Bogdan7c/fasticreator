//! Стабилизация в общем ряду: сама ищет, кому убрать тряску, не бросает замер из-за ползунка и отвечает всем, кто ждёт.
use super::*;
use crate::{
    engine::{
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        steady_making::{
            SteadyAsk,
            fake::{FakeSteadyMaking, SteadyProgress},
        },
    },
    model::{
        ids::{ClipId, ObjectId},
        project::TrackingEdit,
        steadiness::{Steadiness, SteadyMode},
        tracking::{
            MotionPath,
            scene::{Scene, path},
        },
    },
    session::services::objects::{ObjectMeans, Objects, steady::study::STUDY},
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
    for strength in [40.0, 60.0, 80.0] {
        studio.smooths(strength);
        studio.is("working");
    }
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
    assert_eq!(
        studio.progress()["state"],
        "ready",
        "прежний ещё показывают"
    );
    studio.answers(path_of(1.4));
    studio.until("нового пути", || studio.progress()["zoom"] == 1.4);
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
