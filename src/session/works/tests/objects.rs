//! Предметы на картинке: поиск по просьбе программы, путь, который растёт на глазах, и всё, что может случиться, пока ищут.
use super::*;
use crate::{
    engine::cache_gate::CacheGates,
    engine::models::ModelLibrary as _,
    engine::object_tracking::fake::{FakeObjectTracking, TrackingProgress},
    model::{
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, GapPolicy, LinkPolicy, Place, Speed, TrackingEdit},
        settings::FrameSize,
        time::{TICKS_PER_SECOND, TimeRange},
        tracking::{MotionPath, Trust as SeenTrust},
    },
    session::services::objects::{Objects, aim::fake::FakeSight, repair::REPAIR, search::SEARCH},
    test_support::TempDir,
};
use document::file_stamp::ContentMark;
use media_engine::{
    error::EngineError,
    time::MediaTime,
    tracking::{Sighting, TrackOrder, Trust},
};
use projection::Quad;

const PATH: &str = "tracking.path";

/// Кладёт сюда ролик под этим номером: у разных номеров и содержимое разное.
pub(super) fn puts_film(file: &std::path::Path, number: u8) {
    std::fs::write(file, vec![number; 300_000]).unwrap();
}

/// Восемь секунд видео из этого файла.
fn street_source(name: &str, file: &std::path::Path) -> MediaSourceSpec {
    let length = Time::from_ticks(TICKS_PER_SECOND * 8);
    let spec = MediaSourceSpec::new(name, MediaStreams::only(MediaKind::Video), length);
    let spec = spec.with_video_frame_size(FrameSize::new(1920, 1080).unwrap());
    spec.with_path(file.to_str().unwrap())
}

/// Стенд с роликом, титром над ним и трекером, который ведёт проверка.
pub(super) struct Street {
    pub(super) bench: Bench,
    pub(super) tracker: FakeObjectTracking,
    pub(super) video: MediaId,
    pub(super) clip: ClipId,
    pub(super) title: ClipId,
    library: FakeModels,
    /// Ролик лежит на диске: о файле, которого нет, службе не сказать, тот ли он.
    home: TempDir,
}

impl Street {
    pub(super) fn new() -> Self {
        Self::with(|_| ())
    }

    pub(super) fn with(change: impl FnOnce(&mut Tools)) -> Self {
        let tracker = FakeObjectTracking::default();
        let bench = Bench::with(|tools| {
            tools.objects = fake::objects(&tracker);
            change(tools);
        });
        Self::on(bench, tracker)
    }

    /// То же, но есть кому посмотреть на кадр и чем увидеть на нём предмет.
    pub(super) fn seeing(sight: &FakeSight) -> Self {
        let (tracker, library) = (FakeObjectTracking::default(), fake::library_for_masks());
        let bench = Bench::with(|tools| {
            let means = fake::object_means(&tracker).seen_by(sight.means());
            tools.objects = Objects::new(means, &CacheGates::default());
            tools.models = ModelShelf::new(Arc::new(library.clone()));
        });
        Self {
            library,
            ..Self::on(bench, tracker)
        }
    }

    /// Скачали сеть, которая видит поверхности.
    pub(super) fn downloads_surfaces(&self) {
        let surfaces = &self.library.catalogue().surfaces[0];
        self.library.put(&surfaces.id, Presence::Ready);
    }

    /// Сети, которые видят предмет, с диска убрали.
    pub(super) fn loses_networks(&self) {
        for model in &self.library.catalogue().tracking {
            self.library.put(&model.id, Presence::Absent);
        }
    }

    /// Видео лежит вот здесь, а проект его в лицо ещё не видел.
    pub(super) fn over(file: &std::path::Path) -> Self {
        let tracker = FakeObjectTracking::default();
        let bench = Bench::with(|tools| tools.objects = fake::objects(&tracker));
        let source = street_source("street.mp4", file);
        Self::showing((bench, tracker), source, TempDir::new("street-elsewhere"))
    }

    fn on(bench: Bench, tracker: FakeObjectTracking) -> Self {
        let home = TempDir::new("street");
        let file = home.file("street.mp4");
        puts_film(&file, 1);
        // Проект знает ролик в лицо, как после обычного ввоза: иначе примету дописала бы служба, и когда — неизвестно.
        let source = street_source("street.mp4", &file).with_mark(ContentMark::at(&file));
        Self::showing((bench, tracker), source, home)
    }

