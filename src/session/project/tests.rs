//! Файл проекта по просьбе чужой программы: настоящая сессия, настоящие папки, гость со своими правами.
use super::*;
use crate::{
    editor::AutosaveScope,
    model::{
        project::Project,
        settings::{FrameSize, ProjectSettings},
    },
    project_file::{
        AtomicProjectWriter, FilePrint, Grounds, ProjectWriter, load_document, save_document,
    },
};
use crate::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        project::Place,
        time::Time,
        window_view::{PreviewQuality, WindowView},
    },
    session::{ClientSettings, EnginePorts, ProgramPorts, connect_window},
    test_support::TempDir,
};
use kernel::{Arrival, DiskFiles, Link, Opened, Parting, Rights, Session, Standing};
use protocol::{
    Action, ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, OperationId, Request,
    RequestId, Scope, ServerMessage,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

mod certain;
mod copies;
mod found_again;
mod free;
mod late;
mod lines;
mod meanwhile;
mod offered;
mod opening;
mod parting;
mod proven;
mod voices;

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

struct Desk {
    folder: TempDir,
    host: Host,
    session: Session,
    home: ProjectHome,
    owner: Link,
    guest: Link,
    asked: AtomicU64,
}

impl Desk {
    /// Служба без окна: проект она меняет сама. Гостю можно всё, но файлы — только внутри одной папки.
    fn of_service() -> Self {
        let home = ProjectHome::default();
        let replaces = Arc::new(ReplacesItself::new(home.clone()));
        let desk = Self::with(home, replaces.clone());
        replaces.serve(&desk.host);
        desk
    }

    fn with(home: ProjectHome, replaces: Arc<dyn ReplacesProject>) -> Self {
        let folder = TempDir::new("project-actions");
        std::fs::create_dir(folder.file("allowed")).unwrap();
        let actions = Arc::new(ProjectActions::new(home.clone(), replaces));
        let film = Opened::new(Fixture::load(FixtureId::MixedMedia).into_project());
        let limits = ClientSettings::default();
        let host = crate::session::start(
            film,
            &limits,
            HistoryLimits::default(),
            actions,
            &EnginePorts::absent(crate::session::works::fake::settings()).unwrap(),
            ProgramPorts::default(),
        )
        .unwrap();
        let session = host.session();
        let owner = connect_window(&session).unwrap().link;
        let allowed = folder.file("allowed").display().to_string();
        let inside = std::slice::from_ref(&allowed);
        let grants = vec![
            grant(Right::ReadProject, &[]),
            grant(Right::EditDirectly, &[]),
            grant(Right::SaveProject, &[]),
            grant(Right::Export, &[]),
            grant(Right::ReadFiles, inside),
            grant(Right::WriteFiles, inside),
        ];
        let guest = join(&host, "helper", grants);
        Self {
            guest,
            folder,
            session,
            home,
            owner,
            host,
            asked: AtomicU64::new(0),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.file(&format!("allowed/{name}"))
    }

    fn act(&self, action: &str, input: Value) -> Result<Value, Refusal> {
        self.act_as(self.guest, action, input)
    }

    fn act_as(&self, client: Link, action: &str, input: Value) -> Result<Value, Refusal> {
        let number = self.asked.fetch_add(1, Ordering::Relaxed);
        // Просьбу, посланную раньше, чем клиент узнал о смене проекта, ядро не исполнит.
        let answer = self
            .session
            .handle(client, RequestId(number), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("ответ не об обстановке: {answer:?}");
        };
        let request = Request::Act(Action {
            operation: OperationId::new(format!("act-{number}")).unwrap(),
            seen: Some(situation.event),
            action: action.to_owned(),
            input,
        });
        match self.session.handle(client, RequestId(number), request) {
            ServerMessage::Done { output, .. } => Ok(output),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ответ не о действии: {other:?}"),
        }
    }

    fn refused(&self, action: &str, input: Value) -> String {
        self.act(action, input)
            .unwrap_err()
            .reason
            .unwrap()
            .to_string()
    }

    /// Версия всей работы, какой её видит программа.
    fn work(&self) -> protocol::WorkVersion {
        let answer = self
            .session
            .handle(self.guest, RequestId(u64::MAX), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("ответ не об обстановке: {answer:?}");
        };
        situation.work
    }

    /// Владелец поставил метку: в файле её ещё нет.
    fn mark(&self, seconds: f64) {
        let at = Time::try_from_secs_f64(seconds).unwrap();
        let marker = EditorCommand::AddMarker { at };
        self.session.apply(self.owner, Place::MAIN, marker).unwrap();
    }

    fn markers(&self) -> usize {
        let view = self.session.view(self.owner).unwrap();
        view.confirmed.markers().len()
    }
}

fn grant(right: Right, folders: &[String]) -> Grant {
    Grant {
        right,
        decision: Decision::Allow,
        scope: Scope {
            folders: folders.to_vec(),
            ..Scope::default()
        },
    }
}

/// Подключает чужую программу с такими правами.
fn join(host: &Host, name: &str, grants: Vec<Grant>) -> Link {
    let connector = ConnectorId::new(name).unwrap();
    host.set_rights(&connector, Rights::read(&DiskFiles, grants));
    let guest = host.session().connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new(name).unwrap(),
            resume: None,
            deliveries: Vec::new(),
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: Vec::new(),
    });
    guest.unwrap().link
}

struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

#[test]
fn a_program_saves_the_project_and_moves_it_to_another_file() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let marks = desk.markers();
    // Файла у проекта ещё нет, и сам себе он места не выберет.
    assert_eq!(desk.refused(SAVE, Value::Null), reasons::PROJECT_NOT_NAMED);
    let first = desk.file("first.fcreator");
    desk.act(SAVE_AS, json!({ "path": first })).unwrap();
    assert_eq!(markers_in(&first), marks);
    assert_eq!(desk.host.file_state(), FileState::Saved);

    desk.mark(2.0);
    desk.act(SAVE, json!({})).unwrap();
    assert_eq!(markers_in(&first), marks + 1);

    // Дальше проект живёт в другом файле, а прежний остаётся каким был.
    let second = desk.file("second.fcreator");
    desk.act(SAVE_AS, json!({ "path": second })).unwrap();
    desk.mark(3.0);
    desk.act(SAVE, json!({})).unwrap();
    assert_eq!(
        (markers_in(&first), markers_in(&second)),
        (marks + 1, marks + 2)
    );
    assert_eq!(desk.home.path().unwrap(), second);
}

#[test]
fn a_file_is_written_only_where_and_how_it_was_allowed() {
    let desk = Desk::of_service();
    let outside = desk.folder.file("outside.fcreator");
    let refusal = desk.act(SAVE_AS, json!({ "path": outside })).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::WriteFiles));
    assert!(!outside.exists());
    // Чужое имя файла диалог Open потом не показал бы.
    let wrong = desk.file("film.txt");
    let reason = desk.refused(SAVE_AS, json!({ "path": wrong }));
    assert_eq!(reason, reasons::FILE_WRONG_NAME);
    assert!(!wrong.exists());
    // Существующий файл без спроса не заменяют.
    let taken = desk.file("taken.fcreator");
    std::fs::write(&taken, "someone's work").unwrap();
    let reason = desk.refused(SAVE_AS, json!({ "path": taken }));
    assert_eq!(reason, reasons::FILE_EXISTS);
    assert_eq!(std::fs::read(&taken).unwrap(), b"someone's work");
    let replace = json!({ "path": taken, "if_exists": "replace" });
    desk.act(SAVE_AS, replace).unwrap();
    assert_eq!(markers_in(&taken), desk.markers());
    // В свой же файл пишут без оговорок.
    desk.act(SAVE_AS, json!({ "path": taken })).unwrap();
    // Непонятный вход — отказ с названием поля, а не догадка.
    let odd = desk.act(SAVE_AS, json!({ "path": taken, "force": true }));
    assert_eq!(odd.unwrap_err().code, RefusalCode::Malformed);
}

/// Диск, на котором за миг до замены появляется чужая работа.
struct AnotherWritesFirst(Mutex<Option<Vec<u8>>>);

