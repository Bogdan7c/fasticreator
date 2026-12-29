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
        project::{Next, ProjectActions, ReplacesItself, write},
    },
    test_support::TempDir,
};
use kernel::{Opened, Whole};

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
        &EnginePorts::absent().unwrap(),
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
    // Система передумала, работа пошла дальше, и просят снова: новое ложится в ту же копию.
    desk.mark(0.0);
    let again = desk.last_save().keep(Duration::ZERO, &|| true);
    assert!(
        matches!(&again, Ok(Kept::Aside { copy: same, .. }) if *same == copy),
        "{again:?}"
    );
    let loaded = load_document(&copy).unwrap();
    assert_eq!(loaded.document, desk.host.work().0.document);
}

/// Своего файла ждут столько, сколько отвечает диск. Собирают его дольше, но в срок это не входит: в сторону работа не уходит.
#[test]
fn the_disk_is_not_blamed_for_a_big_file() {
    let desk = Desk::new();
    let film = desk.folder.file("film.fcreator");
    let to = Destination::FreeFile(&film);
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
    let kept = places.keep(&work, Lifetime::Lasting, &|| HURRIED_PLACE_ANSWERS_WITHIN);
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
    let to = Destination::FreeFile(&film);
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
