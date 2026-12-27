//! Закреплённая физика: файл играет то же самое, устаревший за верный не сходит, а испорченный ничего не ломает.
#![allow(clippy::unwrap_used)]
use super::{
    KeepPlace, KeptShelf, KeptStanding, Stock,
    hit_tests::timeline,
    picture_tests::VIEW,
    stage_of,
    tests::{Stage, choice, range, seconds, stock},
    works::SolidsWorks,
};
use crate::model::knowledge::Knowledge;
use crate::{
    engine::{
        plan::{PlaybackPlan, Purpose},
        to_media_time,
    },
    model::{
        ids::ClipId,
        physics::{MatterKind, PhysicsKnob as Knob, PhysicsRole},
        project::{ClipSpec, Project},
    },
    project_file,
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

    fn keep(&self, place: KeepPlace) {
        let plan = self.plan();
        let bodies = plan.bodies().unwrap();
        let report = self.works.keep(&bodies, &self.stock.shelves.physics, place);
        let report = report.unwrap();
        let started = Instant::now();
        while report.outcome().is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "файл не пишется"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(report.outcome(), Some(Ok(())));
        assert!((report.share() - 1.0).abs() < 1e-6);
    }

    fn standing(&self) -> KeptStanding {
        let bodies = self.plan().bodies().unwrap();
        SolidsWorks::kept_of(&bodies, &self.stock.shelves.physics).unwrap()
    }

    /// Взята ли физика из файла, а не посчитана.
    fn is_read(&self, at: f64) -> bool {
        self.frame(at);
        let bodies = self.plan().bodies().unwrap();
        let stage = stage_of(&bodies).unwrap();
        stage.course().progress().kept().is_some()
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
    // Букв хватает: выбрасывают куски ленты целиком, что бы на них ни лежало, а программный Vulkan воду считает долго.
    let mut stage = Stage::new();
    let title = stage.title("FALL", [0.0, -300.0]);
    stage.set(title, Knob::Bounce, 60.0.into());
    let project = stage.project;
    let roomy = Desk::open(&project, &Folder::new("cramped-roomy"));
    Desk::cramped(&project, &folder).keep(KeepPlace::Project);
    let next = Desk::cramped(&project, &folder);
    assert!(next.is_read(0.4));
    for at in MOMENTS {
        assert!(next.frame(at) == roomy.frame(at), "{at}");
    }
}

/// Недописанное прошлым запуском не копится, а то, что пишет соседнее окно, остаётся.
#[test]
fn abandoned_files_are_swept_away() {
    let folder = Folder::new("abandoned");
    let place = folder.0.join("Film Physics");
    fs::create_dir_all(&place).unwrap();
    let [old, fresh] = ["00000000000000aa.1-part", "00000000000000bb.2-part"].map(|name| {
        let path = place.join(name);
        fs::write(&path, name).unwrap();
        path
    });
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(&old).unwrap();
    file.set_modified(long_ago).unwrap();
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    Desk::open(&stage.project, &folder).keep(KeepPlace::Project);
    assert!(!old.exists() && fresh.exists());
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