impl ProjectWriter for AnotherWritesFirst {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        if let Some(theirs) = self.0.lock().unwrap().take() {
            std::fs::write(path, theirs).unwrap();
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// `if_exists: replace` — согласие на то, что лежало там в миг просьбы, а не на всё, что успеет появиться.
#[test]
fn a_program_replaces_only_what_it_was_shown() {
    for was_there in [None, Some("former work")] {
        let theirs = b"someone's work".to_vec();
        let disk = Arc::new(AnotherWritesFirst(Mutex::new(Some(theirs.clone()))));
        let home = ProjectHome::written_by(disk);
        let replaces = Arc::new(ReplacesItself::new(home.clone()));
        let desk = Desk::with(home, replaces.clone());
        replaces.serve(&desk.host);
        let path = desk.file("film.fcreator");
        if let Some(former) = was_there {
            std::fs::write(&path, former).unwrap();
        }
        let input = json!({ "path": path, "if_exists": "replace" });
        let reason = desk.refused(SAVE_AS, input.clone());
        let wanted = match was_there {
            None => reasons::FILE_EXISTS,
            Some(_) => reasons::FILE_CHANGED_OUTSIDE,
        };
        assert_eq!(reason, wanted);
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        // Попросили снова, уже видя чужое, — заменяют.
        desk.act(SAVE_AS, input).unwrap();
        assert_eq!(markers_in(&path), desk.markers());
    }
}

#[test]
fn a_failed_write_leaves_the_project_unsaved_and_says_why() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    // На месте файла — папка: записать поверх неё нельзя.
    let folder = desk.file("folder.fcreator");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("inside"), "").unwrap();
    let input = json!({ "path": folder, "if_exists": "replace" });
    let refusal = desk.act(SAVE_AS, input).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::FILE_NOT_WRITTEN));
    // А сюда писать нельзя: узнаётся это уже во время записи.
    let allow = |mode| {
        let rights = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(desk.file(""), rights).unwrap();
    };
    allow(0o500);
    let locked = json!({ "path": desk.file("locked.fcreator") });
    let reason = desk.refused(SAVE_AS, locked);
    allow(0o700);
    assert_eq!(reason, reasons::FILE_NOT_WRITTEN);
    assert_eq!(desk.host.file_state(), FileState::Failed);
    assert_eq!(
        desk.home.path(),
        None,
        "места, куда не записали, у проекта нет"
    );
    // Неудача не держит запись занятой.
    let path = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": path })).unwrap();
    assert_eq!(desk.host.file_state(), FileState::Saved);
}

#[test]
fn another_project_is_opened_only_when_nothing_is_lost() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let marks = desk.markers();
    desk.mark(1.0);
    for (action, input) in [(OPEN, json!({ "path": film })), (NEW, json!({}))] {
        assert_eq!(desk.refused(action, input), reasons::PROJECT_UNSAVED);
        assert_eq!(desk.markers(), marks + 1);
    }
    let open = json!({ "path": film, "unsaved": "discard", "work": desk.work() });
    desk.act(OPEN, open).unwrap();
    assert_eq!(desk.markers(), marks);
    assert_eq!(desk.host.file_state(), FileState::Saved);

    // Непрочитанный файл открытого проекта не трогает.
    let broken = desk.file("broken.fcreator");
    std::fs::write(&broken, "{").unwrap();
    let reason = desk.refused(OPEN, json!({ "path": broken }));
    assert_eq!(reason, reasons::FILE_NOT_READ);
    assert_eq!(desk.home.path().unwrap(), film);
    // И чужой папки тоже: права на чтение даны на одну.
    let outside = desk.folder.file("outside.fcreator");
    std::fs::copy(&film, &outside).unwrap();
    let refusal = desk.act(OPEN, json!({ "path": outside })).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));

    desk.act(NEW, json!({})).unwrap();
    assert_eq!((desk.markers(), desk.home.path()), (0, None));
    // У нового проекта файла нет: прежний он не затрёт.
    assert_eq!(desk.refused(SAVE, json!({})), reasons::PROJECT_NOT_NAMED);
}

/// Кто записал проект сам, меняет только место: взгляд человека в файле остаётся прежним.
#[test]
fn a_program_does_not_change_how_the_project_is_looked_at() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    // Окно записало проект вместе со своим взглядом.
    let view = WindowView {
        preview_quality: PreviewQuality::Draft,
    };
    let to = Destination::free(&film);
    let saving = desk.home.begin_save(
        &desk.host,
        to,
        desk.host.project_turn(),
        Some(view),
        Cause::kernel(),
    );
    let saving = saving.ok().unwrap();
    let stored = saving.store(&AtomicProjectWriter::new());
    assert!(desk.home.finish(&desk.host, &saving, &stored));
    desk.mark(1.0);
    desk.act(SAVE, json!({})).unwrap();
    assert_eq!(load_document(&film).unwrap().view, view);
}

