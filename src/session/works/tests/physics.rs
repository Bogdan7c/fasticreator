//! Физика файлом: от просьбы до файла на своём месте, уборка лишнего, переезд вместе с проектом и всё, что бывает посреди дела.
mod random;

use super::{card::still, *};
use crate::{
    engine::{
        ahead::{KnownFrames, KnownProxies},
        format_trials::FormatTrials,
        ports::{Kit, Workshop},
        shelves::Shelves,
        solids::{KeptShelf, MontagePhysics},
    },
    model::{
        ids::ClipId,
        physics::{Physics, PhysicsKnob, PhysicsRole},
    },
    session::{
        project::{Beside, Destination, Next, ProjectHome, write},
        services::ahead::{
            Ahead, Makers,
            physics::{
                forget::FORGET,
                keep::KEEP,
                place::{Documents, Hold, Homestead},
                recorder::{
                    Recorder, by_the_works,
                    fake::{Folders, Paper, falling_film},
                },
                travel::MOVE,
            },
        },
    },
};
use document::editor::PhysicsEdit;
use kernel::Cause;
use property::KnobValue;
use protocol::{MakeVariant, VariantId};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Окно с настоящим файлом проекта и подставным расчётом.
struct Lab {
    bench: Bench,
    paper: Paper,
    folders: Arc<Folders>,
    home: ProjectHome,
    /// Пока так, право и документы у места спрашивают через ворота проверки.
    turnstile: Arc<Turnstile>,
}

/// Настоящее место рядом с проектом, в дверях которого проверка может что-нибудь сделать: нажать «Стоп» именно теперь.
struct Turnstile {
    beside: Arc<Beside>,
    at_documents: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Сколько раз просили право на папку: при этом читают проект.
    holds: AtomicUsize,
}

impl Homestead for Turnstile {
    fn folder(&self) -> Option<PathBuf> {
        self.beside.folder()
    }

    fn hold(&self) -> Result<Hold, Refusal> {
        self.holds.fetch_add(1, Ordering::SeqCst);
        self.beside.hold()
    }

    fn documents(&self) -> Option<Documents> {
        if let Some(act) = self.at_documents.lock().unwrap().take() {
            act();
        }
        self.beside.documents()
    }

    fn has_arrived(&self, from: &Path) {
        self.beside.has_arrived(from);
    }
}

/// Физику считает и пишет вот этот, а рядом с проектом хозяйничает `place`.
fn records_with(
    tools: &mut Tools,
    (drafts, recorder): (PathBuf, Recorder),
    place: Arc<dyn Homestead>,
) {
    tools.drafts = DraftBook::at(drafts);
    let makers = Makers {
        recorder,
        ..fake::makers()
    };
    let known = (KnownProxies::absent(), KnownFrames::absent());
    let gates = tools.media.cache.gates();
    tools.ahead = Ahead::new(makers, known, place, gates, &tools.attention);
}

impl Lab {
    /// Проект открыт, но ещё не записан.
    fn unsaved() -> Self {
        Self::beside(Arc::new(Folders::new()))
    }

    /// Ещё одно окно в той же папке.
    fn beside(folders: Arc<Folders>) -> Self {
        let paper = Paper::default();
        let home = ProjectHome::default();
        let turnstile = Arc::new(Turnstile {
            beside: Beside::of(home.clone()),
            at_documents: Mutex::default(),
            holds: AtomicUsize::default(),
        });
        let bench = Bench::with(|tools| {
            tools.workshop = folders.clone();
            let drafts = folders.folder.path().join("drafts");
            records_with(tools, (drafts, paper.recorder()), turnstile.clone());
        });
        let lab = Self {
            bench,
            paper,
            folders,
            home,
            turnstile,
        };
        let film = Next::New(Box::new(falling_film()));
        lab.replaces(film);
        let known = &lab.bench.engine.ahead().physics;
        lab.turnstile.beside.serve(&lab.bench.host, known);
        lab
    }

    fn new() -> Self {
        let lab = Self::unsaved();
        lab.saves_as("film");
        lab
    }

    fn replaces(&self, next: Next) {
        let host = &self.bench.host;
        let parting = host.parting_with_all();
        self.home.replace(host, next, parting).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folders.folder.path().join(format!("{name}.fcreator"))
    }

