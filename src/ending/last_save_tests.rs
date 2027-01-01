//! Последняя запись большого проекта: диску дают срок, а сборка файла в памяти — не его вина.
use super::*;
use crate::ending::DISK_ANSWERS_WITHIN;
use crate::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        project::Place,
        time::Time,
    },
    project_file::{
        AtomicProjectWriter, ProjectRecord, SavedVariant, Variants, encode, load_document,
        save_document,
    },
    session::{
        ClientSettings, EnginePorts, ProgramPorts, connect_window,
        project::{Lifetime, Next, ProjectActions, ReplacesItself, write},
    },
    test_support::TempDir,
};
use kernel::{Opened, Whole};

/// Диск исправен, и торопить его незачем.
const PATIENT: Duration = Duration::from_secs(30);

/// Столько веток у большого проекта.
const VARIANTS: u64 = 32;

/// Проект из трёх тысяч клипов со всеми ветками: одни его байты собирают дольше, чем второпях ждут диска.
fn big_project() -> Whole {
    let film = Fixture::load(FixtureId::ManyClips).into_project();
    let variant = |id| SavedVariant {
        id,
        name: format!("Try {id}"),
        parent: 1,
        made_by: None,
        base: film.clone(),
        document: film.clone(),
    };
    let variants = Variants {
        shown: 1,
        next: VARIANTS + 2,
        list: (2..VARIANTS + 2).map(variant).collect(),
    };
    Whole {
        document: film,
        variants,
    }
}

struct Desk {
    folder: TempDir,
    host: Host,
    home: ProjectHome,
}

fn started(home: &ProjectHome, project: Whole) -> Host {
    let replaces = Arc::new(ReplacesItself::new(home.clone()));
    let actions = Arc::new(ProjectActions::new(home.clone(), replaces.clone()));
    let Whole { document, variants } = project;
    let opened = Opened {
        variants,
        ..Opened::new(document)
    };
    let host = crate::session::start(
        opened,
        &ClientSettings::default(),
        HistoryLimits::default(),
        actions,
        &EnginePorts::absent(crate::session::works::fake::settings()).unwrap(),
        ProgramPorts::default(),
    );
    let host = host.unwrap();
    replaces.serve(&host);
    host
}

impl Desk {
    fn new() -> Self {
        Self::holding(big_project())
    }

    fn holding(project: Whole) -> Self {
        let folder = TempDir::new("last-save");
        let home = ProjectHome::default();
        home.keep_copies_in(SafePlaces::within(folder.path()));
        let host = started(&home, project);
        Self { folder, host, home }
    }

    fn mark(&self, seconds: f64) {
        let session = self.host.session();
        let owner = connect_window(&session).unwrap().link;
        let at = Time::try_from_secs_f64(seconds).unwrap();
        let marker = EditorCommand::AddMarker { at };
        session.apply(owner, Place::MAIN, marker).unwrap();
    }

    fn last_save(&self) -> LastSave {
        LastSave::new(self.host.clone(), self.home.clone(), AtTheEnd::SaveTheFile)
    }
}

/// Систему просили поторопиться. Копия большого проекта всё равно ложится, и ветки в ней все.
#[test]
fn a_big_project_is_kept_even_in_a_hurry() {
    let desk = Desk::new();
    let kept = desk.last_save().keep(Duration::ZERO, &|| true);
    let Ok(Kept::Aside { copy, .. }) = kept else {
        panic!("работа осталась в одной памяти: {kept:?}");
    };
    let loaded = load_document(&copy).unwrap();
    assert_eq!(loaded.variants.list.len() as u64, VARIANTS);
    // Система передумала, работа пошла дальше, и просят снова: новое ложится рядом, и только потом прежняя копия лишняя.
    desk.mark(0.0);
    let again = desk.last_save().keep(PATIENT, &|| false);
    let Ok(Kept::Aside { copy: again, .. }) = again else {
        panic!("работа осталась в одной памяти: {again:?}");
    };
    assert_ne!(again, copy);
    assert!(!copy.exists());
    let loaded = load_document(&again).unwrap();
    assert_eq!(loaded.document, desk.host.work().0.document);
}