/// Проект открыт в другом окне. Гость слышит об этом сразу после открытия, сохранить поверх не может ничем, а под другим именем —
/// пожалуйста. Другое окно закрыли, и файл с тех пор прежний — пишут в него отсюда.
#[test]
fn a_file_open_elsewhere_is_not_written_from_here() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.act(NEW, json!({})).unwrap();
    let elsewhere = ProjectHome::default();
    let taken = elsewhere.read(film.clone()).unwrap();
    let trouble = |desk: &Desk| {
        let asked = desk
            .session
            .handle(desk.guest, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = asked else {
            panic!("ответ не об обстановке: {asked:?}");
        };
        situation.file_trouble
    };
    desk.act(OPEN, json!({ "path": film })).unwrap();
    assert_eq!(
        trouble(&desk).as_deref(),
        Some(reasons::FILE_OPEN_ELSEWHERE)
    );
    desk.mark(1.0);
    let marks = desk.markers();
    assert_eq!(desk.refused(SAVE, json!({})), reasons::FILE_OPEN_ELSEWHERE);
    let replace = json!({ "path": film, "if_exists": "replace" });
    let refusal = desk.act(SAVE_AS, replace).unwrap_err();
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::FILE_OPEN_ELSEWHERE)
    );
    assert_eq!(markers_in(&film), marks - 1);
    drop(taken);
    desk.act(SAVE, json!({})).unwrap();
    assert_eq!(markers_in(&film), marks);
    assert_eq!(trouble(&desk), None);
    // Теперь занят он здесь, и отпускают его вместе с проектом.
    let other = |home: &ProjectHome| home.read(film.clone()).unwrap().place.trouble();
    assert_eq!(other(&elsewhere), Some(FileTrouble::OpenElsewhere));
    desk.act(NEW, json!({})).unwrap();
    assert_eq!(other(&elsewhere), None);
}