    fn writes(&self, to: Destination) {
        let host = &self.bench.host;
        write(host, &self.home, to, host.project_turn(), Cause::kernel()).unwrap();
    }

    fn saves_as(&self, name: &str) {
        self.writes(Destination::free(&self.file(name)));
        self.settles();
    }

    fn saves(&self) {
        self.writes(Destination::OwnFile);
        self.settles();
    }

    /// Закрывает проект без записи и открывает его заново: отменять после этого нечего.
    fn reopens(&self, name: &str) {
        let blank = Next::New(Box::new(Project::new(Default::default())));
        self.replaces(blank);
        let file = self.home.read(self.file(name)).unwrap();
        self.replaces(Next::File(Box::new(file)));
    }

    /// После записи прибираются сами, и физика едет за проектом тоже сама. Ждут, пока всё это кончится.
    fn settles(&self) {
        let known = &self.bench.engine.ahead().physics;
        until("уборки", &|| !known.has_errands());
        self.bench.quiet(KEEP);
    }

    fn beside_of(&self, name: &str) -> Vec<PathBuf> {
        KeptShelf::files_in(&self.folders.beside(&format!("{name}.fcreator"))).unwrap()
    }

    fn asks(&self, action: &str, input: Value) -> JobId {
        self.bench.orders(self.bench.owner, action, input)
    }

    fn keeps(&self) -> Value {
        done(self.bench.ended(self.asks(KEEP, json!({}))))
    }

    /// Просит записать и ждёт, пока запись не встанет на половине.
    fn begins(&self) -> JobId {
        let begun = self.paper.begun();
        self.paper.waits(true);
        let job = self.asks(KEEP, json!({}));
        until("половины", &|| self.paper.begun() > begun);
        job
    }

    fn stops(&self, job: JobId) {
        let session = self.bench.host.session();
        session.cancel_job(self.bench.owner, job).unwrap();
        self.bench.ended(job);
        self.bench.quiet(KEEP);
    }

    /// Другая упругость — другое падение.
    fn bounces(&self, bounce: f32) {
        let clip = falling(&self.bench);
        let values = [(PhysicsKnob::Bounce.id(), KnobValue::Number(bounce))];
        let edit = PhysicsEdit::Values(values.into());
        self.bench.person(EditorCommand::EditPhysics { clip, edit });
    }

    fn refusal(&self, job: JobId) -> Refusal {
        match self.bench.ended(job) {
            JobState::Failed { refusal } => refusal,
            other => panic!("ждали отказа: {other:?}"),
        }
    }

    fn why(&self, job: JobId) -> String {
        self.refusal(job).reason.unwrap().into()
    }

    fn branches(&self, name: &str) -> VariantId {
        let wanted = MakeVariant {
            name: name.to_owned(),
            parent: VariantId::MAIN,
            at: None,
        };
        let session = self.bench.host.session();
        session.make_variant(self.bench.owner, &wanted).unwrap().id
    }

    /// Просит убрать физику монтажа и ждёт вопроса: она нужна ещё кому-то.
    fn is_asked(&self, input: Value) -> Refusal {
        let refusal = self.refusal(self.asks(FORGET, input));
        let needed = kernel::reasons::PHYSICS_NEEDED_ELSEWHERE;
        assert_eq!(refusal.reason.as_deref(), Some(needed));
        refusal
    }