    /// Файл, который назвал проект, когда ролик ещё никуда не переезжал.
    pub(super) fn first_file(&self) -> std::path::PathBuf {
        self.home.file("street.mp4")
    }

    fn showing(
        (bench, tracker): (Bench, FakeObjectTracking),
        spec: MediaSourceSpec,
        home: TempDir,
    ) -> Self {
        let length = spec.duration();
        bench.person(EditorCommand::AddMediaSource { spec });
        let video = bench.document().media_sources().last().unwrap().id();
        let whole = TimeRange::new(Time::ZERO, length).unwrap();
        let put = |spec| {
            let before: Vec<ClipId> = clips(&bench);
            bench.person(EditorCommand::ConnectClip { spec });
            let mut now = clips(&bench).into_iter();
            now.find(|clip| !before.contains(clip)).unwrap()
        };
        let film = ClipSpec::media("street", video, whole, Time::ZERO, Speed::NORMAL);
        let (clip, title) = (put(film), put(ClipSpec::text("title", "Hello", whole)));
        Self {
            bench,
            tracker,
            video,
            clip,
            title,
            library: FakeModels::default(),
            home,
        }
    }

    /// Ещё одно видео в библиотеке.
    pub(super) fn adds_video(&self, file: &std::path::Path) -> MediaId {
        let spec = street_source("alley.mp4", file).with_mark(ContentMark::at(file));
        self.bench.person(EditorCommand::AddMediaSource { spec });
        self.bench.document().media_sources().last().unwrap().id()
    }

    /// Рамка посередине первого кадра. Клип или титр назвать не нужно: ищут в файле.
    pub(super) fn input(&self) -> Value {
        self.input_in(self.video)
    }

    pub(super) fn input_in(&self, video: MediaId) -> Value {
        json!({
            "source": format!("media:{}", video.value()),
            "drawn_at": "0s",
            "outline": { "center": { "x": 0.0, "y": 0.0 }, "size": { "x": 0.2, "y": 0.1 }, "rotation": 0.0 },
        })
    }

    pub(super) fn leading_title(&self) -> Value {
        let mut input = self.input();
        input["attach"] = json!({ "who": { "clip": named(self.title) }, "at": "0s" });
        input
    }

    pub(super) fn searches(&self, input: Value) -> JobId {
        let before = self.orders().len();
        let job = self.bench.orders(self.bench.owner, SEARCH, input);
        let deadline = Instant::now() + PATIENCE;
        while self.orders().len() == before {
            assert!(Instant::now() < deadline, "поиск так и не начался");
            std::thread::sleep(Duration::from_millis(1));
        }
        job
    }

    pub(super) fn orders(&self) -> Vec<TrackOrder> {
        self.tracker.state().orders.values().cloned().collect()
    }

    /// Трекер просмотрел столько кадров.
    pub(super) fn finds(&self, frames: i64, outcome: Option<Result<(), EngineError>>) {
        let mut state = self.tracker.state();
        let (number, order) = state.orders.iter().next().unwrap();
        let (number, order) = (*number, order.clone());
        let progress = TrackingProgress {
            sightings: (0..frames).map(|frame| sighting(&order, frame)).collect(),
            share: frames as f32 / 240.0,
            outcome,
        };
        state.progress.insert(number, progress);
    }

    pub(super) fn objects(&self) -> Vec<String> {
        let document = self.bench.document();
        let objects = document.tracked_objects().iter();
        objects.map(|object| object.name().to_owned()).collect()
    }

    pub(super) fn follows(&self, clip: ClipId) -> bool {
        let document = self.bench.document();
        document.clip(clip).unwrap().follow().is_some()
    }

    pub(super) fn deletes(&self, clip: ClipId) {
        self.bench.person(EditorCommand::DeleteClips {
            clips: vec![clip],
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        });
    }

    fn reads_path(&self, job: JobId, from: usize) -> Result<Value, Refusal> {
        let input = json!({ "job": job, "from": from });
        self.bench.reads(self.bench.owner, PATH, input)
    }
}

fn clips(bench: &Bench) -> Vec<ClipId> {
    let document = bench.document();
    document.clips_everywhere().map(|clip| clip.id()).collect()
}

pub(super) fn named(clip: ClipId) -> String {
    format!("clip:{}", clip.value())
}

