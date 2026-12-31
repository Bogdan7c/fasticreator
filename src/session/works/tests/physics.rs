//! Физика файлом: от просьбы до файла на своём месте, уборка прежних, переезд вместе с проектом и всё, что бывает посреди дела.
use super::{card::still, *};
use crate::{
    engine::{
        ahead::{KnownFrames, KnownProxies},
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        ports::{Kit, Workshop},
        shelves::Shelves,
        solids::KeptShelf,
    },
    model::{ids::ClipId, physics::PhysicsKnob},
    session::services::ahead::{
        Ahead, Makers,
        physics::{
            forget::FORGET,
            keep::KEEP,
            recorder::{
                Recorder, by_the_works,
                fake::{Folders, Paper, falling_film},
            },
            travel::MOVE,
        },
    },
};
use document::editor::PhysicsEdit;
use property::KnobValue;
use std::path::{Path, PathBuf};

struct Lab {
    bench: Bench,
    paper: Paper,
    folders: Arc<Folders>,
    gates: CacheGates,
}

/// Физику считает и пишет вот этот.
fn records_with(tools: &mut Tools, folders: &Folders, recorder: Recorder) {
    tools.drafts = DraftBook::at(folders.folder.path().join("drafts"));
    let makers = Makers {
        recorder,
        ..fake::makers()
    };
    let known = (KnownProxies::absent(), KnownFrames::absent());
    let gates = tools.media.cache.gates();
    tools.ahead = Ahead::new(makers, known, gates, &tools.attention);
}

impl Lab {
    fn new() -> Self {
        let folders = Arc::new(Folders::new());
        let paper = Paper::default();
        let mut gates = None;
        let bench = Bench::with(|tools| {
            tools.workshop = folders.clone();
            records_with(tools, &folders, paper.recorder());
            gates = Some(tools.media.cache.gates().clone());
        });
        bench.host.open(Opened::new(falling_film())).unwrap();
        Self {
            bench,
            paper,
            folders,
            gates: gates.unwrap(),
        }
    }

    fn beside(&self) -> Vec<PathBuf> {
        KeptShelf::files_in(&self.folders.shelf().beside_project.unwrap())
    }

    fn asks(&self, place: &str) -> JobId {
        let input = json!({ "place": place });
        self.bench.orders(self.bench.owner, KEEP, input)
    }

    fn keeps(&self, place: &str) -> Value {
        done(self.bench.ended(self.asks(place)))
    }

    /// Ждёт, пока запись не встанет на половине.
    fn waits_for_the_middle(&self, begun: usize) {
        until("половины", &|| self.paper.begun() > begun);
    }
}

fn done(state: JobState) -> Value {
    match state {
        JobState::Done { result } => result.unwrap(),
        other => panic!("ждали готового: {other:?}"),
    }
}

fn until(what: &str, is_so: &dyn Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Другая упругость — другое падение.
fn bouncier(bench: &Bench) -> EditorCommand {
    let clip = falling(bench);
    let values = [(PhysicsKnob::Bounce.id(), KnobValue::Number(0.9))];
    let edit = PhysicsEdit::Values(values.into());
    EditorCommand::EditPhysics { clip, edit }
}

fn falling(bench: &Bench) -> ClipId {
    let film = bench.document();
    let mut clips = film.clips_everywhere();
    clips.find(|clip| clip.name() == "Буква").unwrap().id()
}

/// Файл встал рядом с проектом, второй раз его не пишут, а после правки остаётся один новый.
#[test]
fn the_physics_is_kept_once_and_replaced_when_it_changes() {
    let lab = Lab::new();
    let kept = lab.keeps("project");
    assert_eq!(kept["was_ready"], false);
    let [file] = &lab.beside()[..] else {
        panic!("файл один");
    };
    let print = file.file_stem().unwrap().to_str().unwrap();
    assert_eq!(kept["physics"], print);
    let again = lab.keeps("project");
    assert_eq!((&again["was_ready"], lab.paper.begun()), (&json!(true), 1));

    lab.bench.person(bouncier(&lab.bench));
    let kept = lab.keeps("project");
    assert_eq!(kept["removed_outdated"], 1);
    assert_ne!(kept["physics"], again["physics"]);
    assert!(!file.exists() && lab.beside().len() == 1);

    // В кеше — свой файл, а рядом с проектом всё по-прежнему.
    assert_eq!(lab.keeps("cache")["removed_outdated"], 0);
    assert_eq!(lab.beside().len(), 1);
    let cached = KeptShelf::files_in(&lab.folders.shelf().cache.unwrap());
    assert_eq!(cached.len(), 1);

    // Прежняя версия бросила запись на полпути, а рядом человек держит своё.
    let beside = lab.folders.shelf().beside_project.unwrap();
    let left = beside.join(format!("00000000000000aa.{}-part", u32::MAX));
    let notes = beside.join("notes-part");
    for path in [&left, &notes] {
        std::fs::write(path, "FASTICUT-FL1").unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3_600);
        file.set_modified(long_ago).unwrap();
    }
    let forgets = || {
        done(
            lab.bench
                .ended(lab.bench.orders(lab.bench.owner, FORGET, json!({}))),
        )
    };
    let told = forgets();
    assert_eq!(
        (&told["removed"], &told["removed_abandoned"]),
        (&json!(1), &json!(1))
    );
    assert!(notes.exists() && !left.exists());
    std::fs::remove_file(notes).unwrap();
    assert_eq!(forgets()["removed"], 0);
    assert!(!lab.folders.shelf().beside_project.unwrap().exists());
}

