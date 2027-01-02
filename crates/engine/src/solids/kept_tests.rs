//! Закреплённая физика: файл играет то же самое, устаревший за верный не сходит, а испорченный ничего не ломает.
#![allow(clippy::unwrap_used)]
use super::{
    CountedOn, FinalBodies, KeepFailure, KeptShelf, KeptStanding, KeptTrouble, MontagePhysics,
    Recording, ShownWorld, Stock,
    hit_tests::timeline,
    kept::KeptTape,
    on_purpose,
    picture_tests::VIEW,
    stage_of,
    tests::{Stage, choice, look_in, range, seconds, stock},
    works::SolidsWorks,
};
use crate::model::knowledge::Knowledge;
use crate::{
    ahead::KnownKept,
    model::{
        ids::ClipId,
        mask::MaskVector,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{MatterKind, Physics, PhysicsKnob as Knob, PhysicsRole},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed},
        shape::{Shape, ShapeKind},
        time::Time,
    },
    plan::{PlaybackPlan, Purpose},
    project_file,
    test_support::DirectEdits as _,
    timeline::to_media_time,
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, media, read_pixels},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::RecvTimeoutError},
    time::{Duration, Instant},
};

/// Папка проекта, которая исчезает вместе с проверкой.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(name: &str) -> Self {
        let own = format!("fasticreator-kept-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        // Следы прошлого запуска, если он упал.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn shelf(&self) -> KeptShelf {
        KeptShelf::beside(Some(self.0.join("Film Physics")))
    }

    pub(super) fn files(&self) -> Vec<PathBuf> {
        KeptShelf::files_in(&self.0.join("Film Physics")).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Не убралась — не беда: это временная папка.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Редактор, который только что открыл этот проект.
pub(crate) struct Desk {
    pub(super) project: Project,
    works: SolidsWorks,
    pub(super) stock: Stock,
}

impl Desk {
    pub(crate) fn open(project: &Project, folder: &Folder) -> Self {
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

    pub(super) fn plan(&self) -> PlaybackPlan {
        let maker = self.works.maker(self.stock.clone());
        PlaybackPlan::snapshot_with(&self.project, &Knowledge::default(), Some(maker)).unwrap()
    }

    pub(super) fn frame(&self, at: f64) -> Vec<u8> {
        drawn(&self.plan(), at)
    }

    /// Где середина клипа и как он повёрнут.
    pub(super) fn look(&self, clip: ClipId, at: f64) -> (MaskVector, f32) {
        look_in(&self.plan(), clip, at)
    }

    /// Тела этого монтажа, собранные как для файла.
    pub(super) fn bodies(&self) -> FinalBodies {
        let bodies = self.plan().bodies().unwrap();
        let document = MontagePhysics::of_document(&self.project).unwrap();
        let bodies = FinalBodies::of(&self.works, &bodies, document.document_print());
        let bodies = bodies.unwrap().unwrap();
        ended(&bodies.assemble(Arc::new(|| {}))).unwrap();
        bodies
    }

    /// Пишет файл и ставит его на место, как это делает служба.
    pub(crate) fn keep(&self) -> PathBuf {
        let shelf = &self.stock.shelves.physics;
        let bodies = self.bodies();
        let path = bodies.place_on(shelf).unwrap();
        shelf.make_room().unwrap();
        let draft = path.with_extension("draft");
        let recording = bodies.record(&draft, Arc::new(|| {}));
        ended(&recording).unwrap();
        assert!((recording.share() - 1.0).abs() < 1e-6);
        assert!(!path.exists(), "под своим именем файл один и навсегда");
        fs::rename(&draft, &path).unwrap();
        bodies.stands_at(&path, shelf).unwrap();
        assert_eq!(bodies.kept_on(shelf).unwrap().unwrap().path(), path);
        path
    }

    pub(super) fn standing(&self) -> KeptStanding {
        self.standing_while(&|| false)
    }

    /// `should_stop` зовут, пока файлы читают.
    pub(super) fn standing_while(&self, should_stop: &dyn Fn() -> bool) -> KeptStanding {
        let bodies = self.plan().bodies().unwrap();
        let shelf = &self.stock.shelves.physics;
        let started = Instant::now();
        loop {
            let shown = ShownWorld::of(&bodies).unwrap();
            if let Some(standing) = shown.standing((shelf, &[]), should_stop) {
                return standing;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "тела не собраны"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Взята ли физика из файла, а не посчитана.
    pub(super) fn is_read(&self, at: f64) -> bool {
        self.frame(at);
        let bodies = self.plan().bodies().unwrap();
        let stage = stage_of(&bodies).unwrap();
        stage.course().progress().kept().is_some()
    }
}

/// Портит этот кусок ленты. Описание цело, и узнают о порче, только дойдя до самого куска.
pub(crate) fn spoil_piece(file: &Path, number: usize) {
    let head = KeptTape::read_head(file).unwrap();
    let start = head.reels[number].start as usize;
    let mut bytes = fs::read(file).unwrap();
    bytes[start] ^= 0x40;
    fs::write(file, bytes).unwrap();
}

pub(super) fn drawn(plan: &PlaybackPlan, at: f64) -> Vec<u8> {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = to_media_time(seconds(at));
    let frame = renderer.render(&timeline(plan), at, VIEW).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame).tight()
}

/// Дописан ли файл и сходятся ли в нём суммы.
fn is_whole(path: &Path) -> bool {
    let tape = KeptShelf::default().open(path);
    tape.is_ok_and(|tape| tape.is_whole(&|| false).is_ok_and(|is_whole| is_whole))
}

/// Ждёт, чем кончится запись. Зависшей её зовут по молчанию, как и служба: программная карта на занятой машине считает долго, но доля растёт.
pub(super) fn ended(recording: &Recording) -> Result<(), KeepFailure> {
    let mut last = (recording.share(), Instant::now());
    loop {
        if let Some(outcome) = recording.outcome() {
            return outcome;
        }
        let share = recording.share();
        // Назад доля идёт, когда считать начали заново: это тоже признак жизни.
        if (share - last.0).abs() > f32::EPSILON {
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
    first.keep();
    let standing = first.standing();
    assert!(standing.kept.is_some_and(|bytes| bytes > 1000));
    assert!(standing.outdated.is_empty());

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

/// Файлы, закреплённые прежними версиями рядом с проектами, находят по имени. Сменилось оно — и у всех людей физика посчитается заново: что с этим делать, говорит `essence_tests`. Здесь то же самое доходит до настоящего файла.
#[test]
fn a_kept_file_is_named_as_in_earlier_versions() {
    let folder = Folder::new("name");
    let mut stage = Stage::new();
    let title = stage.title("FALL", [0.0, -300.0]);
    stage.set(title, Knob::Bounce, 60.0.into());
    stage.square(PhysicsRole::Brittle, [300.0, -200.0]);
    Desk::open(&stage.project, &folder).keep();
    let names: Vec<_> = folder
        .files()
        .iter()
        .map(|path| path.file_stem().unwrap().to_owned())
        .collect();
    // Вторая часть имени — о собранных телах, и на каждой видеокарте она своя.
    let [name] = &names[..] else {
        panic!("файл один");
    };
    let fall = name.to_str().and_then(|name| name.split_once('-'));
    assert_eq!(fall.map(|(fall, _)| fall), Some("57a172543e85d865"));
}

/// Лента не помещается в видеопамять: куски возвращают по одному, и файл всё равно дописывается.
#[test]
fn a_fall_too_long_for_the_memory_is_kept_whole() {
    let folder = Folder::new("cramped");
    // Букв хватает: выбрасывают куски ленты целиком, что бы на них ни лежало.
    let project = letters();
    let roomy = Desk::open(&project, &Folder::new("cramped-roomy"));
    Desk::cramped(&project, &folder).keep();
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
    Desk::open(&stage.project, &folder).keep();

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
    first.keep();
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

/// Файл привезли с другого компьютера, и один его кусок испорчен. Целые куски с посчитанными здесь не складывают: и в кадре, и в новом файле весь расчёт один.
#[test]
fn a_file_is_never_made_of_two_calculations() {
    let folder = Folder::new("two");
    let project = letters();
    let first = Desk::open(&project, &folder);
    let counted = first.frame(0.5);
    let path = first.keep();
    let own = fs::read(&path).unwrap();
    super::kept::counted_elsewhere(&path);
    super::kept::spoil(&path, 2);
    let foreign = fs::read(&path).unwrap();
    // Порчу находят заранее, как это делает служба, или уже посреди записи.
    for is_checked_first in [true, false] {
        fs::write(&path, &foreign).unwrap();
        let desk = Desk::open(&project, &folder);
        assert!(desk.is_read(0.5));
        assert!(desk.frame(0.5) != counted, "места в файле другие");
        let bodies = desk.bodies();
        if is_checked_first {
            let kept = bodies
                .kept_on(&desk.stock.shelves.physics)
                .unwrap()
                .unwrap();
            assert!(kept.is_whole(&|| false).is_err());
        }
        let draft = folder.0.join("draft");
        ended(&bodies.record(&draft, Arc::new(|| {}))).unwrap();
        assert!(fs::read(&draft).unwrap() == own, "{is_checked_first}");
        assert!(desk.frame(0.5) == counted, "и показывают её же");
    }

    // Проверило файл само окно: показ узнаёт об этом сразу.
    fs::write(&path, &foreign).unwrap();
    let desk = Desk::open(&project, &folder);
    let plan = desk.plan();
    assert!(drawn(&plan, 0.5) != counted);
    assert_eq!(desk.standing().kept, None);
    let started = Instant::now();
    while drawn(&plan, 0.5) != counted {
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Предмет перекрасили. Здесь прежний файл играет, но на другом компьютере его не узнали бы: об этом сказано, а по просьбе ту же самую ленту записывают под новым видом, ничего не считая.
#[test]
fn a_repainted_fall_is_written_down_for_the_new_look() {
    let folder = Folder::new("repainted");
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let former = Desk::open(&stage.project, &folder).keep();
    stage.restyle(load, |style| style.opacity = 50.0);
    let pale = Desk::open(&stage.project, &folder);
    assert!(pale.is_read(2.0));
    let standing = pale.standing();
    assert!(standing.kept.is_some() && standing.is_for_former_look);

    let shelf = &pale.stock.shelves.physics;
    let bodies = pale.bodies();
    let kept = bodies.kept_on(shelf).unwrap().unwrap();
    assert!(!kept.is_named_right() && kept.path() == former);
    let path = bodies.place_on(shelf).unwrap();
    let mut shares = Vec::new();
    let written = bodies.rewrite(&kept, &path, &|| false, &mut |share| shares.push(share));
    assert!(written.unwrap() && shares.last() == Some(&1.0));
    bodies.stands_at(&path, shelf).unwrap();
    assert!(path != former && super::kept::has_the_same_reels(&path, &former));
    let standing = pale.standing();
    assert_eq!(standing.own, Some(path.clone()));
    assert!(!standing.is_for_former_look && standing.outdated == [former.clone()]);

    // На другом компьютере тела собраны иначе: прежний файл не подошёл бы, а новый играет.
    for file in [&former, &path] {
        super::kept::counted_elsewhere(file);
    }
    assert!(Desk::open(&stage.project, &folder).is_read(2.0));
    fs::remove_file(&path).unwrap();
    assert!(!Desk::open(&stage.project, &folder).is_read(2.0));
}

/// Файл испортился уже после проверки, и переписать его не вышло. Больше ему не верят: следующая попытка физику посчитает. Приметы файла при этом остались прежними, или по ним видно, что под этим
/// именем уже не то, — тогда его выбирают заново, и порчу находит новая проверка.
#[test]
fn a_file_that_fails_while_it_is_rewritten_is_rejected() {
    for is_seen in [false, true] {
        let folder = Folder::new("rewritten-spoiled");
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
        let former = Desk::open(&stage.project, &folder).keep();
        stage.restyle(load, |style| style.opacity = 50.0);
        let pale = Desk::open(&stage.project, &folder);
        assert!(pale.is_read(2.0));
        let (shelf, bodies) = (&pale.stock.shelves.physics, pale.bodies());
        let kept = bodies.kept_on(shelf).unwrap().unwrap();
        assert!(kept.is_whole(&|| false).unwrap());
        let written_at = fs::metadata(&former).unwrap().modified().unwrap();
        super::kept::spoil(&former, 1);
        let changed_at = if is_seen {
            written_at + Duration::from_secs(1)
        } else {
            written_at
        };
        let file = fs::File::options().write(true).open(&former).unwrap();
        file.set_modified(changed_at).unwrap();
        let draft = folder.0.join("draft");
        let why = bodies.rewrite(&kept, &draft, &|| false, &mut |_| ());
        let why = why.unwrap_err();
        assert_eq!(crate::solids::is_replaced(&why), is_seen, "{why}");
        assert_eq!(crate::solids::is_spoiling(&why), !is_seen, "{why}");
        assert!(kept.is_rejected());
        let again = bodies.kept_on(shelf).unwrap();
        assert!(again.is_none_or(|again| again.is_whole(&|| false).is_err()));
        assert!(bodies.kept_on(shelf).unwrap().is_none());
    }
}

/// Другая версия решателя ответила бы на то же самое иначе. Её файл не выдают за нынешний ответ, а говорят, что он устарел.
#[test]
fn a_fall_of_another_solver_is_counted_anew() {
    let folder = Folder::new("another-solver");
    let project = letters();
    let path = Desk::open(&project, &folder).keep();
    super::kept::solved_by(&path, u64::from(physics::SOLVER));
    assert!(Desk::open(&project, &folder).is_read(2.0));

    super::kept::solved_by(&path, u64::from(physics::SOLVER) + 1);
    let desk = Desk::open(&project, &folder);
    assert!(!desk.is_read(2.0));
    let standing = desk.standing();
    assert_eq!((standing.kept, standing.trouble), (None, None));
    assert_eq!(standing.outdated, [path]);
    assert!(
        desk.bodies()
            .kept_on(&desk.stock.shelves.physics)
            .unwrap()
            .is_none()
    );
}

/// Испорченное, не прочитанное и устаревшее — три разные беды, а чей расчёт испорчен, сказано отдельно.
#[test]
fn every_trouble_with_a_file_has_its_name() {
    let folder = Folder::new("troubles");
    let project = letters();
    let path = Desk::open(&project, &folder).keep();
    let own = fs::read(&path).unwrap();
    let told = || Desk::open(&project, &folder).standing();
    let nothing_but = |trouble| KeptStanding {
        trouble: Some(trouble),
        ..KeptStanding::default()
    };
    super::kept::spoil(&path, 1);
    let here = KeptTrouble::Damaged(CountedOn::ThisComputer);
    assert_eq!(told(), nothing_but(here));
    // Не прочесть и описания — о том, чей расчёт, говорит имя.
    fs::write(&path, super::head::MARK).unwrap();
    assert_eq!(told(), nothing_but(here));
    let foreign = path.with_file_name(format!(
        "{}-00000000000000aa.physics",
        &path.file_stem().unwrap().to_str().unwrap()[..16]
    ));
    fs::rename(&path, &foreign).unwrap();
    let elsewhere = KeptTrouble::Damaged(CountedOn::AnotherComputer);
    assert_eq!(told(), nothing_but(elsewhere));
    fs::remove_file(&foreign).unwrap();
    fs::write(&path, &own).unwrap();
    super::kept::counted_elsewhere(&path);
    super::kept::spoil(&path, 1);
    assert_eq!(told(), nothing_but(elsewhere));
}

/// Диск на миг не отдал файла: это не порча, и, когда он вернулся, файл снова в деле.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_now_is_not_spoiled() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = Folder::new("unreadable");
    let project = letters();
    let first = Desk::open(&project, &folder);
    let counted = first.frame(0.5);
    let path = first.keep();
    let desk = Desk::open(&project, &folder);
    assert!(desk.is_read(3.9));
    let allow = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    if fs::read(&path).is_ok() {
        // Хозяину машины прав не убавить.
        return;
    }
    assert_eq!(desk.standing().trouble, Some(KeptTrouble::Unreadable));
    // Кадр не ждёт его вечно: физику считают здесь.
    assert!(desk.frame(0.5) == counted);
    allow(0o644);
    let standing = desk.standing();
    assert!(standing.trouble.is_none() && standing.kept.is_some());
}

/// Любой байт файла могли подменить: программа отказывается от него, а не падает.
#[test]
fn a_hostile_file_cannot_hurt() {
    let folder = Folder::new("hostile");
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let desk = Desk::open(&stage.project, &folder);
    desk.keep();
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
    exported.keep();
    let mut edited = Desk::open(&stage.project, &folder);
    edited.stock.purpose = Purpose::Editing;
    assert!(edited.frame(2.0) == last);
}

/// Монтаж, где падает одна буква с этим именем.
pub(super) fn letter(name: &str) -> Project {
    let mut stage = Stage::new();
    let letter = ClipSpec::text(name, "o", range(0.0, 6.0));
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    let letter = stage.put(letter, [0.0, -300.0]);
    stage.set(letter, Knob::Pieces, choice("whole"));
    stage.project
}

/// Пишет физику этого монтажа в черновик рядом с проектом.
fn recorded(desk: &Desk, folder: &Folder) -> (Recording, PathBuf) {
    let bodies = desk.bodies();
    let draft = folder.0.join("draft");
    let recording = bodies.record(&draft, Arc::new(|| {}));
    (recording, draft)
}

/// Пока видеокарта нужна глазам, ради файла не считают ни шага, а потом продолжают с того же места.
#[test]
fn a_recording_gives_way_and_goes_on() {
    let folder = Folder::new("held");
    let desk = Desk::open(&letters(), &folder);
    let (recording, draft) = recorded(&desk, &folder);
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
    assert!(is_whole(&draft));
}

/// Бросили запись — расчёт жив, а новая доходит до конца.
#[test]
fn an_abandoned_recording_lets_the_works_go_on() {
    let folder = Folder::new("left");
    let desk = Desk::open(&letters(), &folder);
    let (recording, draft) = recorded(&desk, &folder);
    recording.hold(true);
    drop(recording);
    assert!(!is_whole(&draft));
    let (again, draft) = recorded(&desk, &folder);
    ended(&again).unwrap();
    assert!(is_whole(&draft));
}

/// Физика сорвалась — файла нет: он врал бы, что предметы стоят. Считать нечего или некому — это тоже сказано.
#[test]
fn a_broken_fall_is_never_kept() {
    let folder = Folder::new("failed");
    let desk = Desk::open(&letter(&on_purpose::named(30)), &folder);
    let (recording, draft) = recorded(&desk, &folder);
    assert!(matches!(ended(&recording), Err(KeepFailure::Broken)));
    assert!(!draft.exists());

    let crashed = Desk::open(&letter(&on_purpose::crash(10)), &folder);
    let (recording, ..) = recorded(&crashed, &folder);
    assert!(matches!(ended(&recording), Err(KeepFailure::Gone)));
    // Поток расчёта упал, и следующая просьба ждать его не станет.
    let bodies = crashed.plan().bodies().unwrap();
    let document = MontagePhysics::of_document(&crashed.project).unwrap();
    let bodies = FinalBodies::of(&crashed.works, &bodies, document.document_print());
    let bodies = bodies.unwrap().unwrap();
    let gone = ended(&bodies.assemble(Arc::new(|| {})));
    assert!(matches!(gone, Err(KeepFailure::Gone)));
}

/// Диска не хватило, папку убрали: беда названа, а расчёт работает дальше.
#[test]
fn a_file_that_cannot_be_written_is_told() {
    let folder = Folder::new("nowhere");
    let desk = Desk::open(&letter("o"), &folder);
    let bodies = desk.bodies();
    let nowhere = folder.0.join("no such folder/draft");
    let outcome = ended(&bodies.record(&nowhere, Arc::new(|| {})));
    assert!(matches!(outcome, Err(KeepFailure::Disk(_))));
    desk.keep();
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
    let until = |what: &str, shelf: &KeptShelf, is_so: &dyn Fn(&KeptStanding) -> bool| {
        let started = Instant::now();
        loop {
            known.seek(ShownWorld::of(&bodies), shelf, Vec::new());
            if known.standing().is_some_and(|standing| is_so(&standing)) {
                return;
            }
            let waited = started.elapsed();
            assert!(waited < Duration::from_secs(20), "не узнали: {what}");
            // Звонок мог относиться и к прежнему взгляду.
            let _ = told.recv_timeout(Duration::from_millis(50));
        }
    };
    assert_eq!(known.standing(), None, "ещё ни о чём не спросили");
    until("пусто", shelf, &|standing| {
        *standing == KeptStanding::default()
    });

    desk.keep();
    let before = known.edition();
    known.look_at_disk();
    assert_ne!(known.edition(), before);
    until("файл", shelf, &|standing| standing.kept.is_some());

    // Проект сохранили в другом месте: о прежней папке больше не говорят ни мгновения.
    let elsewhere = KeptShelf::beside(Some(folder.0.join("Other Physics")));
    known.seek(ShownWorld::of(&bodies), &elsewhere, Vec::new());
    assert!(
        known
            .standing()
            .is_none_or(|standing| standing.kept.is_none())
    );
    until("новая папка", &elsewhere, &|standing| {
        standing.kept.is_none()
    });
    known.seek(None, shelf, Vec::new());
    assert_eq!(known.standing(), None, "монтаж закрыли");
}

/// Рисует кадр, которому полагается прийти, что бы ни случилось с файлами: зависший показ хуже любого пересчёта. Зависшим его зовут по молчанию расчёта, а не по часам: программная карта на занятой
/// машине считает и дольше минуты, но шаги при этом прибавляются.
pub(super) fn shown(plan: PlaybackPlan, at: f64) -> Vec<u8> {
    let bodies = plan.bodies().unwrap();
    let stage = stage_of(&bodies).unwrap();
    let (sender, picture) = std::sync::mpsc::channel();
    // Не дождались — поток остаётся висеть, а проверка кончается отказом.
    std::thread::spawn(move || sender.send(drawn(&plan, at)));
    let mut last = (stage.course().progress().signs_of_life(), Instant::now());
    loop {
        match picture.recv_timeout(Duration::from_millis(20)) {
            Ok(picture) => return picture,
            Err(RecvTimeoutError::Disconnected) => panic!("кадр не нарисовался"),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = stage.course().progress().signs_of_life();
        if now != last.0 {
            last = (now, Instant::now());
        }
        let silent = last.1.elapsed();
        assert!(silent < Duration::from_secs(60), "кадр ждёт вечно: {now:?}");
    }
}

/// Падение короче одного куска ленты: файл унесли, когда описание уже прочли, а до самой ленты дело не дошло.
#[test]
fn a_short_fall_survives_the_loss_of_its_file() {
    let folder = Folder::new("short");
    let mut stage = Stage::new();
    let load = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range(0.0, 0.4));
    stage.put(
        load.with_physics(Physics::new(PhysicsRole::Solid)),
        [0.0, -300.0],
    );
    let first = Desk::open(&stage.project, &folder);
    let counted = first.frame(0.3);
    first.keep();
    let desk = Desk::open(&stage.project, &folder);
    let plan = desk.plan();
    fs::remove_file(&folder.files()[0]).unwrap();
    assert!(shown(plan, 0.3) == counted);
    drop(desk);
}

/// Испортили тот самый кусок, на который смотрят, а описание цело. Файл отвергнут до конца сеанса: пересчёт не берёт его снова, а запись не считает готовым.
#[test]
fn a_spoiled_piece_is_never_chosen_again() {
    let folder = Folder::new("spoiled");
    let mut stage = Stage::new();
    stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let first = Desk::open(&stage.project, &folder);
    let counted = first.frame(0.3);
    first.keep();
    let file = folder.files().remove(0);
    let mut spoiled = fs::read(&file).unwrap();
    spoiled[40..60].fill(0xa5);
    fs::write(&file, spoiled).unwrap();
    let desk = Desk::open(&stage.project, &folder);
    let plan = desk.plan();
    let again = desk.plan();
    assert!(shown(plan, 0.3) == counted);
    assert!(shown(again, 0.4) == first.frame(0.4));
    assert_eq!(
        desk.standing().kept,
        None,
        "испорченное не выдают за сохранённое"
    );
    let bodies = desk.bodies();
    assert!(
        bodies
            .kept_on(&desk.stock.shelves.physics)
            .unwrap()
            .is_none()
    );
    KeptShelf::remove(&[file]).unwrap();
    desk.keep();
    assert!(desk.standing().kept.is_some());
}

/// Файл с тем же именем и того же размера кадра, а нарисовано другое: прежнее падение к нему не относится.
#[test]
fn another_picture_under_the_same_name_falls_anew() {
    let folder = Folder::new("picture");
    let file = folder.0.join("logo.png");
    // Видно у второй картинки не всё: силуэт у неё узкий и стоит сбоку.
    let draw = |name: &str, seen: u32| {
        let alpha = format!("if(lt(X,{seen}),255,0)");
        let picture = media(
            name,
            &format!(
                "-f lavfi -i color=white:s=200x200,format=rgba,geq=r=200:g=40:b=40:a='{alpha}' -frames:v 1"
            ),
        );
        fs::copy(picture, &file).unwrap();
    };
    draw("kept-whole.png", 200);
    let mut stage = Stage::new();
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("logo.png", streams, seconds(60.0));
    let source = source.with_path(file.to_str().unwrap()).into_still_image();
    let source = stage.project.add_source(source).unwrap();
    let logo = ClipSpec::media("Logo", source, range(0.0, 6.0), Time::ZERO, Speed::NORMAL);
    let logo = logo.with_physics(Physics::new(PhysicsRole::Solid));
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let logo = stage.project.insert_media(logo, place).unwrap().main.clip;
    stage.set(logo, Knob::Bounce, 60.0.into());
    Desk::open(&stage.project, &folder).keep();
    draw("kept-narrow.png", 60);
    let fresh = Desk::open(&stage.project, &Folder::new("picture-alone"));
    let counted = fresh.frame(3.0);
    assert!(Desk::open(&stage.project, &folder).frame(3.0) == counted);
}
