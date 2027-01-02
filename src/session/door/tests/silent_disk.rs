//! Папка программы на диске, который перестал отвечать: окну это не заметно, отнятое отнимается сразу, а права встают сами,
//! когда диск очнётся.
use super::*;
use crate::session::door::{RightChoice, connectors::FILE_NAME, private_file};
use kernel::{DiskFiles, Files};
use protocol::Scope;
use std::{
    io,
    path::Path,
    sync::{
        Condvar, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Сколько даётся тому, что окно делает в кадре. Диск молчит вечно, поэтому ждущий его не уложится ни в какой срок, а запас
/// здесь только на занятую машину.
const FRAME: Duration = Duration::from_secs(2);

/// Диск, одна папка которого по команде перестаёт отвечать.
#[derive(Default)]
struct Disk {
    silent: Mutex<Option<PathBuf>>,
    woke: Condvar,
    /// Сколько потоков сейчас ждут ответа.
    stuck: AtomicUsize,
}

impl Disk {
    fn falls_silent(&self, folder: &Path) {
        *self.silent.lock().unwrap() = Some(folder.to_owned());
    }

    fn answers_again(&self) {
        *self.silent.lock().unwrap() = None;
        self.woke.notify_all();
    }

    fn wait_for(&self, path: &Path) {
        let is_silent = |silent: &mut Option<PathBuf>| {
            let folder = silent.as_ref();
            folder.is_some_and(|folder| path.starts_with(folder))
        };
        let mut silent = self.silent.lock().unwrap();
        if !is_silent(&mut silent) {
            return;
        }
        self.stuck.fetch_add(1, Ordering::SeqCst);
        let waited = self.woke.wait_while(silent, is_silent);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
        self.stuck.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Files for Disk {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.wait_for(path);
        DiskFiles.real_path(path)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        self.wait_for(path);
        DiskFiles.is_link(path)
    }
}

impl Program {
    /// Запуск редактора над этим диском: окно список не ждёт.
    fn over_disk(folder: &TempDir, disk: &Arc<Disk>) -> Self {
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        let limits = ClientSettings::default();
        let host = crate::session::open(film, &limits, HistoryLimits::default()).unwrap();
        let owner = connect_window(&host.session()).unwrap().link;
        let files: Arc<dyn Files> = disk.clone();
        let owner_is = OwnerIs::AtTheWindow(Arc::new(|| ()));
        let desk = in_a_frame("запуск редактора", || {
            DoorDesk::closed_over(files, &host, Some(&settings_in(folder)), owner_is)
        });
        wait("список прочитан", || desk.is_read());
        let _keeper = Keeper::of_dues(host.clone()).unwrap();
        Self {
            host,
            owner,
            desk,
            _keeper,
        }
    }

    /// Щелчок в окне: ответ приходит потом, а сам щелчок ничего не ждёт.
    fn clicks(&self, action: DoorAction) -> Asked {
        in_a_frame("щелчок", || self.desk.ask(action, None))
    }

    /// Щелчок и ответ на него.
    fn does(&self, action: DoorAction) {
        let answer = match self.clicks(action.clone()) {
            Asked::Ready(answer) => answer,
            Asked::Pending(pending) => pending.wait(PATIENCE),
        };
        assert_eq!(answer, Ok(DoorAnswer::Done), "{action:?}");
    }

    fn folders_shown(&self, id: &ConnectorId) -> Vec<String> {
        in_a_frame("карточка", || self.seen(id).silent_folders)
    }

    fn may_read_files(&self, id: &ConnectorId) -> bool {
        let rights = self.rights_in_the_core(id);
        let is_open =
            |grant: &Grant| grant.right == Right::ReadFiles && grant.decision != Decision::Deny;
        rights.iter().any(is_open)
    }
}

/// То, что делает поток окна: обязано кончиться, молчит диск или нет.
fn in_a_frame<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let done = work();
    assert!(began.elapsed() < FRAME, "окно ждало: {what}");
    done
}

/// Программа с папкой, в которой ей можно читать и писать.
struct Granted {
    folder: TempDir,
    shared: PathBuf,
    disk: Arc<Disk>,
    helper: (ConnectorId, Secret),
}

impl Granted {
    fn new(name: &str) -> Self {
        let folder = TempDir::new(name);
        let shared = folder.file("shared");
        std::fs::create_dir(&shared).unwrap();
        let shared = shared.canonicalize().unwrap();
        let disk = Arc::new(Disk::default());
        let program = Program::over_disk(&folder, &disk);
        let helper = program.add("Helper", Level::Edit);
        program.does(with_folder(&helper.0, &shared));
        wait("права по папке", || {
            program.may_read_files(&helper.0)
        });
        Self {
            folder,
            shared,
            disk,
            helper,
        }
    }

    fn start(&self) -> Program {
        Program::over_disk(&self.folder, &self.disk)
    }

    fn with_folder(&self) -> DoorAction {
        with_folder(&self.helper.0, &self.shared)
    }

    /// Так папку убирают с карточки.
    fn without_folders(&self) -> DoorAction {
        DoorAction::RemoveFolder {
            connector: self.helper.0.clone(),
            folder: self.shared.to_str().unwrap().to_owned(),
        }
    }
}

fn with_folder(id: &ConnectorId, folder: &Path) -> DoorAction {
    let access = Access {
        folders: vec![folder.to_str().unwrap().to_owned()],
        ..Access::usual(Level::Edit)
    };
    DoorAction::SetGrants {
        connector: id.clone(),
        grants: access.grants(),
    }
}

/// Папка замолчала навсегда. Редактор открывается, страница показывается, правка, удаление папки и «Turn off» кончаются,
/// отключённая программа получает отказ. Спрашивает диск один поток, сколько бы раз ни просили.
#[test]
fn a_silent_folder_holds_no_click_and_no_start() {
    let granted = Granted::new("door-silent");
    let id = granted.helper.0.clone();
    granted.disk.falls_silent(&granted.shared);
    let mut program = granted.start();
    in_a_frame("открытие каналов", || {
        program.open(&granted.folder)
    });
    let silent = vec![granted.shared.to_str().unwrap().to_owned()];
    wait(
        "карточка говорит, что папка не отвечает",
        || program.folders_shown(&id) == silent,
    );
    assert_eq!(program.rights_in_the_core(&id), [], "вслепую не разрешают");
    let client = program.connect(&granted.helper).unwrap();
    assert!(mark(&client, "1s").is_err());

    for _ in 0..3 {
        program.does(DoorAction::Rename {
            connector: id.clone(),
            name: "Renamed".to_owned(),
        });
        program.does(granted.with_folder());
        // Смена срока.
        program.does(DoorAction::SetUntil {
            connector: id.clone(),
            until: Some(4_000_000_000),
        });
    }
    assert_eq!(granted.disk.stuck.load(Ordering::SeqCst), 1);

    // Убранную папку не читают: права без неё встают, хотя диск так и молчит.
    program.does(granted.without_folders());
    wait("права без папки", || {
        !program.rights_in_the_core(&id).is_empty()
    });
    mark(&client, "2s").unwrap();
    assert_eq!(program.folders_shown(&id), Vec::<String>::new());

    // Плашка с вопросом: ответ на неё диска не касается и с молчащей папкой в списке.
    program.does(DoorAction::SetRight {
        connector: id.clone(),
        right: Right::EditDirectly,
        choice: RightChoice::Ask,
    });
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| mark(&client, "4s"));
        wait("вопрос дошёл до окна", || {
            !program.desk.view().questions.is_empty()
        });
        let question = program.desk.view().questions[0].id;
        let answer = Answer::Once;
        program.does(DoorAction::Answer { question, answer });
        asking.join().unwrap().unwrap();
    });

    program.does(granted.with_folder());
    program.does(DoorAction::Disconnect(id.clone()));
    assert!(mark(&client, "3s").is_err(), "отключённая правит");
    assert!(program.connect(&granted.helper).is_err());
    // И закрытие молчащего диска не ждёт.
    in_a_frame("закрытие", || drop(program));
    granted.disk.answers_again();
}