/// Гость открывает копию спасённой работы. Своего файла у неё нет: она не сохранена, и место ей называют заново. Нашлось — копии
/// больше нет.
#[test]
fn a_copy_opened_by_a_program_has_no_file_of_its_own() {
    let desk = Desk::of_service();
    // Гостю открыта одна папка: и копии здесь ложатся в неё.
    desk.home
        .keep_copies_in(SafePlaces::within(&desk.file("kept")));
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = desk
        .home
        .safe_places()
        .keep_calmly(Work::of(&desk.host, &desk.home));
    let inside = copy.unwrap().path().to_owned();
    let discard = json!({ "path": inside, "unsaved": "discard", "work": desk.work() });
    desk.act(OPEN, discard).unwrap();
    assert_eq!(desk.markers(), marks);
    assert_eq!(desk.host.file_state(), FileState::Unsaved);
    assert_eq!(desk.refused(SAVE, json!({})), reasons::PROJECT_NOT_NAMED);
    let film = desk.file("home.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    assert_eq!(markers_in(&film), marks);
    assert!(!inside.exists());
}

/// Копию скопировали файловым менеджером или открыли и сохранили в свой файл. И то и другое — обычный проект: у него свой файл, его не предлагают и не убирают.
#[test]
fn a_copy_made_by_hand_and_a_saved_copy_are_ordinary_projects() {
    let desk = Desk::of_service();
    let (copy, marks) = desk.open_the_rescued_copy();
    let by_hand = copy.with_file_name("by hand.fcreator");
    std::fs::copy(&copy, &by_hand).unwrap();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    assert!(!copy.exists() && by_hand.exists());
    desk.home.let_go();
    let untold = desk.home.safe_places().untold(std::slice::from_ref(&film));
    assert!(untold.is_empty(), "{untold:?}");
    for (path, marks) in [(film, marks), (by_hand, marks - 1)] {
        let next = Next::File(Box::new(desk.home.read(path.clone()).unwrap()));
        let parting = desk.host.parting_with_all();
        desk.home.replace(&desk.host, next, parting).unwrap();
        assert!(desk.home.is_at(&path) && desk.home.rescued_from().is_none());
        assert_eq!(desk.host.file_state(), FileState::Saved);
        assert_eq!(desk.markers(), marks);
    }
}

impl Desk {
    /// Открывает спасённую копию проекта и правит её. Отдаёт её путь и сколько в проекте меток.
    fn open_the_rescued_copy(&self) -> (PathBuf, usize) {
        let path = self.open_the_rescued_copy_as_it_is();
        self.mark(2.0);
        (path, self.markers())
    }

    /// То же, а править её ещё не начали.
    fn open_the_rescued_copy_as_it_is(&self) -> PathBuf {
        self.home
            .keep_copies_in(SafePlaces::within(self.folder.path()));
        self.mark(1.0);
        let copy = self
            .home
            .safe_places()
            .keep_calmly(Work::of(&self.host, &self.home));
        let path = copy.unwrap().path().to_owned();
        let next = Next::File(Box::new(self.home.read(path.clone()).unwrap()));
        self.home
            .replace(&self.host, next, self.host.parting_with_all())
            .unwrap();
        assert!(self.home.rescued_from().is_some());
        path
    }

    /// То же, а потом начинает запись прямо поверх копии.
    fn saving_over_the_rescued_copy(&self) -> (PathBuf, usize, Saving) {
        let (path, marks) = self.open_the_rescued_copy();
        let to = Destination::replacing(&path, FilePrint::on_disk(&path).unwrap().unwrap());
        let saving = self
            .home
            .begin_save(
                &self.host,
                to,
                self.host.project_turn(),
                None,
                Cause::kernel(),
            )
            .ok()
            .unwrap();
        (path, marks, saving)
    }

    /// То, что делает последняя запись, когда всё уже лежит в своём файле.
    fn clean_up(&self) {
        self.home.is_safe_in_file(self.home.reached(&self.host));
    }
}

/// Спасённую копию записали её же файлом. С первого мига записи это дом проекта, и уборка копий его не касается: ни пока файл пишут, ни
/// когда он уже лёг, а ядро о нём ещё не знает, ни потом.
#[test]
fn a_copy_that_becomes_the_file_of_the_project_is_not_cleaned_away() {
    let desk = Desk::of_service();
    let (path, marks, saving) = desk.saving_over_the_rescued_copy();
    desk.clean_up();
    assert_eq!(markers_in(&path), marks - 1, "ещё не писали");
    let stored = saving.store(&AtomicProjectWriter::new());
    desk.clean_up();
    assert_eq!(markers_in(&path), marks);
    assert!(desk.home.finish(&desk.host, &saving, &stored));
    assert_eq!(desk.host.file_state(), FileState::Saved);
    desk.clean_up();
    assert_eq!(markers_in(&path), marks);
    assert!(desk.home.is_at(&path) && desk.home.rescued_from().is_none());
    desk.home.let_go();
    let untold = desk.home.safe_places().untold(&[]);
    assert!(untold.is_empty(), "это уже не копия: {untold:?}");
}

/// Копию положили, а рассказать о ней проекту не успели: поверх неё его уже записали. Копией она не считается и тогда.
#[test]
fn a_copy_told_of_after_it_became_the_file_is_still_the_file() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let work = Work::of(&desk.host, &desk.home);
    let turn = work.turn;
    let copy = desk.home.safe_places().keep_calmly(work).unwrap();
    let to = Destination::replacing(
        copy.path(),
        FilePrint::on_disk(copy.path()).unwrap().unwrap(),
    );
    write(
        &desk.host,
        &desk.home,
        to,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    desk.home.is_kept_in(copy.clone(), turn);
    desk.clean_up();
    assert_eq!(markers_in(copy.path()), desk.markers());
}

/// Копия не легла. Пустого файла под именем проекта после неё не остаётся, а чужое, которое успели туда положить, цело.
#[test]
fn a_copy_that_was_not_written_leaves_no_blank() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let name = "work.fcreator";
    for (inside, is_left) in [("", false), ("their work", true)] {
        let path = desk.file(name);
        let work = Work::of(&desk.host, &desk.home);
        let copy = KeptCopy::in_a_blank(path.clone(), &work);
        std::fs::write(&path, inside).unwrap();
        copy.has_not_landed();
        assert_eq!(path.exists(), is_left, "{inside:?}");
    }
}