/// Своего файла ждут столько, сколько отвечает диск. Собирают его дольше, но в срок это не входит: в сторону работа не уходит.
#[test]
fn the_disk_is_not_blamed_for_a_big_file() {
    let desk = Desk::new();
    let film = desk.folder.file("film.fcreator");
    let to = Destination::free(&film);
    write(
        &desk.host,
        &desk.home,
        to,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    let project = big_project();
    let record = ProjectRecord::of_project(&project.document, None);
    let began = Instant::now();
    encode(record.with_variants(&project.variants)).unwrap();
    // Диску этого довольно с большим запасом: пишет он несколько мегабайт.
    let patience = began.elapsed() / 3;
    desk.mark(0.0);
    let kept = desk.last_save().keep(patience, &|| false);
    assert!(matches!(kept, Ok(Kept::InFile)), "{kept:?}");
    let loaded = load_document(&film).unwrap();
    assert_eq!(loaded.document, desk.host.work().0.document);
    assert_eq!(loaded.variants.list.len() as u64, VARIANTS);
}

/// Свою версию кладут в сторону, чтобы открыть чужую: каждого места ждут по отдельности, и большой проект успевает лечь в первое же.
#[test]
fn a_big_project_is_put_aside_without_hurry_in_the_making() {
    let desk = Desk::new();
    let work = Arc::new(Work::of(&desk.host, &desk.home));
    let places = desk.home.safe_places();
    let kept = places.keep_alone(&work, Lifetime::Lasting, &|| HURRIED_PLACE_ANSWERS_WITHIN);
    let loaded = load_document(kept.unwrap().path()).unwrap();
    assert_eq!(loaded.variants.list.len() as u64, VARIANTS);
}

/// Пока собирали большой проект, окно открыло спасённую копию другого. Место для сбережённого выбирали, глядя на прежний проект: чужую копию
/// не трогают, а рядом встаёт новая.
#[test]
fn a_project_never_lands_on_the_copy_of_another() {
    let desk = Desk::new();
    let places = desk.home.safe_places();
    let small = Fixture::load(FixtureId::MixedMedia).into_project();
    let markers = small.markers().len();
    // Копия другого проекта: её оставил прошлый запуск.
    let foreign = desk.folder.file("foreign.fcreator");
    save_document(&small, &foreign, &AtomicProjectWriter::new()).unwrap();
    let foreign = {
        let other = ProjectHome::default();
        let next = Next::File(Box::new(other.read(foreign).unwrap()));
        let host = started(&other, small.into());
        other.replace(&host, next, host.parting_with_all()).unwrap();
        let copy = places.keep_calmly(Work::of(&host, &other)).unwrap();
        copy.path().to_owned()
    };
    let before = std::fs::read(&foreign).unwrap();
    let mut last = desk.last_save();
    let ending = std::thread::spawn(move || last.keep(Duration::ZERO, &|| true));
    // Сборка идёт дольше полусекунды, и открывают посреди неё.
    std::thread::sleep(Duration::from_millis(150));
    let next = Next::File(Box::new(desk.home.read(foreign.clone()).unwrap()));
    let agreed = desk.host.parting_with_all();
    desk.home.replace(&desk.host, next, agreed).unwrap();
    let kept = ending.join().unwrap();
    let Ok(Kept::Aside { copy, .. }) = kept else {
        panic!("работа осталась в одной памяти: {kept:?}");
    };
    assert_ne!(copy, foreign);
    assert!(std::fs::read(&foreign).unwrap() == before, "копию затёрли");
    let loaded = load_document(&copy).unwrap();
    assert_eq!(loaded.variants.list.len() as u64, VARIANTS);
    let opened = desk.host.work().0.document;
    assert_eq!(opened.markers().len(), markers);
}

/// Работа легла в свой файл, а копию диск не отдал. О ней помнят и убирают, как только он ответит.
#[cfg(unix)]
#[test]
fn a_copy_the_disk_would_not_give_up_is_removed_later() {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt as _};
    let desk = Desk::holding(Fixture::load(FixtureId::MixedMedia).into_project().into());
    desk.mark(1.0);
    let kept = desk.last_save().keep(DISK_ANSWERS_WITHIN, &|| false);
    let Ok(Kept::Aside { copy, .. }) = kept else {
        panic!("своего файла ещё нет: {kept:?}");
    };
    let folder = copy.parent().unwrap();
    let allow = |mode| std::fs::set_permissions(folder, Permissions::from_mode(mode)).unwrap();
    let film = desk.folder.file("film.fcreator");
    allow(0o500);
    let to = Destination::free(&film);
    write(
        &desk.host,
        &desk.home,
        to,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    allow(0o700);
    assert!(copy.exists(), "диск её не отдал");
    desk.mark(2.0);
    write(
        &desk.host,
        &desk.home,
        Destination::OwnFile,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    assert!(!copy.exists(), "о ней забыли");
}

/// Спасли проект, в котором меняли одни настройки. Его открыли, поставили метку и отменили: он снова такой, каким его открыли, а своего файла у
/// него как не было, так и нет. Сеанс кончается — копия остаётся: кроме неё, этой работы нет нигде.
#[test]
fn equal_to_the_rescued_is_not_saved() {
    use crate::{
        model::{
            project::Project,
            settings::{FrameSize, ProjectSettings},
        },
        session::project::Work,
    };
    let usual = ProjectSettings::default();
    let size = FrameSize::new(1000, 500).unwrap();
    let settings = ProjectSettings::new(size, usual.frame_rate(), usual.audio());
    let desk = Desk::holding(Project::new(settings).into());
    let places = desk.home.safe_places();
    let copy = places.keep_calmly(Work::of(&desk.host, &desk.home));
    let copy = copy.unwrap().path().to_owned();
    let next = Next::File(Box::new(desk.home.read(copy.clone()).unwrap()));
    let agreed = desk.host.parting_with_all();
    desk.home.replace(&desk.host, next, agreed).unwrap();
    let session = desk.host.session();
    let owner = connect_window(&session).unwrap().link;
    let at = Time::try_from_secs_f64(1.0).unwrap();
    let marker = EditorCommand::AddMarker { at };
    session.apply(owner, Place::MAIN, marker).unwrap();
    session.undo(owner).unwrap();
    assert_eq!(desk.host.file_state(), FileState::Unsaved);

    let kept = desk.last_save().keep(DISK_ANSWERS_WITHIN, &|| false);
    let Ok(Kept::Aside { copy: kept, .. }) = kept else {
        panic!("файла у проекта нет: {kept:?}");
    };
    let loaded = load_document(&kept).unwrap();
    assert_eq!(loaded.document.settings().frame_size(), size);
    assert!(copy.exists() || kept != copy, "единственную копию убрали");
}

/// Диск, который завис: кто спросил его в это время, ждёт, пока он не проснётся, а кто спросит потом, получит ответ сразу.
mod hung_disk {
    use super::Lifetime;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    static IS_HUNG: AtomicBool = AtomicBool::new(false);
    static IS_AWAKE: AtomicBool = AtomicBool::new(false);
    static WAITING: AtomicUsize = AtomicUsize::new(0);

    pub fn hang() {
        IS_HUNG.store(true, Ordering::SeqCst);
    }

    /// Новым отвечает, а о тех, кто ждёт, ещё не вспомнил.
    pub fn answer_the_next() {
        IS_HUNG.store(false, Ordering::SeqCst);
    }

    /// Отвечает всем, кто ждал, и говорит, сколько их было.
    pub fn wake() -> usize {
        IS_AWAKE.store(true, Ordering::SeqCst);
        WAITING.load(Ordering::SeqCst)
    }

    /// Живёт ли папка в памяти: нет, но узнают это не сразу.
    pub fn ask(_: &std::path::Path) -> Lifetime {
        if IS_HUNG.load(Ordering::SeqCst) {
            WAITING.fetch_add(1, Ordering::SeqCst);
            while !IS_AWAKE.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        Lifetime::Lasting
    }
}

/// Последняя запись зависла вместе с диском, не дойдя ни до прежней копии, ни до новой, и её перестали ждать. Работу дописали и сберегли, а
/// тут диск проснулся. Прежняя запись не ложится поверх свежей и второй копии рядом не заводит: при запуске ту приняли бы за самую новую.
#[test]
fn a_write_that_woke_up_late_does_not_cover_the_rescued_work() {
    let desk = Desk::holding(Fixture::load(FixtureId::MixedMedia).into_project().into());
    let shared = [desk.folder.path().to_owned()];
    let places = SafePlaces::of(None, shared).that_answer(hung_disk::ask);
    desk.home.keep_copies_in(places.clone());
    let mut last = desk.last_save();
    let mut keep = || last.keep(Duration::ZERO, &|| true);
    let markers = |copy: &std::path::Path| {
        let loaded = load_document(copy).unwrap();
        loaded.document.markers().len()
    };
    desk.mark(1.0);
    let Ok(Kept::Aside { copy, .. }) = keep() else {
        panic!("диск ещё здоров");
    };
    let former = markers(&copy);
    desk.mark(2.0);
    hung_disk::hang();
    let lost = keep();
    assert!(matches!(lost, Err(NotSafe::Nowhere(_))), "{lost:?}");
    hung_disk::answer_the_next();
    assert_eq!(markers(&copy), former, "прежняя копия цела");
    desk.mark(3.0);
    let kept = keep();
    let Ok(Kept::Aside { copy: kept, .. }) = kept else {
        panic!("диск ожил: {kept:?}");
    };
    let fresh = markers(&kept);
    assert_eq!(fresh, former + 2);
    assert!(hung_disk::wake() > 1, "ждали обе дороги");
    // Проснувшиеся записи идут мимо нас: смотрят дольше, чем они длятся.
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        assert_eq!(markers(&kept), fresh, "свежую работу накрыла прежняя");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Программа ушла, и следующий запуск видит одну копию.
    desk.home.let_go();
    assert_eq!(places.untold(&[]), [kept]);
}

/// Чего стоит страховочная копия большого монтажа. Собирают её и пишут в стороне, а сессию, которой ждёт и окно, занимают только на снимок: работа человека от этого
/// не дёргается.
#[test]
fn a_safety_copy_of_a_big_project_holds_nobody() {
    let film = Fixture::load(FixtureId::ManyClips).into_project();
    let clips: usize = film.tracks().iter().map(|track| track.clips().len()).sum();
    assert!(clips >= 3_000, "{clips}");
    let desk = Desk::holding(film.into());
    desk.mark(1.0);
    let [mut snapshots, mut wholes] = [Vec::new(), Vec::new()];
    for second in 2..12_u32 {
        desk.mark(f64::from(second));
        let began = Instant::now();
        // Под замком сессии берут ровно это.
        let snapshot = desk.host.work();
        snapshots.push(began.elapsed());
        drop(snapshot);
        let began = Instant::now();
        let work = Arc::new(Work::of(&desk.host, &desk.home));
        desk.home.keep_safe(&work, &|| PATIENT).unwrap();
        wholes.push(began.elapsed());
    }
    let (snapshot, whole) = (middle(&mut snapshots), middle(&mut wholes));
    println!("клипов {clips}: снимок {snapshot:?}, вся копия {whole:?}");
    // Считают не миллисекунды, они у каждой машины свои: снимок — малая часть того, что уходит в сторону.
    assert!(snapshot * 10 < whole, "снимок {snapshot:?} из {whole:?}");
}

/// Посередине, когда они по порядку: случайная заминка машины ответа не меняет.
fn middle(times: &mut [Duration]) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}