/// Диск очнулся: права по папке встают сами, без человека.
#[test]
fn rights_come_by_themselves_when_the_disk_answers() {
    let granted = Granted::new("door-wakes");
    let id = &granted.helper.0;
    granted.disk.falls_silent(&granted.shared);
    let mut program = granted.start();
    wait("папка не отвечает", || {
        !program.folders_shown(id).is_empty()
    });
    assert!(!program.may_read_files(id));
    let (woken, wakes) = std::sync::mpsc::channel();
    program.desk.wake_by(move || {
        // Проверка могла уже кончиться: будить некого.
        let _heard = woken.send(());
    });
    granted.disk.answers_again();
    // Карточка перерисуется сама: окно будят, а не ждут, пока человек шевельнёт мышью.
    wakes.recv_timeout(PATIENCE).expect("окно не разбудили");
    wait("права по папке", || program.may_read_files(id));
    assert_eq!(program.folders_shown(id), Vec::<String>::new());
}

/// Файл списка занят или не пишется. Отнятое отнято сразу, до всякой записи, и остаётся отнятым, если записать не вышло.
#[test]
fn what_is_taken_away_is_gone_before_the_file_is_written() {
    let granted = Granted::new("door-held");
    let id = granted.helper.0.clone();
    let mut program = granted.start();
    program.open(&granted.folder);
    let client = program.connect(&granted.helper).unwrap();
    wait("права по папке", || program.may_read_files(&id));
    let record = settings_in(&granted.folder).join(FILE_NAME);
    let held = private_file::Turn::wait(&record).unwrap();
    let taken = program.clicks(DoorAction::Disconnect(id.clone()));
    assert!(mark(&client, "1s").is_err(), "отключённая правит до записи");
    let let_in = program.clicks(DoorAction::LetIn(id.clone()));
    // Вернуть можно только по записанному.
    assert_eq!(program.rights_in_the_core(&id), []);
    // Чужой замок ждут недолго: держать его дольше значило бы проверять уже отказ записи.
    drop(held);
    for asked in [taken, let_in] {
        let Asked::Pending(pending) = asked else {
            panic!("список правят без записи");
        };
        assert_eq!(pending.wait(PATIENCE), Ok(DoorAnswer::Done));
    }
    wait("снова пускают", || {
        program.connect(&granted.helper).is_ok()
    });
}