/// Копию решили открыть заново: её уже прочли, а нынешний проект, спасённый из неё же, тем временем сохранили в другой файл. Убирать её
/// поздно: она вот-вот станет чьим-то домом. Раздумали открывать — она просто остаётся лежать.
#[test]
fn a_copy_that_is_being_opened_is_not_cleaned_away() {
    let desk = Desk::of_service();
    let (path, _) = desk.open_the_rescued_copy();
    let read = desk.home.read(path.clone()).unwrap();
    let film = desk.file("film.fcreator");
    let to = Destination::free(&film);
    write(
        &desk.host,
        &desk.home,
        to,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    desk.clean_up();
    assert!(path.exists(), "её уже прочли");
    let next = Next::File(Box::new(read));
    let replaced = desk.home.replace(
        &desk.host,
        next,
        Parting::losing_nothing(desk.host.project_turn()),
    );
    replaced.unwrap();
    let rescued = desk.home.rescued_from();
    assert!(rescued.is_some_and(|own| own.path() == path));
}

/// То же вживую: система просит закончить в тот миг, когда ядро узнало, что проект записан, и уборка идёт наперегонки с концом записи.
#[test]
fn the_end_of_a_save_and_the_cleaning_do_not_race_for_the_file() {
    for round in 0..20 {
        let desk = Desk::of_service();
        let (path, marks, saving) = desk.saving_over_the_rescued_copy();
        // Копий у проекта ещё несколько: пока их убирают, время у соперника есть.
        for _ in 0..4 {
            let work = Work::of(&desk.host, &desk.home);
            let turn = work.turn;
            let copy = desk.home.safe_places().keep_calmly(work).unwrap();
            desk.home.is_kept_in(copy, turn);
        }
        std::thread::scope(|threads| {
            threads.spawn(|| {
                while desk.host.file_state() != FileState::Saved {
                    std::hint::spin_loop();
                }
                // Не один раз: первый взгляд мог прийтись на миг, когда копию держат.
                (0..20).for_each(|_| desk.clean_up());
            });
            saving
                .carry_out(&desk.host, &AtomicProjectWriter::new())
                .unwrap();
        });
        assert!(path.exists(), "круг {round}: проект убрали");
        assert_eq!(markers_in(&path), marks);
        assert_eq!(desk.home.safe_places().untold(&[]), Vec::<PathBuf>::new());
    }
}

/// Работа уже в своём файле, а копию прямо сейчас держит другое дело: пишет её или читает. Уборка его не ждёт и копии не забывает: убирает
/// в следующий раз.
#[test]
fn a_copy_in_use_is_cleaned_away_later() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    desk.mark(1.0);
    let work = Work::of(&desk.host, &desk.home);
    assert!(work.copies().is_empty());
    let turn = work.turn;
    let copy = desk.home.safe_places().keep_calmly(work).unwrap();
    desk.home.is_kept_in(copy.clone(), turn);
    assert_eq!(Work::of(&desk.host, &desk.home).copies().len(), 1);
    let busy = desk.home.occupies(copy.file().real());
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.clean_up();
    assert!(copy.path().exists(), "убрать её сейчас нельзя");
    drop(busy);
    // Файл, в котором та же работа, тем временем унесли. Подтвердить её больше нечем, и копия остаётся.
    let aside = desk.file("carried away.fcreator");
    std::fs::rename(&film, &aside).unwrap();
    desk.clean_up();
    assert!(copy.path().exists(), "она последняя");
    std::fs::rename(&aside, &film).unwrap();
    desk.clean_up();
    assert!(!copy.path().exists());
    assert!(Work::of(&desk.host, &desk.home).copies().is_empty());
}

/// Система просит закончить, и поток завершения бережёт один проект, а главный в тот же миг открыл копию другого. Сбережённое — не о ней:
/// копия остаётся лежать.
#[test]
fn ending_one_project_does_not_remove_the_copy_of_the_next() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let marks = desk.markers();
    let copy = places.keep_calmly(Work::of(&desk.host, &desk.home));
    let copy = copy.unwrap().path().to_owned();
    // Весь проект лежит в своём файле, кроме счёта номеров: его в конце дописывают.
    let film = desk.file("film.fcreator");
    let survivor = offered::Survivor::of(&copy);
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    survivor.is_still_there();
    desk.mark(2.0);
    desk.session.undo(desk.owner).unwrap();
    assert_eq!(desk.host.file_state(), FileState::Saved);
    // Файл занят, и счёт ждёт своей очереди. Тут и открывают копию.
    let busy = Mutex::new(Some(desk.home.occupies(&film)));
    let open_the_copy = || {
        if let Some(turn) = busy.lock().unwrap().take() {
            let next = desk.home.read(copy.clone()).unwrap();
            let next = Next::File(Box::new(next));
            let done = desk.home.replace(
                &desk.host,
                next,
                Parting::losing_nothing(desk.host.project_turn()),
            );
            done.unwrap();
            drop(turn);
        }
        false
    };
    let own_file = crate::ending::AtTheEnd::SaveTheFile;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    last.keep(PATIENCE, &open_the_copy).unwrap();
    assert!(busy.lock().unwrap().is_none(), "копию так и не открыли");
    assert!(copy.exists(), "копию другого проекта убрали");
    assert_eq!(markers_in(&copy), marks);
    assert!(desk.home.rescued_from().is_some());
}