/// Предмет едет вправо по сотой доле картинки за кадр.
pub(super) fn sighting(order: &TrackOrder, frame: i64) -> Sighting {
    let [x, y] = order.outline.center;
    let center = [x + 0.001 * frame as f64, y];
    Sighting {
        from: MediaTime::from_ticks(media_engine::time::TICKS_PER_SECOND / 30 * frame),
        center,
        scale: 1.0,
        rotation_degrees: 0.0,
        surface: Quad::upright(center, order.outline.size),
        is_surface_sure: true,
        trust: if frame < 200 {
            Trust::Sure
        } else {
            Trust::Hidden
        },
    }
}

pub(super) fn told(state: JobState) -> Value {
    match state {
        JobState::Done { result } => result.unwrap(),
        other => panic!("предмета нет: {other:?}"),
    }
}

/// Программа называет рамку на кадре файла, дочитывает путь по мере поиска, а в конце получает предмет и титр, который за ним едет. Снимает всё это одна отмена.
#[test]
fn a_program_finds_an_object_and_reads_its_path_on_the_way() {
    let street = Street::new();
    let before = street.bench.document();
    let guest = street
        .bench
        .guest("helper", &[Right::EditDirectly, Right::ReadProject]);
    let job = street.bench.orders(guest, SEARCH, street.leading_title());
    street
        .bench
        .wait(job, "поиска", |_| !street.orders().is_empty());
    let [order] = &street.orders()[..] else {
        panic!("заказ один");
    };
    assert_eq!(
        order.span.end.as_secs_f64(),
        8.0,
        "без отрезка смотрят весь файл"
    );
    street.finds(60, None);
    let read = |from: usize, found: u64| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let input = json!({ "job": job, "from": from });
            let answer = street.bench.reads(guest, PATH, input).unwrap();
            if answer["found"] == found {
                return answer;
            }
            assert!(Instant::now() < deadline, "{answer}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = read(0, 60);
    assert_eq!(first["points"].as_array().unwrap().len(), 60);
    assert_eq!(first["next"], 60);
    assert_eq!(first["points"][59]["trust"], "sure");
    assert_eq!(street.bench.document(), before, "до конца документ прежний");
    street.finds(240, None);
    let rest = read(60, 240);
    let points = rest["points"].as_array().unwrap();
    assert_eq!((points.len(), &rest["next"]), (180, &json!(240)));
    assert_eq!(points[0]["from"], "2s", "продолжили с того же места");
    assert_eq!(points[179]["trust"], "hidden");

    street.finds(240, Some(Ok(())));
    let told = told(street.bench.ended(job));
    let document = street.bench.document();
    let object = document.tracked_objects().iter().next().unwrap();
    assert_eq!(
        told["object"],
        format!("tracked_object:{}", object.id().value())
    );
    assert_eq!(told["attached"], true);
    assert_eq!(
        (object.name(), object.path().points().len()),
        ("Object 1", 240)
    );
    assert!(street.follows(street.title));
    street.bench.quiet(SEARCH);
    let gone = street.bench.reads(guest, PATH, json!({ "job": job }));
    assert_eq!(reason(&gone.unwrap_err()), "tracking.not_searching");
    street.bench.undoes_of(guest);
    let after = street.bench.document();
    assert!(after.tracked_objects().iter().next().is_none());
    assert_eq!(
        after.tracks(),
        before.tracks(),
        "предмет и привязка — одна отмена"
    );
}

/// Отменили посреди сети: искать перестали, а в проекте ни следа.
#[test]
fn a_search_is_stopped_in_the_middle() {
    let street = Street::new();
    let before = street.bench.document();
    let job = street.searches(street.input());
    street.finds(60, None);
    let session = street.bench.host.session();
    session.cancel_job(street.bench.owner, job).unwrap();
    assert_eq!(street.bench.ended(job), JobState::Cancelled);
    street.bench.quiet(SEARCH);
    assert!(street.orders().is_empty());
    assert_eq!(street.bench.document(), before);
    assert!(street.reads_path(job, 0).is_err());
}

/// Пока ищут, монтаж правят: предмет в файле от этого не сдвинулся. А другой файл на его месте — уже другой вопрос.
#[test]
fn only_another_file_makes_a_search_late() {
    let street = Street::new();
    let job = street.searches(street.input());
    street.finds(60, None);
    street.bench.turns_down();
    street.deletes(street.clip);
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(job));
    assert_eq!(
        street.objects(),
        ["Object 1"],
        "клипа нет, а предмет в файле найден"
    );

    let job = street.searches(street.input());
    street.finds(60, None);
    street.bench.person(EditorCommand::RelinkMediaSource {
        media: street.video,
        path: "/media/other.mp4".into(),
    });
    assert_eq!(street.bench.ended(job), JobState::Outdated);
    street.bench.quiet(SEARCH);
    assert!(street.orders().is_empty(), "досчитывать незачем");
    assert_eq!(street.objects(), ["Object 1"]);
}

