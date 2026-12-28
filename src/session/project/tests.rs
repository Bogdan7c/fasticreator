//! Файл проекта по просьбе чужой программы: настоящая сессия, настоящие папки, гость со своими правами.
use super::*;
use crate::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        project::Place,
        time::Time,
        window_view::WindowView,
    },
    session::{ClientSettings, connect_window},
    test_support::TempDir,
};
use kernel::{Arrival, DiskFiles, Link, Rights, Session, Standing};
use protocol::{
    Action, ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, OperationId, Request,
    RequestId, Scope, ServerMessage,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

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
        let host = crate::session::start(film, &limits, HistoryLimits::default(), actions).unwrap();
        let session = host.session();
        let owner = connect_window(&session).unwrap().link;
        let connector = ConnectorId::new("helper").unwrap();
        let allowed = folder.file("allowed").display().to_string();
        let grant = |right, folders: &[String]| Grant {
            right,
            decision: Decision::Allow,
            scope: Scope {
                folders: folders.to_vec(),
                ..Scope::default()
            },
        };
        let inside = std::slice::from_ref(&allowed);
        let grants = vec![
            grant(Right::ReadProject, &[]),
            grant(Right::EditDirectly, &[]),
            grant(Right::SaveProject, &[]),
            grant(Right::Export, &[]),
            grant(Right::ReadFiles, inside),
            grant(Right::WriteFiles, inside),
        ];
        host.set_rights(&connector, Rights::read(&DiskFiles, grants));
        let guest = session.connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name: ClientName::new("Helper").unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Guest(connector),
            kind: ClientKind::Program,
            deliveries: Vec::new(),
        });
        Self {
            guest: guest.unwrap().link,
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
        let number = self.asked.fetch_add(1, Ordering::Relaxed);
        // Просьбу, посланную раньше, чем клиент узнал о смене проекта, ядро не исполнит.
        let answer = self
            .session
            .handle(self.guest, RequestId(number), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("ответ не об обстановке: {answer:?}");
        };
        let request = Request::Act(Action {
            operation: OperationId::new(format!("act-{number}")).unwrap(),
            seen: situation.event,
            action: action.to_owned(),
            input,
        });
        match self.session.handle(self.guest, RequestId(number), request) {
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

fn markers_in(path: &Path) -> usize {
    let file = ProjectFile::read(path.to_owned()).unwrap();
    file.document.markers().len()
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
    let open = json!({ "path": film, "unsaved": "discard" });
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

/// Экспорт пока не для чужих программ, и сказано это причиной, а не молчанием.
#[test]
fn what_cannot_be_done_here_is_told_with_its_reason() {
    let desk = Desk::of_service();
    assert_eq!(desk.refused(EXPORT, json!({})), reasons::ENGINE_NOT_HERE);
    let named: Vec<String> = described::all().into_iter().map(|one| one.id).collect();
    assert_eq!(named, [SAVE, SAVE_AS, OPEN, NEW, EXPORT]);
    // Каждое названо и в описании для чужих разработчиков, вместе со всем, что оно принимает.
    let guide = include_str!("../../../docs/core/clients.md");
    for action in described::all() {
        let start = format!("| `{}` |", action.id);
        let row = guide.lines().find(|line| line.starts_with(&start));
        let row = row.unwrap_or_else(|| panic!("в описании нет {}", action.id));
        let properties = action.input["properties"].as_object().unwrap();
        for field in properties.keys() {
            assert!(row.contains(&format!("`{field}`")), "нет {field} в: {row}");
        }
    }
}

/// Кто записал проект сам, меняет только место: взгляд человека в файле остаётся прежним.
#[test]
fn a_program_does_not_change_how_the_project_is_looked_at() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    let view = WindowView::USUAL;
    desk.home.is_written(&film, view);
    desk.act(SAVE, json!({})).unwrap();
    assert_eq!(ProjectFile::read(film).unwrap().view, view);
}

/// Пока писали прежний проект, открыли другой: файл прежнего ему не достаётся, иначе следующее сохранение затёрло бы его.
#[test]
fn a_late_write_does_not_give_its_file_to_the_next_project() {
    let home = ProjectHome::default();
    let late = home.starts_moving(Path::new("/films/former.fcreator"));
    let next = PathBuf::from("/films/next.fcreator");
    home.settle(Some((next.clone(), WindowView::USUAL)));
    home.moved(late);
    assert_eq!(home.path(), Some(next));
    home.moved(home.starts_moving(Path::new("/films/moved.fcreator")));
    assert_eq!(home.path().unwrap(), Path::new("/films/moved.fcreator"));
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
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| desk.act(NEW, json!({ "unsaved": "discard" })));
        wakes.recv_timeout(PATIENCE).unwrap();
        let errand = errands.take().unwrap();
        assert_eq!(errand.unsaved, Unsaved::Discard);
        assert!(matches!(errand.next, Next::New(_)));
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