/// Записать не вышло: человеку это сказано, а сужение остаётся в силе до конца запуска.
#[cfg(unix)]
#[test]
fn a_narrowing_that_was_not_written_still_holds() {
    use std::os::unix::fs::PermissionsExt as _;
    let granted = Granted::new("door-unwritten");
    let id = granted.helper.0.clone();
    let mut program = granted.start();
    program.open(&granted.folder);
    wait("права по папке", || program.may_read_files(&id));
    let folder = settings_in(&granted.folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&folder, permissions).unwrap();
    };
    mode(0o500);
    let Asked::Pending(pending) = program.clicks(granted.without_folders()) else {
        panic!("список правят без записи");
    };
    let answer = pending.wait(PATIENCE);
    mode(0o700);
    assert!(
        matches!(
            answer,
            Err(DoorError::Connectors(ConnectorsError::NotWritten { .. }))
        ),
        "{answer:?}"
    );
    assert!(!program.may_read_files(&id), "отнятое вернулось");
    // Другое записалось, а неудавшееся сужение так и держит: в файле папка есть, а права по ней нет.
    program.does(DoorAction::SetRight {
        connector: id.clone(),
        right: Right::Export,
        choice: RightChoice::Allow,
    });
    assert!(
        !program.may_read_files(&id),
        "отнятое вернулось с чужой записью"
    );
    // А сказанное заново и записанное действует: отключили и впустили.
    program.does(DoorAction::Disconnect(id.clone()));
    program.does(DoorAction::LetIn(id.clone()));
    wait("снова пускают", || {
        program.connect(&granted.helper).is_ok()
    });
    assert!(!program.may_read_files(&id));
}

/// Молчащая папка закрывает всё и тогда, когда поверх лежит незаписанное сужение: прежним ответам диска о ней не верят.
#[cfg(unix)]
#[test]
fn a_silent_folder_closes_everything_under_an_unwritten_narrowing() {
    use std::os::unix::fs::PermissionsExt as _;
    let granted = Granted::new("door-late-narrow");
    let id = granted.helper.0.clone();
    let program = granted.start();
    wait("права по папке", || program.may_read_files(&id));
    let folder = settings_in(&granted.folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&folder, permissions).unwrap();
    };
    mode(0o500);
    let narrowing = program.desk.carry_out(DoorAction::SetRight {
        connector: id.clone(),
        right: Right::Export,
        choice: RightChoice::Deny,
    });
    mode(0o700);
    assert!(narrowing.is_err(), "{narrowing:?}");
    granted.disk.falls_silent(&granted.shared);
    // Любая записавшаяся перемена прав заставляет спросить диск заново.
    let (connector, until) = (id.clone(), Some(u64::from(u32::MAX)));
    program.does(DoorAction::SetUntil { connector, until });
    wait("папка не отвечает", || {
        !program.folders_shown(&id).is_empty()
    });
    assert!(
        program.rights_in_the_core(&id).is_empty(),
        "пока папка молчит, нельзя ничего"
    );
    granted.disk.answers_again();
}

/// Убранную папку помнит только строка «спрашивать»: замолчав, она никого не держит.
#[test]
fn a_removed_folder_that_fell_silent_holds_nobody() {
    let granted = Granted::new("door-gone-silent");
    let id = granted.helper.0.clone();
    let gone = granted.folder.file("gone");
    std::fs::create_dir(&gone).unwrap();
    let gone = gone.canonicalize().unwrap();
    let [shared, removed] = [&granted.shared, &gone].map(|own| own.display().to_string());
    let program = granted.start();
    let grant = |right, decision, folders: &[&String]| Grant {
        right,
        decision,
        scope: Scope {
            folders: folders.iter().map(|own| (*own).clone()).collect(),
            ..Scope::default()
        },
    };
    let grants = vec![
        grant(Right::ReadFiles, Decision::Allow, &[&shared]),
        grant(Right::WriteFiles, Decision::Ask, &[&shared, &removed]),
    ];
    let connector = id.clone();
    program.does(DoorAction::SetGrants { connector, grants });
    let (connector, folder) = (id.clone(), removed.clone());
    program.does(DoorAction::RemoveFolder { connector, folder });
    let mut written = program.seen(&id).connector.grants.into_iter();
    assert!(
        written.any(|grant| grant.scope.folders.contains(&removed)),
        "без строки, помнящей убранную папку, проверка ничего не проверяет"
    );
    drop(program);
    granted.disk.falls_silent(&gone);
    let program = granted.start();
    wait("права по оставшейся папке", || {
        program.may_read_files(&id)
    });
    assert_eq!(program.folders_shown(&id), Vec::<String>::new());
    granted.disk.answers_again();
}