/// Титра, который вели, не стало. Путь ждали не ради него одного — предмет остаётся, и об этом сказано. А брошенному на картинку титру путь нужен был только самому.
#[test]
fn what_was_to_follow_may_be_gone() {
    let street = Street::new();
    let job = street.searches(street.leading_title());
    street.deletes(street.title);
    street.finds(240, Some(Ok(())));
    assert_eq!(told(street.bench.ended(job))["attached"], false);
    assert_eq!(street.objects(), ["Object 1"]);

    let street = Street::new();
    let own = street.bench.host.session().apply(
        street.bench.owner,
        Place::MAIN,
        EditorCommand::AddMarker { at: Time::ZERO },
    );
    let mut input = street.leading_title();
    input["attach"]["completes"] = json!(PriorEdit::of(&own.unwrap()));
    let job = street.searches(input);
    street.deletes(street.title);
    // Трекер тут ничего не отвечает: пропажу ведомого служба замечает сама и уходит, забрав свой заказ.
    assert_eq!(street.bench.ended(job), JobState::Outdated);
    assert!(street.objects().is_empty());
}

/// Имя выбирают в конце: пока искали, прежнее могли занять.
#[test]
fn an_object_takes_the_first_free_name() {
    let street = Street::new();
    let finds = |input: Value| {
        let job = street.searches(input);
        street.finds(10, Some(Ok(())));
        told(street.bench.ended(job));
        street.bench.quiet(SEARCH);
    };
    finds(street.input());
    let mut face = street.input();
    face["subject"] = json!("face");
    finds(face);
    let mut car = street.input();
    car["name"] = json!("Car");
    finds(car);
    finds(street.input());
    assert_eq!(street.objects(), ["Object 1", "Face 1", "Car", "Object 2"]);
}

/// Трекеру не за что зацепиться или он не нашёл ни кадра: в проекте ничего не появилось, а причина названа.
#[test]
fn a_search_that_found_nothing_says_so() {
    let street = Street::new();
    let nothing = Err(EngineError::NothingToTrack);
    for outcome in [nothing, Ok(())] {
        let job = street.searches(street.input());
        street.finds(0, Some(outcome));
        let JobState::Failed { refusal } = street.bench.ended(job) else {
            panic!("находить было нечего");
        };
        assert_eq!(reason(&refusal), "engine.failed");
        assert_eq!(refusal.details["why"], "nothing_to_track");
        assert_eq!(
            refusal.details["media"],
            format!("media:{}", street.video.value())
        );
        street.bench.quiet(SEARCH);
    }
    assert!(street.objects().is_empty());
}

/// Чего не поймут, в том отказывают сразу. Сеть зовут ту, что назвали: нет её на диске — это отказ. А не назвали — ищут и без неё.
#[test]
fn a_search_is_refused_at_once_when_it_makes_no_sense() {
    let models = FakeModels::default();
    let street = Street::with(|tools| tools.models = ModelShelf::new(Arc::new(models.clone())));
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut input = street.input();
        change(&mut input);
        let refusal = street.bench.acts(street.bench.owner, SEARCH, input);
        let refusal = refusal.unwrap_err();
        (reason(&refusal).to_owned(), refusal.field.map(String::from))
    };
    let is = |reason: &str, field: &str| (reason.to_owned(), Some(field.to_owned()));
    let voice = format!("media:{}", street.bench.media.value());
    assert_eq!(
        refused(&|input| input["source"] = json!(voice)),
        is("media.has_no_picture", "source")
    );
    assert_eq!(
        refused(&|input| input["drawn_at"] = json!("9s")),
        is("value.out_of_range", "drawn_at")
    );
    assert_eq!(
        refused(&|input| input["attach"] = json!({ "who": { "clip": "clip:999" }, "at": "0s" })).1,
        Some("attach.who".to_owned())
    );
    assert_eq!(
        refused(&|input| input["place"] = json!({ "variant": 1, "sequence": { "compound": 99 } }))
            .1,
        Some("place".to_owned())
    );
    assert_eq!(
        refused(&|input| input["network"] = json!({ "model": "none", "looks": "when_in_doubt" })),
        is("model.unknown", "network.model")
    );

    let with_network = || {
        let mut input = street.input();
        input["network"] = json!({ "model": HOLDER, "looks": { "every": 3 } });
        input
    };
    let job = street
        .bench
        .orders(street.bench.owner, SEARCH, with_network());
    assert_eq!(why(&street.bench.ended(job)), "tracking.model_absent");
    models.put(HOLDER, Presence::Ready);
    street.searches(with_network());
    let recognition = street.orders()[0].recognition.clone().unwrap();
    assert!(recognition.model.ends_with(HOLDER));
    assert_eq!(
        recognition.pace,
        media_engine::tracking::LookPace::Every(3.try_into().unwrap())
    );
}