    fn removes(&self, input: Value) -> Value {
        done(self.bench.ended(self.asks(FORGET, input)))["removed"].clone()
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

fn falling(bench: &Bench) -> ClipId {
    let film = bench.document();
    let mut clips = film.clips_everywhere();
    clips.find(|clip| clip.name() == "Буква").unwrap().id()
}

/// Файл встал рядом с проектом, второй раз его не пишут, а новое падение ложится рядом с прежним. Закрыли, не записав, — расчёт записанного проекта на месте.
#[test]
fn a_new_fall_never_replaces_the_one_the_project_refers_to() {
    let lab = Lab::new();
    let kept = lab.keeps();
    assert_eq!(kept["was_ready"], false);
    let [first] = &lab.beside_of("film")[..] else {
        panic!("файл один");
    };
    assert_eq!(
        kept["physics"],
        first.file_stem().unwrap().to_str().unwrap()
    );
    assert_eq!(
        (&lab.keeps()["was_ready"], lab.paper.begun()),
        (&json!(true), 1)
    );

    lab.bounces(0.9);
    assert_eq!(lab.keeps()["was_ready"], false);
    assert_eq!(lab.beside_of("film").len(), 2);
    lab.reopens("film");
    assert_eq!(
        lab.keeps()["was_ready"],
        true,
        "записанный проект играет из своего"
    );
}

/// Прежний расчёт уходит только после записи проекта и только когда ни отмене, ни другой ветке он не нужен.
#[test]
fn what_nobody_refers_to_goes_after_the_project_is_saved() {
    let lab = Lab::new();
    lab.keeps();
    let first = lab.beside_of("film");
    lab.bounces(0.9);
    lab.keeps();
    let both = lab.beside_of("film");
    lab.saves();
    assert_eq!(lab.beside_of("film"), both, "отмена ещё вернёт прежнее");
    lab.reopens("film");
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    // Рядом человек держит своё, а прежняя версия программы бросила запись на полпути.
    let beside = lab.folders.beside("film.fcreator");
    let left = beside.join(format!("00000000000000aa.{}-part", u32::MAX));
    let notes = beside.join("notes-part");
    for path in [&left, &notes] {
        fs::write(path, "FASTICUT-FL1").unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3_600);
        file.set_modified(long_ago).unwrap();
    }
    lab.saves();
    let after = lab.beside_of("film");
    assert_eq!(after.len(), 1);
    assert_ne!(after, first);
    assert!(notes.exists() && !left.exists());

    // Другая ветка падает по-своему, и её расчёт главной не мешает.
    let branch = lab.branches("Мягче");
    lab.bounces(0.2);
    lab.keeps();
    lab.saves();
    lab.reopens("film");
    lab.bench.person(EditorCommand::AddMarker {
        at: Time::try_from_secs_f64(0.5).unwrap(),
    });
    lab.saves();
    assert_eq!(
        lab.beside_of("film").len(),
        2,
        "ветке {branch:?} нужен прежний"
    );
}

/// «Remove from project» удаляет своё сразу, а о том, что нужно и другой ветке, сперва спрашивает. Согласие годится только на показанный вопрос.
#[test]
fn removing_a_shared_fall_needs_a_second_word() {
    let lab = Lab::new();
    lab.keeps();
    assert_eq!(lab.removes(json!({})), 1);
    assert!(
        !lab.folders.beside("film.fcreator").exists(),
        "папка опустела"
    );
    assert_eq!(lab.removes(json!({})), 0);

    lab.keeps();
    let branch = lab.branches("Другая");
    let refusal = lab.is_asked(json!({}));
    assert_eq!(refusal.details["variants"], json!([branch]));
    assert_eq!(
        refusal.details["places"],
        json!([protocol::Place::root(branch)])
    );
    let first = refusal.details["question"].clone();
    // Тот же вопрос от другой ветки — уже другой вопрос, и от другого падения тоже.
    let other = lab.is_asked(json!({ "agreed": first, "variant": branch }));
    assert_ne!(other.details["question"], first);
    lab.bounces(0.9);
    lab.keeps();
    let third = lab.branches("Третья");
    let second = lab.is_asked(json!({ "agreed": first }));
    assert_eq!(second.details["variants"], json!([third]));
    assert_ne!(second.details["question"], first);
    assert_eq!(lab.beside_of("film").len(), 2);
    let agreed = json!({ "agreed": second.details["question"] });
    assert_eq!(lab.removes(agreed), 1, "прежний нужен другой ветке");
    assert_eq!(lab.beside_of("film").len(), 1);
}

/// Буква прыгает под барабан: играют её под звуком, а нужен ли файл, решают по одному документу. Свой собственный монтаж из-за этого соседним не становится.
#[test]
fn a_fall_moved_by_a_sound_is_removed_without_questions() {
    let lab = Lab::new();
    let film = crate::session::services::media::fake::film_that_listens();
    let clip = {
        let mut clips = film.clips_everywhere();
        let jumps = clips.find(|clip| clip.name() == "Под барабан");
        jumps.unwrap().id()
    };
    lab.replaces(Next::New(Box::new(film)));
    let edit = PhysicsEdit::Add(Box::new(Physics::new(PhysicsRole::Solid)));
    lab.bench.person(EditorCommand::EditPhysics { clip, edit });
    lab.saves_as("drum");
    let prints = || {
        let known = lab.bench.host.session().view(lab.bench.owner);
        let (known, document) = (known.unwrap().knowledge, lab.bench.document());
        let heard = known.hear(&document);
        let print = |film: &Project| MontagePhysics::of_document(film).unwrap().print();
        (print(&heard), print(&document))
    };
    until("барабана", &|| {
        let (heard, plain) = prints();
        heard != plain
    });
    lab.keeps();
    assert_eq!(lab.beside_of("drum").len(), 1);
    lab.saves();
    assert_eq!(lab.beside_of("drum").len(), 1, "и уборка его не трогает");
    assert_eq!(lab.removes(json!({})), 1);
}

/// Пока файл держало первое окно, проект в нём стал другим. Второе получило право — и сперва читает, на что ссылается эта запись.
#[test]
fn the_next_owner_reads_the_project_before_it_tidies() {
    let first = Lab::new();
    first.keeps();
    let second = Lab::beside(first.folders.clone());
    second.reopens("film");
    first.bounces(0.9);
    first.keeps();
    first.saves();
    let both = first.beside_of("film");
    assert_eq!(both.len(), 2);
    first.home.let_go();
    let unneeded = json!({ "what": "unneeded" });
    assert_eq!(second.removes(unneeded.clone()), 0);
    assert_eq!(second.beside_of("film"), both);
    // «Remove from project» берёт только своё: новое падение нужно записанному проекту.
    assert_eq!(second.removes(json!({})), 1);
    assert_eq!(second.beside_of("film").len(), 1);

    // Запись не прочлась — на что она ссылается, неизвестно, и права на папку нет.
    fs::write(second.file("film"), "{").unwrap();
    let not_read = second.why(second.asks(FORGET, unneeded));
    assert_eq!(*not_read, *kernel::reasons::FILE_NOT_READ);
}

/// «film.fcut» и «film.fcreator» держат физику в одной папке. Что нужно соседу, нужно и нам, а чего у него не прочесть, о том спрашивают.
#[test]
fn a_project_of_the_same_name_shares_the_folder() {
    let lab = Lab::new();
    lab.bounces(0.3);
    lab.keeps();
    lab.saves();
    let neighbour = lab.file("film").with_extension("fcut");
    fs::copy(lab.file("film"), &neighbour).unwrap();
    lab.bounces(0.9);
    lab.keeps();
    lab.saves();
    lab.reopens("film");
    let both = lab.beside_of("film");
    let unneeded = json!({ "what": "unneeded" });
    assert_eq!(lab.removes(unneeded.clone()), 0);
    assert_eq!(lab.removes(json!({})), 1, "своё убирают без вопросов");
    assert_eq!(lab.beside_of("film").len(), 1);

    // Вернулись к тому же падению, что и у соседа.
    lab.bounces(0.3);
    let refusal = lab.is_asked(json!({}));
    assert_eq!(refusal.details["projects"], json!(["film.fcut"]));
    assert_eq!(refusal.details["places"], json!([]));

    fs::write(&neighbour, "{").unwrap();
    assert_eq!(lab.removes(unneeded), 0);
    let refusal = lab.is_asked(json!({}));
    assert_eq!(refusal.details["projects"], json!(["film.fcut"]));
    assert_eq!(lab.beside_of("film").len(), 1);
    let agreed = json!({ "agreed": refusal.details["question"] });
    assert_eq!(lab.removes(agreed), 1);
    assert_ne!(lab.beside_of("film"), both);
}

/// Сосед открыт в другом окне: закрепить физику там могли, а сохранить проект ещё нет. Пока он открыт, сами не убирают ничего, а человека спрашивают.
#[test]
fn an_open_neighbour_may_need_more_than_it_has_saved() {
    let lab = Lab::new();
    lab.keeps();
    let other = Lab::beside(lab.folders.clone());
    other.replaces(Next::New(Box::new(Project::new(Default::default()))));
    let neighbour = lab.file("film").with_extension("fcut");
    other.writes(Destination::free(&neighbour));
    other.settles();
    let refusal = lab.is_asked(json!({}));
    assert_eq!(refusal.details["projects"], json!(["film.fcut"]));

    lab.bounces(0.9);
    lab.keeps();
    lab.saves();
    lab.reopens("film");
    let unneeded = json!({ "what": "unneeded" });
    assert_eq!(lab.removes(unneeded.clone()), 0);
    assert_eq!(lab.beside_of("film").len(), 2);
    other.home.let_go();
    assert_eq!(lab.removes(unneeded), 1);
}

/// Рядом с проектом физики нет: ради уборки не читают ни его самого, ни соседей.
#[test]
fn nothing_is_read_where_nothing_was_kept() {
    let lab = Lab::new();
    lab.saves();
    assert_eq!(lab.removes(json!({ "what": "unneeded" })), 0);
    assert_eq!(lab.turnstile.holds.load(Ordering::SeqCst), 0);
    lab.keeps();
    lab.saves();
    assert!(lab.turnstile.holds.load(Ordering::SeqCst) > 0);
}

/// Второе окно с тем же проектом не пишет рядом с ним и ничего не удаляет: хозяин у папки один.
#[test]
fn the_second_window_leaves_the_folder_alone() {
    let first = Lab::new();
    first.keeps();
    let second = Lab::beside(first.folders.clone());
    second.reopens("film");
    second.bounces(0.9);
    let not_ours = kernel::reasons::FILE_OPEN_ELSEWHERE;
    assert_eq!(*second.why(second.asks(KEEP, json!({}))), *not_ours);
    assert_eq!(*second.why(second.asks(FORGET, json!({}))), *not_ours);
    assert_eq!(first.beside_of("film").len(), 1);
    // Первое закрыли — хозяин теперь второе.
    first.home.let_go();
    assert_eq!(second.keeps()["was_ready"], false);
    assert_eq!(*first.why(first.asks(KEEP, json!({}))), *not_ours);
}

/// «Стоп» нажали, когда уже решили, что удалять: не удалено ничего.
#[test]
fn a_stopped_work_removes_nothing() {
    let lab = Lab::new();
    lab.keeps();
    let (host, owner) = (lab.bench.host.clone(), lab.bench.owner);
    let (names, named) = std::sync::mpsc::channel();
    let stop = move || {
        let job = named.recv().unwrap();
        host.session().cancel_job(owner, job).unwrap();
    };
    *lab.turnstile.at_documents.lock().unwrap() = Some(Box::new(stop));
    let job = lab.asks(FORGET, json!({}));
    names.send(job).unwrap();
    assert!(matches!(lab.bench.ended(job), JobState::Cancelled));
    lab.bench.quiet(KEEP);
    assert_eq!(lab.beside_of("film").len(), 1);
}

/// Велели остановиться — ни файла, ни черновика, ни пустой папки рядом с проектом, а прежний файл цел.
#[test]
fn a_stopped_recording_leaves_nothing_behind() {
    let lab = Lab::new();
    let job = lab.begins();
    let share = lab.bench.engine.ahead().physics.working().unwrap();
    assert!((share - 0.5).abs() < f32::EPSILON);
    lab.stops(job);
    assert!(!lab.folders.beside("film.fcreator").exists());
    assert_eq!(lab.bench.engine.ahead().physics.working(), None);

    lab.paper.waits(false);
    lab.keeps();
    let before = lab.beside_of("film");
    lab.bounces(0.9);
    lab.stops(lab.begins());
    assert_eq!(lab.beside_of("film"), before);
}

/// Проект сохранили в другом месте, пока физику писали: новая ложится рядом с новым файлом, а прежняя копия проекта цела.
#[test]
fn a_recording_follows_the_project_that_moved() {
    let lab = Lab::new();
    lab.keeps();
    let before = lab.beside_of("film");
    lab.bounces(0.9);
    let job = lab.begins();
    lab.writes(Destination::free(&lab.file("second")));
    lab.paper.waits(false);
    assert_eq!(done(lab.bench.ended(job))["was_ready"], false);
    lab.settles();
    assert_eq!(lab.beside_of("film"), before);
    // И новое, и то, что приехало следом.
    assert_eq!(lab.beside_of("second").len(), 2);
}

/// Правка, до которой падающим нет дела, записи не мешает. Другое падение — и прежнее уже никому не нужно.
#[test]
fn only_another_fall_makes_the_recording_outdated() {
    let lab = Lab::new();
    let job = lab.begins();
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    std::thread::sleep(Duration::from_millis(30));
    assert!(!lab.bench.job(job).state.is_over());
    lab.bounces(0.9);
    assert!(matches!(lab.bench.ended(job), JobState::Outdated));
    lab.bench.quiet(KEEP);
    assert_eq!(lab.beside_of("film"), Vec::<PathBuf>::new());
    // Это не беда, о которой стоит рассказывать.
    assert_eq!(lab.bench.engine.ahead().physics.problem(), None);
}

/// Файл испортили: «готово» о нём не говорят, а просьба пишет его заново под тем же именем.
#[test]
fn a_spoiled_file_is_written_again() {
    let lab = Lab::new();
    lab.keeps();
    let file = lab.beside_of("film").remove(0);
    let whole = fs::read(&file).unwrap();
    let mut spoiled = whole.clone();
    spoiled[14] ^= 0x55;
    fs::write(&file, spoiled).unwrap();
    let kept = lab.keeps();
    assert_eq!(
        (&kept["was_ready"], &kept["trouble"]),
        (&json!(false), &json!("damaged"))
    );
    assert_eq!(fs::read(&file).unwrap(), whole);
    assert_eq!(lab.keeps()["trouble"], Value::Null);
}

/// Букву перекрасили: падение то же самое, и считать его не надо. Но записать под новым видом надо: иначе на другом компьютере его не узнали бы.
#[test]
fn a_repainted_fall_is_kept_without_counting() {
    let lab = Lab::new();
    lab.keeps();
    let former = lab.beside_of("film");
    let clip = falling(&lab.bench);
    let mut style = lab.bench.document().clip(clip).unwrap().style().clone();
    style.opacity = 50.0;
    lab.bench
        .person(EditorCommand::SetClipStyle { clip, style });
    assert_eq!(lab.keeps()["was_ready"], true);
    assert_eq!(lab.paper.begun(), 1, "не считали");
    let both = lab.beside_of("film");
    assert!(both.len() == 2 && both.contains(&former[0]));
    lab.saves();
    lab.reopens("film");
    assert_eq!(lab.removes(json!({ "what": "unneeded" })), 1);
    assert!(!lab.beside_of("film").contains(&former[0]));
}

/// Проект ещё не записывали, падать некому, папку не завести: каждая беда названа, и помнят последнюю.
#[test]
fn every_trouble_has_its_name() {
    let lab = Lab::unsaved();
    let nameless = lab.why(lab.asks(KEEP, json!({})));
    assert_eq!(*nameless, *kernel::reasons::PROJECT_NOT_NAMED);
    lab.saves_as("film");
    let beside = lab.folders.beside("film.fcreator");
    fs::write(&beside, "здесь лежит файл, а не папка").unwrap();
    let state = lab.why(lab.asks(KEEP, json!({})));
    assert_eq!(*state, *kernel::reasons::RESULT_NOT_STORED);
    let known = &lab.bench.engine.ahead().physics;
    assert!(known.problem().is_some());
    fs::remove_file(&beside).unwrap();
    lab.keeps();
    assert_eq!(known.problem(), None);

    let empty = Next::New(Box::new(Project::new(Default::default())));
    lab.replaces(empty);
    let state = lab.why(lab.asks(KEEP, json!({})));
    assert_eq!(*state, *kernel::reasons::PHYSICS_NOTHING);
}

/// Проект сохранили под другим именем, и посчитанное едет за ним само. Чужого не берут, а прежнее остаётся. Не доехало — помнят об этом и после перезапуска.
#[test]
fn the_files_follow_the_project() {
    let lab = Lab::new();
    lab.keeps();
    let beside = |name: &str| lab.folders.beside(&format!("{name}.fcreator"));
    fs::write(beside("film").join("notes.txt"), "mine").unwrap();
    let known = lab.bench.engine.ahead().physics.clone();
    let edition = known.kept.edition();
    lab.saves_as("second");
    assert_eq!(lab.beside_of("second").len(), 1);
    assert!(!beside("second").join("notes.txt").exists());
    assert_eq!(lab.beside_of("film").len(), 1);
    assert_ne!(known.kept.edition(), edition, "показ берёт монтаж заново");

    // Класть некуда: помнят и беду, и сам переезд.
    fs::write(beside("third"), "здесь лежит файл, а не папка").unwrap();
    lab.writes(Destination::free(&lab.file("third")));
    until("беды", &|| known.problem().is_some());
    lab.bench.quiet(KEEP);
    assert_eq!(known.trips().len(), 1);
    // Сохранили ещё раз: едут туда, где проект теперь, а не туда, где он был между делом.
    fs::write(beside("fourth"), "и здесь файл").unwrap();
    lab.writes(Destination::free(&lab.file("fourth")));
    lab.bench.quiet(KEEP);
    let sources: Vec<_> = known.trips().into_iter().map(|trip| trip.from).collect();
    assert!(sources.contains(&beside("second")), "{sources:?}");

    // Программу закрыли. О недовезённом сказано в самом файле, и просьба его довозит.
    lab.reopens("fourth");
    let sources: Vec<_> = known.trips().into_iter().map(|trip| trip.from).collect();
    assert!(sources.contains(&beside("second")), "{sources:?}");
    std::thread::sleep(Duration::from_millis(30));
    assert!(beside("fourth").is_file(), "сама она в дорогу не пускается");
    fs::remove_file(beside("fourth")).unwrap();
    assert_eq!(
        done(lab.bench.ended(lab.asks(MOVE, json!({}))))["copied"],
        1
    );
    assert_eq!(lab.beside_of("fourth").len(), 1);
    assert!(known.trips().is_empty());
    lab.bench
        .person(EditorCommand::AddMarker { at: Time::ZERO });
    lab.saves();
    let text = fs::read_to_string(lab.file("fourth")).unwrap();
    assert!(!text.contains("physics_left_at"));
}

/// Диска с прежним проектом нет на месте: это не «везти нечего», и напоминание остаётся. Вернулся диск — физику довозят.
#[test]
fn a_missing_disk_is_not_an_empty_folder() {
    let lab = Lab::new();
    lab.keeps();
    let beside = |name: &str| lab.folders.beside(&format!("{name}.fcreator"));
    fs::write(beside("second"), "здесь лежит файл, а не папка").unwrap();
    let known = lab.bench.engine.ahead().physics.clone();
    lab.writes(Destination::free(&lab.file("second")));
    until("беды", &|| known.problem().is_some());
    lab.bench.quiet(KEEP);
    fs::remove_file(beside("second")).unwrap();

    let drawer = lab.folders.folder.path().join("disk");
    fs::create_dir(&drawer).unwrap();
    let parts = [beside("film"), lab.file("film")];
    let taken = parts
        .each_ref()
        .map(|path| drawer.join(path.file_name().unwrap()));
    for (path, taken) in parts.iter().zip(&taken) {
        fs::rename(path, taken).unwrap();
    }
    let reason = lab.why(lab.asks(MOVE, json!({})));
    assert_eq!(*reason, *kernel::reasons::PHYSICS_NOT_BROUGHT);
    assert_eq!(known.trips().len(), 1);
    for (path, taken) in parts.iter().zip(&taken) {
        fs::rename(taken, path).unwrap();
    }
    let brought = done(lab.bench.ended(lab.asks(MOVE, json!({}))));
    assert_eq!(brought["copied"], 1);
    assert!(known.trips().is_empty());
}

/// Одного из прежних мест нет насовсем. Остальные везут, о пропавшем говорят отдельно и помнят, а закрепить физику это не мешает.
#[test]
fn a_place_that_is_gone_does_not_hold_the_others() {
    let lab = Lab::new();
    lab.keeps();
    lab.saves_as("second");
    fs::remove_file(&lab.beside_of("second")[0]).unwrap();
    let gone = lab.folders.folder.path().join("gone").join("lost.fcreator");
    let known = lab.bench.engine.ahead().physics.clone();
    known.opens(Some(&lab.file("second")), &[gone.clone(), lab.file("film")]);
    let edition = known.kept.edition();
    let JobState::Failed { refusal } = lab.bench.ended(lab.asks(MOVE, json!({}))) else {
        panic!("о пропавшем месте молчать нельзя");
    };
    assert_eq!(
        refusal.reason.as_deref(),
        Some(kernel::reasons::PHYSICS_NOT_BROUGHT)
    );
    assert_eq!(refusal.details["is_absent"], true);
    assert_eq!(refusal.details["copied"], 1);
    assert_eq!(known.problem(), Some(refusal));
    assert_eq!(lab.beside_of("second").len(), 1);
    let left: Vec<_> = known.trips().into_iter().map(|trip| trip.project).collect();
    assert_eq!(left, [gone]);
    assert_ne!(known.kept.edition(), edition, "на файлы смотрят заново");
    assert_eq!(lab.keeps()["was_ready"], true);
}

/// Один из файлов испорчен ещё на прежнем месте. Остальным он не помеха, и переезд на этом кончен.
#[test]
fn a_spoiled_file_does_not_hold_the_others() {
    let lab = Lab::new();
    lab.keeps();
    let spoiled = lab.beside_of("film").remove(0);
    lab.bounces(0.9);
    lab.keeps();
    let mut bytes = fs::read(&spoiled).unwrap();
    *bytes.last_mut().unwrap() ^= 0x40;
    fs::write(&spoiled, bytes).unwrap();
    lab.saves_as("second");
    let [brought] = &lab.beside_of("second")[..] else {
        panic!("доехал целый");
    };
    assert_ne!(brought.file_name(), spoiled.file_name());
    assert_eq!(lab.beside_of("film").len(), 2);
    let known = &lab.bench.engine.ahead().physics;
    assert!(known.trips().is_empty() && known.problem().is_none());
}

/// Прежнюю папку не прочесть: переезд удавшимся не называют.
#[test]
fn an_unreadable_folder_is_not_an_empty_one() {
    let lab = Lab::new();
    lab.keeps();
    let beside = lab.folders.beside("film.fcreator");
    fs::remove_dir_all(&beside).unwrap();
    fs::write(&beside, "вместо папки").unwrap();
    lab.bench
        .engine
        .ahead()
        .physics
        .has_moved(&lab.file("film"), &lab.file("second"));
    let known = &lab.bench.engine.ahead().physics;
    until("беды", &|| known.problem().is_some());
    let reason = known.problem().unwrap().reason.unwrap();
    assert_eq!(*reason, *kernel::reasons::PHYSICS_NOT_BROUGHT);
    assert_eq!(known.trips().len(), 1);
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
        trials: FormatTrials::within(folders.folder.path().to_owned(), "test card"),
        overheard: Default::default(),
        solids: None,
    };
    let mut attention = None;
    let home = Arc::new(fake::settled(&folders, falling_film()));
    let bench = Bench::with(|tools| {
        tools.workshop = Arc::new(Shop(kit));
        let drafts = folders.folder.path().join("drafts");
        records_with(tools, (drafts, by_the_works()), home);
        attention = Some(tools.attention.clone());
    });
    let attention = attention.unwrap();
    bench.host.open(Opened::new(falling_film())).unwrap();
    let job = {
        attention.watch(attention::Sight {
            is_playing: true,
            ..still()
        });
        let job = bench.orders(bench.owner, KEEP, json!({}));
        bench.wait(job, "паузы", |state| *state == JobState::Paused);
        attention.watch(still());
        job
    };
    let kept = done(bench.ended(job));
    assert!(kept["bytes"].as_u64().unwrap() > 1_000, "{kept}");
    let files = KeptShelf::files_in(&folders.beside("film.fcreator")).unwrap();
    assert_eq!(files.len(), 1);
    // Второй раз файл читают до конца и сверяют суммы.
    let again = bench.orders(bench.owner, KEEP, json!({}));
    assert_eq!(done(bench.ended(again))["was_ready"], true);
}