/// Запись начали, а проект сменили раньше, чем до файла дошла очередь. В файле прежнего — его же содержимое, места нынешнего
/// она не трогает. А занял нынешний этот самый файл — запоздалая запись его не затирает.
#[test]
fn a_late_write_belongs_to_its_own_project() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.mark(1.0);
    let marks = desk.markers();
    let late = |home: &ProjectHome| {
        let saving = home.begin_save(
            &desk.host,
            Destination::OwnFile,
            desk.host.project_turn(),
            None,
            Cause::kernel(),
        );
        saving.ok().unwrap()
    };
    let first = late(&desk.home);
    let discard = |desk: &Desk| json!({ "unsaved": "discard", "work": desk.work() });
    desk.act(NEW, discard(&desk)).unwrap();
    let stored = first.store(&AtomicProjectWriter::new());
    assert!(stored.is_ok());
    assert!(!desk.home.finish(&desk.host, &first, &stored));
    assert_eq!(markers_in(&film), marks, "файл прежнего полон");
    assert_eq!(desk.home.path(), None, "места ему не досталось");

    let other = desk.file("other.fcreator");
    desk.act(SAVE_AS, json!({ "path": other })).unwrap();
    let second = late(&desk.home);
    desk.act(NEW, discard(&desk)).unwrap();
    for seconds in [1.0, 2.0, 3.0] {
        desk.mark(seconds);
    }
    let replace = json!({ "path": other, "if_exists": "replace" });
    desk.act(SAVE_AS, replace).unwrap();
    let stored = second.store(&AtomicProjectWriter::new());
    assert!(matches!(stored, Err(StoreError::Superseded)));
    assert_eq!(markers_in(&other), 3, "новое цело");
}

/// Каждый проект пишется только в свой файл, как бы ни сошлись смена проекта, чужая правка и автосохранение. Проекты узнают по размеру
/// кадра: его никто не правит.
#[test]
fn a_project_is_never_written_over_the_file_of_another() {
    let desk = Desk::of_service();
    let sizes = [("one.fcreator", 1000), ("two.fcreator", 500)];
    let files = sizes.map(|(name, width)| {
        let path = desk.file(name);
        let usual = ProjectSettings::default();
        let size = FrameSize::new(width, width).unwrap();
        let settings = ProjectSettings::new(size, usual.frame_rate(), usual.audio());
        let project = Project::new(settings);
        save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
        (path, width)
    });
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Упавшая проверка тоже отпускает соседние потоки.
        let _end = SetOnDrop(&is_over);
        scope.spawn(|| {
            while !is_over.load(Ordering::Acquire) {
                let scope = AutosaveScope::Everything;
                let Some(saving) = desk.home.begin_autosave(&desk.host, scope) else {
                    continue;
                };
                // Сменили посреди записи — тоже ответ, а не ошибка проверки.
                let _ = saving.carry_out(&desk.host, &AtomicProjectWriter::new());
            }
        });
        scope.spawn(|| {
            for number in 0.. {
                if is_over.load(Ordering::Acquire) {
                    return;
                }
                let at = Time::try_from_secs_f64(1000.0 + f64::from(number)).unwrap();
                let marker = EditorCommand::AddMarker { at };
                // Проект сменили раньше, чем правка до него дошла, — тоже ответ.
                let _ = desk.session.apply(desk.owner, Place::MAIN, marker);
                // Чаще незачем: важно лишь, чтобы у каждого проекта была своя работа, которой нет в файле.
                std::thread::sleep(Duration::from_micros(200));
            }
        });
        for round in 0..200 {
            let (path, width) = &files[round % 2];
            // Правят его без передышки, и согласие потерять правки то и дело опаздывает.
            while let Err(refusal) = {
                let next = Next::File(Box::new(desk.home.read(path.clone()).unwrap()));
                let parting = desk.host.parting_with_all();
                desk.home.replace(&desk.host, next, parting)
            } {
                assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_UNSAVED));
            }
            desk.mark(1.0 + round as f64);
            let now = desk.session.view(desk.owner).unwrap().confirmed;
            assert_eq!(now.settings().frame_size().width(), *width);
        }
    });
    for (path, width) in files {
        let kept = load_document(&path).unwrap().document;
        assert_eq!(kept.settings().frame_size().width(), width, "{path:?}");
    }
}