/// Ищут по просьбе из соседней ветки: предмет ложится в неё, а главная его не видит.
#[test]
fn an_object_belongs_to_its_variant() {
    let street = Street::new();
    let made = street.bench.acts(
        street.bench.owner,
        "variant.make",
        json!({ "name": "Aside" }),
    );
    let aside = VariantId(made.unwrap()["id"].as_u64().unwrap());
    let mut input = street.leading_title();
    input["place"] = json!({ "variant": aside });
    let job = street.searches(input);
    // Путь читают там же, где ищут: из главной ветки о соседней не спросить.
    let elsewhere = street.reads_path(job, 0);
    assert_eq!(reason(&elsewhere.unwrap_err()), "tracking.not_searching");
    street.finds(240, Some(Ok(())));
    told(street.bench.ended(job));
    let session = street.bench.host.session();
    let count = |variant| {
        let view = session.view_in(street.bench.owner, variant).unwrap();
        view.confirmed.tracked_objects().iter().count()
    };
    assert_eq!([VariantId::MAIN, aside].map(count), [0, 1]);
}

impl Street {
    /// Предмет с путём на весь файл; с двухсотого кадра его не видно.
    fn with_an_object() -> (Self, String) {
        let street = Self::new();
        let job = street.searches(street.input());
        street.finds(240, Some(Ok(())));
        let object = told(street.bench.ended(job))["object"].clone();
        street.bench.quiet(SEARCH);
        (street, object.as_str().unwrap().to_owned())
    }

    fn repairs(&self, input: Value) -> JobId {
        let before = self.orders().len();
        let job = self.bench.orders(self.bench.owner, REPAIR, input);
        let deadline = Instant::now() + PATIENCE;
        while self.orders().len() == before {
            assert!(Instant::now() < deadline, "починка так и не началась");
            std::thread::sleep(Duration::from_millis(1));
        }
        job
    }

    /// Починка увидела предмет на всём куске, который ей дали: он ниже, чем думали.
    fn mends(&self) {
        assert!(self.mends_if_asked(), "чинить никто не просит");
    }

    /// То же, если ответа ещё ждут. Чинить стало нечего — служба уходит сама, не дожидаясь его.
    fn mends_if_asked(&self) -> bool {
        let mut state = self.tracker.state();
        let Some((number, order)) = state.orders.iter().next() else {
            return false;
        };
        let (number, order) = (*number, order.clone());
        let frame = media_engine::time::TICKS_PER_SECOND / 30;
        let frames = order.span.start.ticks() / frame..order.span.end.ticks() / frame;
        let sightings = frames.map(|frame| Sighting {
            trust: Trust::Sure,
            ..sighting(&order, frame)
        });
        let progress = TrackingProgress {
            sightings: sightings.collect(),
            share: 1.0,
            outcome: Some(Ok(())),
        };
        state.progress.insert(number, progress);
        true
    }

    /// Насколько верят кадру и насколько предмет ниже середины.
    fn seen_at(&self, second: f64) -> (SeenTrust, f32) {
        let document = self.bench.document();
        let path = document.tracked_objects().iter().next().unwrap().path();
        let at = Time::try_from_secs_f64(second).unwrap();
        (path.trust_at(at).unwrap(), path.pose_at(at).place.y)
    }
}

