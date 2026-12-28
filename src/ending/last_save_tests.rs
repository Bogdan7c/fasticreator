//! Последняя запись большого проекта: диску дают срок, а сборка файла в памяти — не его вина.
use super::*;
use crate::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        project::Place,
        time::Time,
    },
    project_file::{ProjectRecord, SavedVariant, Variants, encode, load_document},
    session::{
        ClientSettings, EnginePorts, ProgramPorts, connect_window,
        project::{ProjectActions, ReplacesItself, write},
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

impl Desk {
    fn new() -> Self {
        let folder = TempDir::new("last-save");
        let home = ProjectHome::default();
        home.keep_copies_in(SafePlaces::within(folder.path()));
        let replaces = Arc::new(ReplacesItself::new(home.clone()));
        let actions = Arc::new(ProjectActions::new(home.clone(), replaces.clone()));
        let Whole { document, variants } = big_project();
        let opened = Opened {
            variants,
            ..Opened::new(document)
        };
        let host = crate::session::start(
            opened,
            &ClientSettings::default(),
            HistoryLimits::default(),
            actions,
            &EnginePorts::absent(),
            ProgramPorts::default(),
        );
        let host = host.unwrap();
        replaces.serve(&host);
        Self { folder, host, home }
    }

    fn mark(&self) {
        let session = self.host.session();
        let owner = connect_window(&session).unwrap().link;
        let marker = EditorCommand::AddMarker { at: Time::ZERO };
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
    desk.mark();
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
    write(&desk.host, &desk.home, to, Cause::kernel()).unwrap();
    let project = big_project();
    let record = ProjectRecord::of_project(&project.document, None);
    let began = Instant::now();
    encode(record.with_variants(&project.variants)).unwrap();
    // Диску этого довольно с большим запасом: пишет он несколько мегабайт.
    let patience = began.elapsed() / 3;
    desk.mark();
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