/// Велели остановиться — ни файла, ни черновика, ни пустой папки рядом с проектом. Прежний файл цел: новый его так и не сменил.
#[test]
fn a_stopped_recording_leaves_nothing_behind() {
    let lab = Lab::new();
    lab.paper.waits(true);
    let job = lab.asks("project");
    lab.waits_for_the_middle(0);
    let (_, share) = lab.bench.engine.ahead().physics.working().unwrap();
    assert!((share - 0.5).abs() < f32::EPSILON);
    lab.bench
        .host
        .session()
        .cancel_job(lab.bench.owner, job)
        .unwrap();
    assert!(matches!(lab.bench.ended(job), JobState::Cancelled));
    lab.bench.quiet(KEEP);
    assert!(!lab.folders.shelf().beside_project.unwrap().exists());
    assert_eq!(lab.bench.engine.ahead().physics.working(), None);

    lab.paper.waits(false);
    lab.keeps("project");
    let before = lab.beside();
    lab.paper.waits(true);
    lab.bench.person(bouncier(&lab.bench));
    let begun = lab.paper.begun();
    let job = lab.asks("project");
    lab.waits_for_the_middle(begun);
    lab.bench
        .host
        .session()
        .cancel_job(lab.bench.owner, job)
        .unwrap();
    lab.bench.ended(job);
    lab.bench.quiet(KEEP);
    assert_eq!(lab.beside(), before);
}

/// Правка, до которой падающим нет дела, записи не мешает. Другое падение — и прежнее уже никому не нужно.
#[test]
fn only_another_fall_makes_the_recording_outdated() {
    let lab = Lab::new();
    lab.paper.waits(true);
    let job = lab.asks("project");
    lab.waits_for_the_middle(0);
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    std::thread::sleep(Duration::from_millis(30));
    assert!(!lab.bench.job(job).state.is_over());
    lab.bench.person(bouncier(&lab.bench));
    assert!(matches!(lab.bench.ended(job), JobState::Outdated));
    lab.bench.quiet(KEEP);
    assert_eq!(lab.beside(), Vec::<PathBuf>::new());
    // Это не беда, о которой стоит рассказывать.
    assert_eq!(lab.bench.engine.ahead().physics.problem(), None);
}

/// Кеш очистили посреди записи: черновик стёрли вместе со всем, и запись начинают сначала.
#[test]
fn clearing_the_cache_only_makes_it_start_again() {
    let lab = Lab::new();
    lab.paper.waits(true);
    let job = lab.asks("cache");
    lab.waits_for_the_middle(0);
    let cache = lab.folders.shelf().cache.unwrap();
    let erase = || std::fs::remove_dir_all(&cache).unwrap();
    lab.gates.clears(&[CacheKind::Physics], erase);
    lab.paper.waits(false);
    assert_eq!(done(lab.bench.ended(job))["was_ready"], false);
    assert_eq!(lab.paper.begun(), 2);
    assert_eq!(KeptShelf::files_in(&cache).len(), 1);
}

/// Проект ещё не записывали, падать некому, папку не завести: каждая беда названа, и помнят последнюю.
#[test]
fn every_trouble_has_its_name() {
    let lab = Lab::new();
    let why = |state| match state {
        JobState::Failed { refusal } => refusal.reason.unwrap(),
        other => panic!("ждали отказа: {other:?}"),
    };
    let beside = lab.folders.shelf().beside_project.unwrap();
    std::fs::write(&beside, "здесь лежит файл, а не папка").unwrap();
    let state = lab.bench.ended(lab.asks("project"));
    assert_eq!(*why(state), *kernel::reasons::RESULT_NOT_STORED);
    let known = &lab.bench.engine.ahead().physics;
    assert!(known.problem().is_some());
    std::fs::remove_file(&beside).unwrap();
    lab.keeps("project");
    assert_eq!(known.problem(), None);

    let empty = Opened::new(Project::new(Default::default()));
    lab.bench.host.open(empty).unwrap();
    let state = lab.bench.ended(lab.asks("project"));
    assert_eq!(*why(state), *kernel::reasons::PHYSICS_NOTHING);

    let homeless = Bench::with(|tools| tools.workshop = Arc::new(Folders::of_unsaved()));
    homeless.host.open(Opened::new(falling_film())).unwrap();
    let job = homeless.orders(homeless.owner, KEEP, json!({ "place": "project" }));
    assert_eq!(
        *why(homeless.ended(job)),
        *kernel::reasons::PROJECT_NOT_NAMED
    );
}