/// Рамку опустили на кадре, где предмета не было видно.
fn put_back(object: &str) -> Value {
    json!({
        "object": object,
        "at": "7s",
        "pose": { "place": { "x": 0.21, "y": 0.1 }, "scale": 2.0, "rotation": 0.0 },
    })
}

/// Программа поправила рамку там, где предмет потеряли: ищут только этот кусок, остальной путь не тронут, а прочитанное по дороге отсчитано от первой рамки, как и сам путь.
#[test]
fn a_program_mends_the_part_where_the_object_was_lost() {
    use SeenTrust::{Hidden, Sure};
    let (street, object) = Street::with_an_object();
    assert_eq!(street.seen_at(7.0), (Hidden, 0.0));
    let job = street.repairs(put_back(&object));
    let order = street.orders().remove(0);
    assert!(order.span.start.as_secs_f64() > 6.6, "{:?}", order.span);
    assert!(
        (order.outline.size[0] - 0.4).abs() < 1e-6,
        "рамку вдвое шире"
    );
    street.mends();
    let told = told(street.bench.ended(job));
    assert_eq!(told["object"], *object);
    let (trust, below) = street.seen_at(7.0);
    assert!(
        trust == Sure && (below - 0.1).abs() < 1e-3,
        "{trust:?} {below}"
    );
    assert_eq!(street.seen_at(3.0), (Sure, 0.0));
    assert_eq!(street.objects(), ["Object 1"]);
    street.bench.undoes();
    assert_eq!(street.seen_at(7.0), (Hidden, 0.0), "одна отмена");
}