/// Окно взялось за просьбу, спросило человека и отказало: отказ доходит до того, кто просил.
#[test]
fn the_window_answers_the_one_who_asked() {
    let errands = Arc::<Errands>::default();
    let (woken, wakes) = std::sync::mpsc::channel();
    errands.wake_by(move || {
        let _ = woken.send(());
    });
    let desk = Desk::with(ProjectHome::default(), errands.clone());
    let discard = json!({ "unsaved": "discard", "work": desk.work() });
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| desk.act(NEW, discard));
        wakes.recv_timeout(PATIENCE).unwrap();
        let errand = errands.take().unwrap();
        let Wish::Project { next, leaving } = &errand.wish else {
            panic!("просили о проекте, а не об окне");
        };
        assert_eq!(leaving.parting, desk.host.parting_with_all());
        assert!(matches!(next, Next::New(_)));
        let refusal = Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY);
        errand.answer.give(Err(refusal.clone()));
        assert_eq!(asking.join().unwrap(), Err(refusal));
        // Бросили, не ответив, — это тоже отказ, а не вечное ожидание.
        let asking = scope.spawn(|| desk.act(NEW, json!({ "unsaved": "discard" })));
        wakes.recv_timeout(PATIENCE).unwrap();
        errands.give_up();
        let reason = asking.join().unwrap().unwrap_err().reason;
        assert_eq!(reason.as_deref(), Some(reasons::WINDOW_BUSY));
    });
}

/// Окно спрятано и не просыпается: просьбу забирают назад, и потом она не исполнится неожиданно.
#[test]
fn an_errand_nobody_took_is_taken_back() {
    let errands = Arc::new(Errands::taken_within(Duration::from_millis(1)));
    let desk = Desk::with(ProjectHome::default(), errands.clone());
    let reason = desk.refused(NEW, json!({ "unsaved": "discard" }));
    assert_eq!(reason, reasons::WINDOW_BUSY);
    assert!(errands.take().is_none());
}

/// Помощник, которому дали предлагать, стоит в своей ветке. Править её он вправе как хочет, но проект у всех один: ни новым, ни
/// другим он его не заменит, даже согласившись потерять незаписанное, и в файл не запишет.
#[test]
fn standing_in_ones_own_branch_does_not_open_the_whole_project() {
    let desk = Desk::of_service();
    desk.mark(1.0);
    let marks = desk.markers();
    let other = desk.file("other.fcreator");
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    save_document(&film, &other, &AtomicProjectWriter::new()).unwrap();
    let inside = [desk.folder.file("allowed").display().to_string()];
    let grants = vec![
        grant(Right::ReadProject, &[]),
        grant(Right::EditOwnVariant, &[]),
        grant(Right::ReadFiles, &inside),
        grant(Right::WriteFiles, &inside),
    ];
    let helper = join(&desk.host, "suggester", grants);
    let made = desk.act_as(helper, "variant.make", json!({ "name": "Mine" }));
    assert_eq!(made.unwrap()["id"], json!(2));
    let project = desk.session.view(desk.owner).unwrap().project;
    let attempts = [
        (NEW, json!({ "unsaved": "discard" }), Right::EditDirectly),
        (
            OPEN,
            json!({ "path": other, "unsaved": "discard" }),
            Right::EditDirectly,
        ),
        (SAVE, json!({}), Right::SaveProject),
        (
            SAVE_AS,
            json!({ "path": desk.file("mine.fcreator") }),
            Right::SaveProject,
        ),
    ];
    for (action, input, missing) in attempts {
        let refusal = desk.act_as(helper, action, input).unwrap_err();
        assert_eq!(
            refusal.missing_right,
            Some(missing),
            "{action}: {refusal:?}"
        );
    }
    assert!(!desk.file("mine.fcreator").exists());
    assert_eq!(desk.markers(), marks);
    assert_eq!(desk.session.view(desk.owner).unwrap().project, project);
}