/// Проект сохранили под другим именем, и посчитанное едет за ним само. Чужого не берут, лежащего на новом месте не трогают, а прежнее остаётся.
#[test]
fn the_files_follow_the_project() {
    let lab = Lab::new();
    let home = lab.folders.folder.path().to_owned();
    let [one, two, three] =
        ["one.fcreator", "two.fcreator", "three.fcreator"].map(|name| home.join(name));
    let put = |place: &str, text: &str| {
        let path = home.join(place);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let read = |place: &str| std::fs::read_to_string(home.join(place)).ok();
    put("one Physics/00000000000000aa.physics", "first");
    put("one Physics/00000000000000bb.physics", "second");
    put("one Physics/notes.txt", "mine");
    put("two Physics/00000000000000bb.physics", "already here");

    let known = lab.bench.engine.ahead().physics.clone();
    let edition = known.kept.edition();
    known.has_moved(&one, &two);
    known.has_moved(&two, &three);
    until("переезда", &|| known.trips().is_empty());
    let brought = |folder: &str| {
        [
            "00000000000000aa.physics",
            "00000000000000bb.physics",
            "notes.txt",
        ]
        .map(|name| read(&format!("{folder}/{name}")))
    };
    let here = |text: &str| Some(text.to_owned());
    assert_eq!(
        brought("two Physics"),
        [here("first"), here("already here"), None]
    );
    assert_eq!(
        brought("three Physics"),
        [here("first"), here("already here"), None]
    );
    assert_eq!(read("one Physics/00000000000000aa.physics"), here("first"));
    assert_ne!(known.kept.edition(), edition, "показ берёт монтаж заново");

    // Не вышло — помнят и беду, и сам переезд: просьба довезёт.
    put("four Physics", "здесь лежит файл, а не папка");
    known.has_moved(&three, &home.join("four.fcreator"));
    until("беды", &|| known.problem().is_some());
    assert_eq!(known.trips().len(), 1);
    std::fs::remove_file(home.join("four Physics")).unwrap();
    let told = done(
        lab.bench
            .ended(lab.bench.orders(lab.bench.owner, MOVE, json!({}))),
    );
    assert_eq!(told["copied"], 2);
    assert_eq!((known.trips().len(), known.problem()), (0, None));
}

/// Видеокарта и полки проверки.
struct Shop(Kit);

impl Workshop for Shop {
    fn kit(&self) -> Result<Kit, Refusal> {
        Ok(self.0.clone())
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        Ok(self.0.shelves.clone())
    }
}

/// Настоящий расчёт: пока идёт показ, работа стоит на паузе, а потом файл дописан и физика из него та же.
#[test]
fn the_real_physics_gives_way_to_the_show_and_reaches_the_file() {
    let folders = Folders::new();
    let gpu = media_engine::test_support::gpu();
    let kit = Kit {
        neural: media_engine::Neural::start(gpu.clone(), || {}).unwrap(),
        gpu,
        shelves: folders.shelves().unwrap(),
        prepared: Default::default(),
        trials: folders.for_file().unwrap().trials,
        overheard: Default::default(),
        solids: None,
    };
    let mut attention = None;
    let bench = Bench::with(|tools| {
        tools.workshop = Arc::new(Shop(kit));
        records_with(tools, &folders, by_the_works());
        attention = Some(tools.attention.clone());
    });
    let attention = attention.unwrap();
    bench.host.open(Opened::new(falling_film())).unwrap();
    let job = {
        attention.watch(attention::Sight {
            is_playing: true,
            ..still()
        });
        let job = bench.orders(bench.owner, KEEP, json!({ "place": "project" }));
        bench.wait(job, "паузы", |state| *state == JobState::Paused);
        attention.watch(still());
        job
    };
    let kept = done(bench.ended(job));
    assert!(kept["bytes"].as_u64().unwrap() > 1_000, "{kept}");
    let beside = folders.shelf().beside_project.unwrap();
    let [file] = &KeptShelf::files_in(&beside)[..] else {
        panic!("файл один");
    };
    assert!(is_whole(file));
    let again = bench.orders(bench.owner, KEEP, json!({ "place": "project" }));
    assert_eq!(done(bench.ended(again))["was_ready"], true);
}

/// Файл начинается своей меткой и не пуст: целиком его проверяет сам движок, когда берёт готовым.
fn is_whole(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|bytes| bytes.starts_with(b"FASTICUT-FL1"))
}