#[test]
fn a_mended_path_is_read_from_the_first_box() {
    let (street, object) = Street::with_an_object();
    let job = street.repairs(put_back(&object));
    {
        let mut state = street.tracker.state();
        let (number, order) = state.orders.iter().next().unwrap();
        let (number, order) = (*number, order.clone());
        let progress = TrackingProgress {
            sightings: vec![sighting(&order, 210)],
            share: 0.5,
            outcome: None,
        };
        state.progress.insert(number, progress);
    }
    let deadline = Instant::now() + PATIENCE;
    let point = loop {
        let read = street.reads_path(job, 0).unwrap();
        if let Some(point) = read["points"].get(0) {
            break point.clone();
        }
        assert!(Instant::now() < deadline, "{read}");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(point["pose"]["scale"], 2.0, "вдвое больше первой рамки");
    let session = street.bench.host.session();
    session.cancel_job(street.bench.owner, job).unwrap();
    assert_eq!(street.bench.ended(job), JobState::Cancelled);
}

/// Пока чинили, правят другое — починке это не мешает. А сам кусок поправили иначе или предмет убрали — чинить стало нечего.
#[test]
fn a_repair_is_late_only_for_its_own_part() {
    let (street, object) = Street::with_an_object();
    let own = street.bench.document();
    let own = own.tracked_objects().iter().next().unwrap().id();
    let mend = |checked: f64| {
        let document = street.bench.document();
        let path = document.tracked_objects().get(own).unwrap().path().clone();
        let checked = Some(Time::try_from_secs_f64(checked).unwrap());
        street
            .bench
            .person(EditorCommand::EditTracking(TrackingEdit::Mend {
                object: own,
                path,
                checked,
            }));
    };
    let job = street.repairs(put_back(&object));
    street.deletes(street.clip);
    mend(1.0);
    street.mends();
    told(street.bench.ended(job));
    street.bench.quiet(REPAIR);

    // Уверенный кусок чинят до конца пути, а проверенный человеком кадр его укорачивает.
    let mut from_here = put_back(&object);
    from_here["at"] = json!("3s");
    let job = street.repairs(from_here);
    mend(5.0);
    assert_eq!(street.bench.ended(job), JobState::Outdated);
    street.bench.quiet(REPAIR);

    let job = street.repairs(put_back(&object));
    let remove = TrackingEdit::Remove { object: own };
    street.bench.person(EditorCommand::EditTracking(remove));
    assert_eq!(street.bench.ended(job), JobState::Outdated);
    let refused = street
        .bench
        .acts(street.bench.owner, REPAIR, put_back(&object));
    assert_eq!(reason(&refused.unwrap_err()), "tracked_object.not_found");
}

/// Когда рука успевает поправить точки.
#[derive(Clone, Copy, Debug)]
enum ByHand {
    /// Служба ещё ищет и о правке не узнала, а трекер уже отвечает.
    BeforeTheAnswer,
    /// Служба заметила правку сама и ушла: ответа трекера никто не ждёт.
    NoticedByTheService,
    /// Всё найдено, но ложиться некуда: рука как раз ведёт эти точки.
    WhileTheAnswerWaits,
}

/// Пока чинили, точки того же куска поправили рукой: границы у него прежние, рамка тоже, а путь уже другой. Рукой поставленное важнее найденного, в какой бы миг это ни случилось.
#[test]
fn points_put_by_hand_meanwhile_are_not_covered_by_a_repair() {
    for moment in [
        ByHand::BeforeTheAnswer,
        ByHand::NoticedByTheService,
        ByHand::WhileTheAnswerWaits,
    ] {
        let (street, object) = Street::with_an_object();
        let bench = &street.bench;
        let own = bench.document();
        let own = own.tracked_objects().iter().next().unwrap();
        let (id, path) = (own.id(), own.path().clone());
        let at = Time::try_from_secs_f64(7.5).unwrap();
        let mut points = path.points().to_vec();
        let by_hand = points.iter_mut().find(|point| point.from >= at).unwrap();
        by_hand.pose.place.y = 0.3;
        let mend = EditorCommand::EditTracking(TrackingEdit::Mend {
            object: id,
            path: MotionPath::new(points).unwrap(),
            checked: None,
        });
        let session = bench.host.session();
        let job = street.repairs(put_back(&object));
        match moment {
            ByHand::BeforeTheAnswer => {
                bench.person(mend);
                // Не успели: служба уже ушла сама, и это второй случай.
                street.mends_if_asked();
            }
            ByHand::NoticedByTheService => {
                bench.person(mend);
                bench.ended(job);
            }
            ByHand::WhileTheAnswerWaits => {
                session.begin_gesture(bench.owner, Place::MAIN).unwrap();
                street.mends();
                let deadline = Instant::now() + PATIENCE;
                while bench.engine.works.is_making(REPAIR) {
                    assert!(Instant::now() < deadline, "починка так и не кончилась");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(!bench.job(job).state.is_over(), "сдали посреди жеста");
                let drags = |batch: &mut crate::editor::Batch| batch.take(mend.clone()).map(drop);
                session.preview(bench.owner, drags).unwrap();
                session.commit_gesture(bench.owner).unwrap();
            }
        }
        assert_eq!(bench.ended(job), JobState::Outdated, "{moment:?}");
        let after = bench.document();
        let after = after.tracked_objects().get(id).unwrap().path().clone();
        let below = after.pose_at(at).place.y;
        assert!((below - 0.3).abs() < 1e-3, "{moment:?}: {below}");
        assert_eq!(street.seen_at(7.0).0, SeenTrust::Hidden, "{moment:?}");
    }
}

/// Файл подменили на диске, пока его смотрели: половина пути была бы из одного видео, половина из другого. Проект при этом прежний, и сам он подмены не заметит.
#[test]
fn a_file_replaced_on_the_disk_meanwhile_gives_no_object() {
    let folder = TempDir::new("street-replaced");
    // Слежение тоже видит подмену и узнало бы о ней раньше поиска. Такой файл читают, пока не остановят, и проект остаётся при прежнем.
    let file = folder.file(&format!("{}.mp4", fake::ENDLESS));
    std::fs::write(&file, b"one film").unwrap();
    let street = Street::over(&file);
    let job = street.searches(street.input());
    street.finds(60, None);
    std::fs::write(&file, b"quite another film").unwrap();
    street.finds(240, Some(Ok(())));
    assert_eq!(why(&street.bench.ended(job)), "media.file_changed");
    assert!(street.objects().is_empty());
    street.bench.quiet(SEARCH);

    let job = street.searches(street.input());
    street.finds(240, Some(Ok(())));
    let object = told(street.bench.ended(job))["object"].clone();
    street.bench.quiet(SEARCH);
    let job = street.repairs(put_back(object.as_str().unwrap()));
    std::fs::write(&file, b"the third").unwrap();
    street.mends();
    assert_eq!(why(&street.bench.ended(job)), "media.file_changed");
    assert_eq!(street.seen_at(7.0), (SeenTrust::Hidden, 0.0));
}

/// Нашли, но рука ещё ведёт своё, и найденное ждёт. Подменили файл за это время — тоже отказ.
#[test]
fn a_file_replaced_while_the_result_waits_is_noticed_too() {
    let folder = TempDir::new("street-waits");
    // Слежение тоже видит подмену и узнало бы о ней раньше поиска. Такой файл читают, пока не остановят, и проект остаётся при прежнем.
    let file = folder.file(&format!("{}.mp4", fake::ENDLESS));
    std::fs::write(&file, b"one film").unwrap();
    let street = Street::over(&file);
    let session = street.bench.host.session();
    session
        .begin_gesture(street.bench.owner, Place::MAIN)
        .unwrap();
    let job = street.searches(street.input());
    street.finds(240, Some(Ok(())));
    // Поиск кончился, а сдать его некуда: рука занята.
    let deadline = Instant::now() + PATIENCE;
    while street.bench.engine.works.is_making(SEARCH) {
        assert!(Instant::now() < deadline, "поиск так и не кончился");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!street.bench.job(job).state.is_over());
    std::fs::write(&file, b"quite another film").unwrap();
    // Найденное тем временем несут снова и снова: тот заход, что уже идёт, должен кончиться, пока рука ещё занята.
    street.bench.nothing_is_being_handed_in();
    session.cancel_gesture(street.bench.owner).unwrap();
    assert_eq!(why(&street.bench.ended(job)), "media.file_changed");
    assert!(street.objects().is_empty());
}

/// Две починки одного предмета затёрли бы друг друга. Второй отказывают сразу, даже если первая ещё стоит в очереди, а кончилась первая — берутся снова.
#[test]
fn a_second_repair_of_the_same_object_is_refused_at_once() {
    let (street, object) = Street::with_an_object();
    let (owner, bench) = (street.bench.owner, &street.bench);
    let refused = || {
        let refusal = bench.acts(owner, REPAIR, put_back(&object)).unwrap_err();
        assert_eq!(reason(&refusal), "tracking.repairing");
        refusal
    };
    // Единственные руки заняты: починка ждёт очереди.
    let search = street.searches(street.input());
    let waiting = bench.orders(owner, REPAIR, put_back(&object));
    refused();
    let session = bench.host.session();
    session.cancel_job(owner, waiting).unwrap();
    bench.ended(waiting);
    session.cancel_job(owner, search).unwrap();
    bench.ended(search);
    bench.quiet(SEARCH);

    let job = street.repairs(put_back(&object));
    assert_eq!(refused().details["job"], json!(job));
    street.mends();
    told(bench.ended(job));
    let job = street.repairs(put_back(&object));
    session.cancel_job(owner, job).unwrap();
    bench.ended(job);
    let job = street.repairs(put_back(&object));
    street.mends();
    told(bench.ended(job));
}

/// Две починки одного предмета затёрли бы друг друга. Рук хватило бы на обе, а чинит всё равно одна, и второй говорят какая.
#[test]
fn an_object_is_mended_by_one_work_at_a_time() {
    let tracker = FakeObjectTracking::default();
    let limits = ClientSettings {
        networks_at_once: 2,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| tools.objects = fake::objects(&tracker));
    let street = Street::on(bench, tracker);
    let job = street.searches(street.input());
    street.finds(240, Some(Ok(())));
    let object = told(street.bench.ended(job))["object"].clone();
    street.bench.quiet(SEARCH);
    let object = object.as_str().unwrap();
    let first = street.repairs(put_back(object));
    let second = street
        .bench
        .acts(street.bench.owner, REPAIR, put_back(object));
    let refusal = second.unwrap_err();
    assert_eq!(reason(&refusal), "tracking.repairing");
    assert_eq!(refusal.details["job"], json!(first));
    street.mends();
    told(street.bench.ended(first));
}

/// Поиск идёт, и часть пути уже видна.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let street = Street::new();
    let job = street.searches(street.input());
    street.finds(60, None);
    let deadline = Instant::now() + PATIENCE;
    while street.reads_path(job, 0).unwrap()["found"] != 60 {
        assert!(Instant::now() < deadline, "путь так и не показали");
        std::thread::sleep(Duration::from_millis(1));
    }
    let input = json!({ "job": job, "from": 0 });
    let [told] = switching.switched(&street.bench, [(PATH, input)]);
    assert_eq!(told, json!({ "refused": "tracking.not_searching" }));
}
