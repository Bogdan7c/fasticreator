//! Закреплённая физика: файл играет то же самое, устаревший за верный не сходит, а испорченный ничего не ломает.
#![allow(clippy::unwrap_used)]
use super::{
    FinalBodies, KeepFailure, KeepPlace, KeptShelf, KeptStanding, MontagePhysics, Recording,
    ShownWorld, Stock,
    hit_tests::timeline,
    on_purpose,
    picture_tests::VIEW,
    stage_of,
    tests::{Stage, choice, range, seconds, stock},
    works::SolidsWorks,
};
use crate::model::knowledge::Knowledge;
use crate::{
    ahead::KnownKept,
    model::{
        ids::ClipId,
        physics::{MatterKind, Physics, PhysicsKnob as Knob, PhysicsRole},
        project::{ClipSpec, Project},
    },
    plan::{PlaybackPlan, Purpose},
    project_file,
    timeline::to_media_time,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, read_pixels},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Папка проекта, которая исчезает вместе с проверкой.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let own = format!("fasticreator-kept-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        // Следы прошлого запуска, если он упал.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn shelf(&self) -> KeptShelf {
        KeptShelf {
            beside_project: Some(self.0.join("Film Physics")),
            cache: Some(self.0.join("cache")),
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        let folder = fs::read_dir(self.0.join("Film Physics"));
        let files = folder.into_iter().flatten();
        files.map(|file| file.unwrap().path()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Не убралась — не беда: это временная папка.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Редактор, который только что открыл этот проект.
struct Desk {
    project: Project,
    works: SolidsWorks,
    stock: Stock,
}

impl Desk {
    fn open(project: &Project, folder: &Folder) -> Self {
        // Проект проходит через файл, как на другом компьютере.
        let project = project_file::decode(&project_file::encode(project).unwrap()).unwrap();
        let mut stock = stock();
        stock.shelves.physics = folder.shelf();
        Self {
            project,
            works: SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap(),
            stock,
        }
    }

    /// Тот же редактор, но видеопамяти под посчитанное у него почти нет.
    fn cramped(project: &Project, folder: &Folder) -> Self {
        Self {
            works: SolidsWorks::within(1, gpu(), Arc::new(|| {})).unwrap(),
            ..Self::open(project, folder)
        }
    }

    fn plan(&self) -> PlaybackPlan {
        let maker = self.works.maker(self.stock.clone());
        PlaybackPlan::snapshot_with(&self.project, &Knowledge::default(), Some(maker)).unwrap()
    }

    fn frame(&self, at: f64) -> Vec<u8> {
        let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
        let at = to_media_time(seconds(at));
        let frame = renderer.render(&timeline(&self.plan()), at, VIEW).unwrap();
        assert_eq!(frame.issues, vec![]);
        read_pixels(&frame).tight()
    }

    /// Пишет файл и ставит его на место, как это делает служба.
    fn keep(&self, place: KeepPlace) {
        let shelf = &self.stock.shelves.physics;
        let bodies = self.plan().bodies().unwrap();
        let bodies = FinalBodies::of(&self.works, &bodies).unwrap();
        let path = bodies.place_on(shelf, place).unwrap();
        shelf.make_room(place).unwrap();
        let draft = path.with_extension("draft");
        let recording = bodies.record(&draft, Arc::new(|| {}));
        ended(&recording).unwrap();
        assert!((recording.share() - 1.0).abs() < 1e-6);
        assert!(!bodies.is_ready_at(&path) && bodies.is_ready_at(&draft));
        fs::rename(&draft, &path).unwrap();
        bodies.stands_at(&path).unwrap();
    }

    fn standing(&self) -> KeptStanding {
        let bodies = self.plan().bodies().unwrap();
        ShownWorld::of(&bodies)
            .unwrap()
            .standing(&self.stock.shelves.physics)
            .unwrap()
    }

    /// Взята ли физика из файла, а не посчитана.
    fn is_read(&self, at: f64) -> bool {
        self.frame(at);
        let bodies = self.plan().bodies().unwrap();
        let stage = stage_of(&bodies).unwrap();
        stage.course().progress().kept().is_some()
    }
}

/// Ждёт, чем кончится запись. Зависшей её зовут по молчанию, как и служба: программная карта на занятой машине считает долго, но доля растёт.
fn ended(recording: &Recording) -> Result<(), KeepFailure> {
    let mut last = (recording.share(), Instant::now());
    loop {
        if let Some(outcome) = recording.outcome() {
            return outcome;
        }
        let share = recording.share();
        if share > last.0 {
            last = (share, Instant::now());
        }
        let silent = last.1.elapsed();
        assert!(silent < Duration::from_secs(60), "файл не пишется");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Всего понемногу: буквы, стекло, вода, дым.
fn everything() -> (Project, ClipId) {
    let mut stage = Stage::new();
    let frame = stage.project.settings().frame_size();
    let title = stage.title("FALL", [0.0, -300.0]);
    stage.set(title, Knob::Bounce, 60.0.into());
    stage.square(PhysicsRole::Brittle, [300.0, -200.0]);
    stage.put(
        ClipSpec::matter(MatterKind::Water, frame, range(0.0, 4.0)),
        [-400.0, -300.0],
    );
    stage.put(
        ClipSpec::matter(MatterKind::Smoke, frame, range(0.0, 4.0)),
        [500.0, 300.0],
    );
    (stage.project, title)
}

/// Одни буквы: где неважно, что именно падает, воду и дым программный Vulkan считал бы минутами.
fn letters() -> Project {
    let mut stage = Stage::new();
    let title = stage.title("FALL", [0.0, -300.0]);
    stage.set(title, Knob::Bounce, 60.0.into());
    stage.project
}

const MOMENTS: [f64; 4] = [0.4, 1.7, 3.9, 2.2];

#[test]
fn a_kept_fall_is_the_same_on_another_computer() {
    let folder = Folder::new("same");
    let (project, title) = everything();
    let first = Desk::open(&project, &folder);
    let counted = MOMENTS.map(|at| first.frame(at));
    assert_eq!(first.standing(), KeptStanding::default());
    first.keep(KeepPlace::Project);
    let standing = first.standing();
    assert!(standing.kept.is_some_and(|bytes| bytes > 1000));
    assert!(!standing.is_prepared && standing.outdated.is_empty());

    let other = Desk::open(&project, &folder);
    assert!(other.is_read(3.9));
    for (at, counted) in MOMENTS.iter().zip(&counted) {
        assert!(other.frame(*at) == *counted, "{at}: до последней точки");
    }
    // Удары и пути тоже приехали.
    let strikes = |desk: &Desk| {
        let bodies = desk.plan().bodies().unwrap();
        bodies.strikes_of(title, range(0.0, 5.0)).len()
    };
    assert!(strikes(&first) > 0);
    assert_eq!(strikes(&other), strikes(&first));
}

/// Файлы, закреплённые прежними версиями рядом с проектами, находят по имени, а его считают по отладочному виду клипов.
/// Новое поле в этом виде или другое имя структуры — и у всех людей физика посчитается заново.
#[test]
fn a_kept_file_is_named_as_in_earlier_versions() {
    let folder = Folder::new("name");
    let mut stage = Stage::new();
    let title = stage.title("FALL", [0.0, -300.0]);
    stage.set(title, Knob::Bounce, 60.0.into());
    stage.square(PhysicsRole::Brittle, [300.0, -200.0]);
    Desk::open(&stage.project, &folder).keep(KeepPlace::Project);
    let names: Vec<_> = folder
        .files()
        .iter()
        .map(|path| path.file_stem().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["8ff2fdab0e8e3b78"]);
}

/// Посчитанное впрок ложится в кеш и там же находится.
#[test]
fn a_prepared_fall_waits_in_the_cache() {
    let folder = Folder::new("cache");
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let desk = Desk::open(&stage.project, &folder);
    desk.keep(KeepPlace::Cache);
    assert!(folder.files().is_empty(), "проекта это не касается");
    let next = Desk::open(&stage.project, &folder);
    assert!(next.is_read(1.0));
    assert!(next.standing().is_prepared && next.standing().kept.is_none());
}

/// Лента не помещается в видеопамять: куски возвращают по одному, и файл всё равно дописывается.
#[test]
fn a_fall_too_long_for_the_memory_is_kept_whole() {
    let folder = Folder::new("cramped");
    // Букв хватает: выбрасывают куски ленты целиком, что бы на них ни лежало.
    let project = letters();
    let roomy = Desk::open(&project, &Folder::new("cramped-roomy"));
    Desk::cramped(&project, &folder).keep(KeepPlace::Project);
    let next = Desk::cramped(&project, &folder);
    assert!(next.is_read(0.4));
    for at in MOMENTS {
        assert!(next.frame(at) == roomy.frame(at), "{at}");
    }
}

/// Правка, которая меняет падение, делает файл устаревшим, и показывают не его. Правка вида оставляет его в деле.
#[test]
fn an_outdated_fall_is_never_shown() {
    let folder = Folder::new("outdated");
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    Desk::open(&stage.project, &folder).keep(KeepPlace::Project);

    stage.restyle(load, |style| style.opacity = 50.0);
    let pale = Desk::open(&stage.project, &folder);
    assert!(pale.is_read(2.0), "прозрачность падения не меняет");
    assert!(pale.standing().kept.is_some() && pale.standing().outdated.is_empty());

    stage.set(
        load,
        Knob::Throw,
        property::KnobValue::Vector2([400.0, 0.0]),
    );
    let thrown = Desk::open(&stage.project, &folder);
    assert!(!thrown.is_read(2.0));
    let standing = thrown.standing();
    assert_eq!((standing.kept, standing.outdated.len()), (None, 1));
    let alone = Folder::new("outdated-alone");
    let fresh = Desk::open(&stage.project, &alone);
    assert!(fresh.frame(2.0) == thrown.frame(2.0));
}

/// Файл обрезали, испортили или унесли, пока монтаж был открыт: кадр всё равно верный.
#[test]
fn a_broken_file_is_counted_again() {
    let folder = Folder::new("broken");
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.set(load, Knob::Bounce, 70.0.into());
    let first = Desk::open(&stage.project, &folder);
    let counted = first.frame(4.5);
    first.keep(KeepPlace::Project);
    let [file] = &folder.files()[..] else {
        panic!("файл один");
    };
    let whole = fs::read(file).unwrap();

    let open = Desk::open(&stage.project, &folder);
    assert!(open.is_read(0.5));
    fs::remove_file(file).unwrap();
    assert!(open.frame(4.5) == counted, "унесли посреди просмотра");

    let mut spoiled = whole.clone();
    spoiled[40..90].fill(0xa5);
    for (name, bytes) in [
        ("обрезан", &whole[..whole.len() / 2]),
        ("испорчен кусок", &spoiled[..]),
        ("не тот формат", b"hello, this is not physics at all"),
        ("пуст", b""),
    ] {
        fs::write(file, bytes).unwrap();
        let desk = Desk::open(&stage.project, &folder);
        assert!(desk.frame(4.5) == counted, "{name}");
    }
}

/// Любой байт файла могли подменить: программа отказывается от него, а не падает.
#[test]
fn a_hostile_file_cannot_hurt() {
    let folder = Folder::new("hostile");
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let desk = Desk::open(&stage.project, &folder);
    desk.keep(KeepPlace::Project);
    let files = folder.files();
    let whole = fs::read(&files[0]).unwrap();
    super::kept::survives(&whole, Path::new(&files[0]));
}

/// Черновик на время правок уступает закреплённому чистовику.
#[test]
fn a_kept_final_replaces_the_draft() {
    let folder = Folder::new("draft");
    let mut stage = Stage::new();
    let frame = stage.project.settings().frame_size();
    let water = ClipSpec::matter(MatterKind::Water, frame, range(0.0, 3.0));
    let water = stage.put(water, [0.0, -300.0]);
    stage.set(water, Knob::WhileEditing, choice("draft"));
    let exported = Desk::open(&stage.project, &folder);
    let last = exported.frame(2.0);
    let mut edited = Desk::open(&stage.project, &folder);
    edited.stock.purpose = Purpose::Editing;
    assert!(edited.frame(2.0) != last, "черновик грубее");
    exported.keep(KeepPlace::Project);
    let mut edited = Desk::open(&stage.project, &folder);
    edited.stock.purpose = Purpose::Editing;
    assert!(edited.frame(2.0) == last);
}

/// Монтаж, где падает одна буква с этим именем.
fn letter(name: &str) -> Project {
    let mut stage = Stage::new();
    let letter = ClipSpec::text(name, "o", range(0.0, 6.0));
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    let letter = stage.put(letter, [0.0, -300.0]);
    stage.set(letter, Knob::Pieces, choice("whole"));
    stage.project
}

/// Пишет физику этого монтажа в черновик рядом с проектом.
fn recorded(desk: &Desk, folder: &Folder) -> (Recording, FinalBodies, PathBuf) {
    let bodies = desk.plan().bodies().unwrap();
    let bodies = FinalBodies::of(&desk.works, &bodies).unwrap();
    let draft = folder.0.join("draft");
    let recording = bodies.record(&draft, Arc::new(|| {}));
    (recording, bodies, draft)
}

/// Пока видеокарта нужна глазам, ради файла не считают ни шага, а потом продолжают с того же места.
#[test]
fn a_recording_gives_way_and_goes_on() {
    let folder = Folder::new("held");
    let desk = Desk::open(&letters(), &folder);
    let (recording, bodies, draft) = recorded(&desk, &folder);
    recording.hold(true);
    // Начатая порция дойдёт до конца, и дальше ничего не движется.
    let settled = || {
        let share = recording.share();
        std::thread::sleep(Duration::from_millis(150));
        (recording.share() - share).abs() < f32::EPSILON
    };
    let started = Instant::now();
    while !settled() {
        assert!(started.elapsed() < Duration::from_secs(60), "не уступает");
    }
    assert!(recording.share() < 1.0 && recording.outcome().is_none());
    recording.hold(false);
    ended(&recording).unwrap();
    assert!(bodies.is_ready_at(&draft));
}

/// Бросили запись — расчёт жив, а новая доходит до конца.
#[test]
fn an_abandoned_recording_lets_the_works_go_on() {
    let folder = Folder::new("left");
    let desk = Desk::open(&letters(), &folder);
    let (recording, bodies, draft) = recorded(&desk, &folder);
    recording.hold(true);
    drop(recording);
    assert!(!bodies.is_ready_at(&draft));
    let (again, bodies, draft) = recorded(&desk, &folder);
    ended(&again).unwrap();
    assert!(bodies.is_ready_at(&draft));
}

/// Физика сорвалась — файла нет: он врал бы, что предметы стоят. Считать нечего или некому — это тоже сказано.
#[test]
fn a_broken_fall_is_never_kept() {
    let folder = Folder::new("failed");
    let desk = Desk::open(&letter(&on_purpose::named(30)), &folder);
    let (recording, _, draft) = recorded(&desk, &folder);
    assert!(matches!(ended(&recording), Err(KeepFailure::Broken)));
    assert!(!draft.exists());

    let crashed = Desk::open(&letter(&on_purpose::crash(10)), &folder);
    let (recording, ..) = recorded(&crashed, &folder);
    assert!(matches!(ended(&recording), Err(KeepFailure::Gone)));
    // Поток расчёта упал, и следующая запись ждать его не станет.
    let (recording, ..) = recorded(&crashed, &folder);
    assert!(matches!(ended(&recording), Err(KeepFailure::Gone)));
}

/// Диска не хватило, папку убрали: беда названа, а расчёт работает дальше.
#[test]
fn a_file_that_cannot_be_written_is_told() {
    let folder = Folder::new("nowhere");
    let desk = Desk::open(&letter("o"), &folder);
    let bodies = desk.plan().bodies().unwrap();
    let bodies = FinalBodies::of(&desk.works, &bodies).unwrap();
    let nowhere = folder.0.join("no such folder/draft");
    let outcome = ended(&bodies.record(&nowhere, Arc::new(|| {})));
    assert!(matches!(outcome, Err(KeepFailure::Disk(_))));
    desk.keep(KeepPlace::Project);
}

/// Чей это монтаж и что от него лежит рядом с проектом, видно и без расчёта. Испорченный файл «сохранённым» не назовут, но уберут вместе с остальными.
#[test]
fn the_disk_is_understood_without_the_card() {
    let folder = Folder::new("shelved");
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let knowledge = Knowledge::default();
    let physics = |project: &Project| MontagePhysics::of(project, &knowledge).unwrap();
    let before = physics(&stage.project);
    let desk = Desk::open(&stage.project, &folder);
    let shelf = &desk.stock.shelves.physics;
    assert_eq!(before.files_beside(shelf), Vec::<PathBuf>::new());
    desk.keep(KeepPlace::Project);
    assert_eq!(before.files_beside(shelf), folder.files());
    assert!(before.standing(shelf).kept.is_some());

    // Соседний титр ни с кем не встречается, и падению до него дела нет.
    let title = ClipSpec::text("o", "o", range(0.0, 1.0));
    stage.put(title, [0.0, 0.0]);
    assert_eq!(physics(&stage.project).print(), before.print());
    let throw = property::KnobValue::Vector2([400.0, 0.0]);
    stage.set(load, Knob::Throw, throw);
    let thrown = physics(&stage.project);
    assert_ne!(thrown.print(), before.print());
    assert_eq!(thrown.files_beside(shelf), folder.files(), "устарел");

    // Чужое в этой папке не трогают, а своё узнают и испорченным.
    fs::write(folder.0.join("Film Physics/notes.txt"), "mine").unwrap();
    let own = folder.files().into_iter();
    let own: Vec<_> = own
        .filter(|path| path.extension().is_some_and(|it| it == "physics"))
        .collect();
    fs::write(&own[0], "spoiled").unwrap();
    assert_eq!(before.standing(shelf).kept, None);
    assert_eq!(before.files_beside(shelf), own);
    assert!(MontagePhysics::of(&Project::new(Default::default()), &knowledge).is_none());
}

/// Окно узнаёт о файлах из памяти: смотрят на диск один раз на монтаж и ещё раз, когда файлов стало больше.
#[test]
fn the_window_hears_of_the_files_without_the_disk() {
    let folder = Folder::new("known");
    let desk = Desk::open(&letter("o"), &folder);
    let bodies = desk.plan().bodies().unwrap();
    let shelf = &desk.stock.shelves.physics;
    let known = KnownKept::default();
    let (tells, told) = std::sync::mpsc::channel();
    known.calls(Arc::new(move || tells.send(()).unwrap()));
    let patience = Duration::from_secs(20);
    known.seek(ShownWorld::of(&bodies), shelf);
    told.recv_timeout(patience).unwrap();
    assert_eq!(*known.standing(), KeptStanding::default());

    desk.keep(KeepPlace::Project);
    let before = known.edition();
    known.look_at_disk();
    assert_ne!(known.edition(), before);
    let started = Instant::now();
    while known.standing().kept.is_none() {
        assert!(started.elapsed() < patience, "о файле не узнали");
        known.seek(ShownWorld::of(&bodies), shelf);
        // Звонок мог относиться и к прежнему взгляду.
        let _ = told.recv_timeout(Duration::from_millis(50));
    }
    known.seek(None, shelf);
    assert_eq!(*known.standing(), KeptStanding::default(), "монтаж закрыли");
}
