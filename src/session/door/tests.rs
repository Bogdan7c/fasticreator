//! Дверь программы целиком: настоящая сессия, настоящие каналы, файл коннекторов во временной папке и клиент из библиотеки
//! для чужих программ.
mod at_once;
mod edits;
mod narrowing;
mod rights;
mod roles;
mod silent_disk;
mod storage;
mod turned_off;

use super::{profiles::Proven, settings::WebAddress, view::ClientView, *};
use crate::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        project::Place as OpenPlace,
        time::Time,
    },
    session::{Keeper, connect_window},
    test_support::TempDir,
};
use channel::SecretPrint;
use client::{Client, Entrance, Error, Local, Settings, Web};
use kernel::{Arrival, Link, Standing, reasons};
use protocol::{
    ClientKind, ClientName, Decision, EventBody, Greeting, Place, Receipt, RefusalCode, Right,
    VariantId,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Mutex, mpsc},
    time::Instant,
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Программа со своей дверью. Папка настроек общая у всех, кого открыли над ней.
struct Program {
    host: Host,
    owner: Link,
    desk: DoorDesk,
    _keeper: Keeper,
}

impl Program {
    fn over(folder: &TempDir) -> Self {
        Self::with(folder, OwnerIs::AtTheWindow(Arc::new(|| ())))
    }

    fn with(folder: &TempDir, owner_is: OwnerIs) -> Self {
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        let limits = ClientSettings::default();
        let host = crate::session::open(film, &limits, HistoryLimits::default()).unwrap();
        let owner = connect_window(&host.session()).unwrap().link;
        let desk = DoorDesk::closed(&host, Some(&settings_in(folder)), owner_is);
        let _keeper = Keeper::of_dues(host.clone()).unwrap();
        Self {
            host,
            owner,
            desk,
            _keeper,
        }
    }

    /// Открывает оба канала: сокет — в папке проверки, порт — любой свободный.
    fn open(&mut self, folder: &TempDir) {
        let settings = open_in(folder);
        self.desk.follow(&settings, &ClientSettings::default());
    }

    fn add(&self, name: &str, level: Level) -> (ConnectorId, Secret) {
        let profile = Profile::LocalProgram;
        let name = name.to_owned();
        let added = self.desk.carry_out(DoorAction::Add { name, profile });
        let Ok(DoorAnswer::Secret { connector, secret }) = added else {
            panic!("коннектор не заведён: {added:?}");
        };
        self.let_do(&connector, Access::usual(level));
        (connector, secret)
    }

    fn let_do(&self, connector: &ConnectorId, access: Access) {
        let connector = connector.clone();
        let grants = access.grants();
        let done = self
            .desk
            .carry_out(DoorAction::SetGrants { connector, grants });
        assert_eq!(done, Ok(DoorAnswer::Done));
    }

    fn local(&self) -> Local {
        let GateView::Open(path) = self.desk.view().local else {
            panic!("локальный канал закрыт");
        };
        Local::at(path)
    }

    fn web(&self) -> Web {
        let GateView::Open(address) = self.desk.view().web else {
            panic!("веб-канал закрыт");
        };
        let address = address.strip_prefix("ws://").unwrap().trim_end_matches('/');
        Web::at(address.parse().unwrap())
    }

    fn connect(&self, (connector, secret): &(ConnectorId, Secret)) -> Result<Client, Error> {
        Client::connect(self.local(), entrance(connector, secret), settings())
    }

    fn seen(&self, id: &ConnectorId) -> ConnectorView {
        let connectors = self.desk.view().connectors;
        let mut known = connectors.into_iter();
        known.find(|one| one.connector.id == *id).unwrap()
    }

    /// Что ядро разрешило бы тому, кто придёт от этого коннектора.
    fn rights_in_the_core(&self, id: &ConnectorId) -> Vec<Grant> {
        let session = self.host.session();
        let joined = session.connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name: ClientName::new("Probe").unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Guest(id.clone()),
            kind: ClientKind::Program,
            deliveries: Vec::new(),
        });
        let joined = joined.unwrap();
        session.disconnect(joined.link);
        joined.welcome.grants
    }

    fn owner_marks(&self) {
        let at = Time::try_from_secs_f64(1.0).unwrap();
        let session = self.host.session();
        let marker = EditorCommand::AddMarker { at };
        session.apply(self.owner, OpenPlace::MAIN, marker).unwrap();
    }
}

/// Приводит папки программы к названным — по одной, как это делает карточка.
fn refolder(program: &Program, id: &ConnectorId, wanted: &[String]) {
    let known = program.seen(id).connector.folders;
    let gone = known.iter().filter(|own| !wanted.contains(own));
    let gone = gone.map(|folder| DoorAction::RemoveFolder {
        connector: id.clone(),
        folder: folder.clone(),
    });
    let new = wanted.iter().filter(|own| !known.contains(own));
    let new = new.map(|folder| DoorAction::AddFolder {
        connector: id.clone(),
        folder: folder.clone(),
    });
    for action in gone.chain(new) {
        let done = program.desk.carry_out(action.clone());
        assert_eq!(done, Ok(DoorAnswer::Done), "{action:?}");
    }
}

fn settings_in(folder: &TempDir) -> PathBuf {
    folder.file("settings")
}

fn open_in(folder: &TempDir) -> DoorSettings {
    DoorSettings {
        local: true,
        web: true,
        web_port: 0,
        folder: Some(folder.file("run")),
        ..DoorSettings::default()
    }
}

fn entrance(connector: &ConnectorId, secret: &Secret) -> Entrance {
    Entrance::knock(connector.as_str(), secret.reveal()).unwrap()
}

/// Обрыв виден сразу: возвращаться самой программе здесь незачем.
fn settings() -> Settings {
    Settings {
        answer_within: PATIENCE,
        reconnect_for: Duration::ZERO,
        ..Settings::named("Helper").unwrap()
    }
}

fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    edit.command("marker.add", json!({ "at": at })).send()
}

fn wait(what: &str, ready: impl Fn() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Пока человек ничего не включил, снаружи не войти: ни сокета, ни порта нет.
#[test]
fn the_door_is_closed_until_the_person_opens_it() {
    let folder = TempDir::new("door-closed");
    let mut program = Program::over(&folder);
    let usual = DoorSettings::default();
    assert!(!usual.local && !usual.web);
    program.desk.follow(&usual, &ClientSettings::default());
    let view = program.desk.view();
    assert_eq!((view.local, view.web), (GateView::Off, GateView::Off));
    assert!(!folder.file("run").exists());

    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let client = program.connect(&helper).unwrap();
    let place = program.local();
    // Выключили — связь оборвалась, а войти больше некуда.
    program.desk.follow(&usual, &ClientSettings::default());
    assert!(client.situation().is_err());
    assert!(!place.path().exists());
    assert!(Client::connect(place, entrance(&helper.0, &helper.1), settings()).is_err());
}

/// Папку каналов редактор и библиотека чужих программ выбирают порознь, и выбор обязан совпасть: иначе открытого не найдут.
#[test]
fn programs_look_where_the_editor_puts_its_channel() {
    assert_eq!(super::gates::usual_folder(), Local::usual_folder());
}

/// Каждый канал включается отдельно, а новый адрес действует без перезапуска.
#[test]
fn channels_follow_the_settings_at_once() {
    let folder = TempDir::new("door-live");
    let mut program = Program::over(&folder);
    let clients = ClientSettings::default();
    let only_local = DoorSettings {
        web: false,
        ..open_in(&folder)
    };
    program.desk.follow(&only_local, &clients);
    let first = program.local();
    assert_eq!(program.desk.view().web, GateView::Off);
    let moved = DoorSettings {
        folder: Some(folder.file("elsewhere")),
        ..only_local
    };
    program.desk.follow(&moved, &clients);
    assert_ne!(program.local(), first);
    assert!(!first.path().exists(), "прежний сокет убран");
    // Канал, который не открылся, говорит почему, а соседнему не мешает.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let busy = DoorSettings {
        web: true,
        web_port: port,
        ..moved
    };
    program.desk.follow(&busy, &clients);
    let view = program.desk.view();
    assert!(matches!(view.web, GateView::Failed(_)), "{:?}", view.web);
    assert!(matches!(view.local, GateView::Open(_)));
}

/// Программа правит рядом с владельцем, а окно видит, кто это, когда вошёл и что сделал последним.
#[test]
fn the_window_sees_who_is_connected_and_what_they_did() {
    let folder = TempDir::new("door-view");
    let (woken, wakes) = mpsc::channel();
    let wake = OwnerIs::AtTheWindow(Arc::new(move || {
        let _ = woken.send(());
    }));
    let mut program = Program::with(&folder, wake);
    program.open(&folder);
    let editor = program.add("Caption helper", Level::Edit);
    let watcher = program.add("Watcher", Level::Watch);
    let client = program.connect(&editor).unwrap();
    wakes.recv_timeout(PATIENCE).unwrap();
    let seen = program.seen(&editor.0);
    assert_eq!(seen.connector.name, "Caption helper");
    assert_eq!(seen.access, Some(Access::usual(Level::Edit)));
    assert_eq!(seen.clients.len(), 1);
    assert_eq!(seen.clients[0].name.as_str(), "Helper");
    assert_eq!(seen.last_deed, None);
    assert!(program.seen(&watcher.0).clients.is_empty());

    let done = mark(&client, "1.5s").unwrap();
    let deed = || program.seen(&editor.0).last_deed.map(|deed| deed.what);
    wait("правка видна окну", || deed().is_some());
    let Some(What::Edited {
        revision, objects, ..
    }) = deed()
    else {
        panic!("последнее дело не правка: {:?}", deed());
    };
    assert_eq!((revision, objects), (done.revision, 1));
    client.undo(VariantId(1), done.revision).unwrap();
    wait("отмена видна окну", || {
        matches!(deed(), Some(What::SteppedBack { .. }))
    });
    // Правка самого владельца чужим делом не считается.
    program.owner_marks();
    client.situation().unwrap();
    assert!(matches!(deed(), Some(What::SteppedBack { .. })));

    // Отказ виден у того, кому отказали.
    let client = program.connect(&watcher).unwrap();
    let refused = mark(&client, "2s").unwrap_err();
    assert_eq!(refused.refusal().unwrap().code, RefusalCode::Forbidden);
    let refusals = &program.seen(&watcher.0).clients[0].refusals;
    assert!(!refusals.is_empty());
}

/// Программа пришла, поправила и ушла, пока сторож был занят. Работа всё равно её: человек видит, чья она, и может отменить.
#[test]
fn the_work_of_a_program_that_left_at_once_is_still_its_own() {
    let folder = TempDir::new("door-short-visit");
    let is_held = Arc::new(Mutex::new(()));
    let (waits, held) = mpsc::channel();
    let gate = Arc::clone(&is_held);
    let wake = OwnerIs::AtTheWindow(Arc::new(move || {
        // Проверка кончилась — рассказывать некому.
        let _ = waits.send(());
        drop(gate.lock());
    }));
    let mut program = Program::with(&folder, wake);
    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let other = program.add("Other", Level::Watch);
    // Пока замок у проверки, сторож стоит на первой же новости.
    let hold = is_held.lock().unwrap();
    while held.try_recv().is_ok() {}
    let _here = program.connect(&other).unwrap();
    held.recv_timeout(PATIENCE).unwrap();
    let client = program.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    let was = client.id();
    drop(client);
    wait("программа ушла", || {
        program.seen(&helper.0).clients.is_empty()
    });
    drop(hold);
    wait(
        "сторож узнал, чья это работа",
        || program.seen(&helper.0).last_deed.is_some(),
    );
    let seen = program.seen(&helper.0);
    assert_eq!(seen.people, [was]);
    assert!(seen.last_seen.is_some(), "а приходила она только что");
}

/// Отключили в окне — связь рвётся сразу; включили — права и секрет прежние.
#[test]
fn a_disconnected_program_is_cut_off_at_once_and_can_be_let_in_again() {
    let folder = TempDir::new("door-cut");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let client = program.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    let id = helper.0.clone();
    program
        .desk
        .carry_out(DoorAction::Disconnect(id.clone()))
        .unwrap();
    assert!(mark(&client, "2s").is_err());
    assert!(matches!(program.connect(&helper), Err(Error::Refused(_))));
    // Прав нет и в самом ядре: на прежние не опереться и тому, кто уже внутри.
    assert_eq!(program.rights_in_the_core(&id), []);
    let turned_away = program.desk.view().turned_away;
    assert!(!turned_away.is_empty());
    program
        .desk
        .carry_out(DoorAction::ForgetTurnedAway)
        .unwrap();
    assert!(program.desk.view().turned_away.is_empty());

    program
        .desk
        .carry_out(DoorAction::LetIn(id.clone()))
        .unwrap();
    let client = program.connect(&helper).unwrap();
    mark(&client, "3s").unwrap();
    // Один клиент ушёл не по своей воле, а его коннектор остался.
    program
        .desk
        .carry_out(DoorAction::Expel(client.id()))
        .unwrap();
    assert!(client.situation().is_err());
    let client = program.connect(&helper).unwrap();

    // Новый секрет: по прежнему связь кончилась и больше не войти.
    let replaced = program
        .desk
        .carry_out(DoorAction::ReplaceSecret(id.clone()));
    let Ok(DoorAnswer::Secret { secret, .. }) = replaced else {
        panic!("нового секрета нет: {replaced:?}");
    };
    wait(
        "связь по старому секрету закончилась",
        || client.situation().is_err(),
    );
    assert!(program.connect(&helper).is_err());
    let client = program.connect(&(id.clone(), secret)).unwrap();
    program.desk.carry_out(DoorAction::Remove(id)).unwrap();
    assert!(client.situation().is_err());
    assert!(program.desk.view().connectors.is_empty());
}

/// Права меняют на ходу: следующая же просьба живёт по новым.
#[test]
fn new_rights_work_without_reconnecting() {
    let folder = TempDir::new("door-rights");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let client = program.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    program.let_do(&helper.0, Access::usual(Level::Watch));
    let refused = mark(&client, "2s").unwrap_err();
    assert_eq!(
        refused.refusal().unwrap().missing_right,
        Some(Right::EditDirectly)
    );
    // Срок прошёл — прав нет, хотя выдача на месте.
    let expired = Access {
        until: Some(1),
        ..Access::usual(Level::Edit)
    };
    program.let_do(&helper.0, expired.clone());
    assert!(mark(&client, "2s").is_err());
    assert_eq!(program.seen(&helper.0).access, Some(expired));
}

/// Второй запущенный редактор держит тот же список: отключили в одном — кончилось и в другом.
#[test]
fn a_program_disconnected_in_one_editor_is_disconnected_in_all() {
    let folder = TempDir::new("door-two");
    let mut first = Program::over(&folder);
    let helper = first.add("Helper", Level::Edit);
    let mut second = Program::over(&folder);
    first.open(&folder);
    // Имя сокета берётся от процесса, а он здесь один на двоих.
    let elsewhere = DoorSettings {
        folder: Some(folder.file("second")),
        ..open_in(&folder)
    };
    second.desk.follow(&elsewhere, &ClientSettings::default());
    let client = second.connect(&helper).unwrap();
    // Заведённый в одном окне доходит до второго, и своя правка второго его не теряет.
    let late = first.add("Late", Level::Watch);
    second.add("Own", Level::Watch);
    second.connect(&late).unwrap();
    first
        .desk
        .carry_out(DoorAction::Disconnect(helper.0.clone()))
        .unwrap();
    wait(
        "второй редактор узнал об отключении",
        || client.situation().is_err(),
    );
    assert!(second.connect(&helper).is_err());
    first
        .desk
        .carry_out(DoorAction::Rename {
            connector: late.0,
            name: "Renamed".to_owned(),
        })
        .unwrap();
    assert_eq!(
        first.desk.view().connectors.len(),
        3,
        "чужое добавление цело"
    );
}

/// Коннектор завели или сменили ему секрет в другой программе, и он стучится тут же: открытое окно без кадров списка ещё не
/// перечитывало, но и отказать по старому не вправе.
#[test]
fn a_connector_added_elsewhere_is_let_in_at_once() {
    let folder = TempDir::new("door-fresh");
    let mut window = Program::over(&folder);
    window.open(&folder);
    let elsewhere = Program::over(&folder);
    // Много раз подряд: случайно успеть за очередным взглядом на список так не выйдет.
    for number in 0..5 {
        let own = elsewhere.add(&format!("Helper {number}"), Level::Edit);
        let client = window.connect(&own).unwrap();
        mark(&client, &format!("{number}.3s")).unwrap();
        let renewed = DoorAction::ReplaceSecret(own.0.clone());
        let Ok(DoorAnswer::Secret { connector, secret }) = elsewhere.desk.carry_out(renewed) else {
            panic!("секрет не сменился");
        };
        window.connect(&(connector, secret)).unwrap();
        assert!(window.connect(&own).is_err(), "прежний секрет ещё годится");
    }
}

/// Права сменили или отключили программу в другом редакторе, а здесь сторож списка ещё не смотрел: вошедший и тут получает уже
/// новое. Иначе он успевал бы войти с прежними правами, а отключённый — вовсе войти.
#[test]
fn a_newcomer_never_gets_the_former_rights() {
    let folder = TempDir::new("door-former");
    // Сторож двери встаёт, пока проверка держит этот замок: так окно заведомо не перечитывало список.
    let stall = Arc::new(Mutex::new(()));
    let (said, stalled) = mpsc::channel();
    let held = Arc::clone(&stall);
    let wake = move || {
        if held.try_lock().is_err() {
            let _ = said.send(());
            drop(held.lock());
        }
    };
    let mut window = Program::with(&folder, OwnerIs::AtTheWindow(Arc::new(wake)));
    window.open(&folder);
    let elsewhere = Program::over(&folder);
    let helper = elsewhere.add("Helper", Level::Watch);
    window.connect(&helper).unwrap();
    let stopped = stall.lock().unwrap();
    // Любая перемена в списке ведёт сторожа будить окно, а там он и встаёт.
    elsewhere.add("Bystander", Level::Watch);
    stalled
        .recv_timeout(PATIENCE)
        .expect("сторож не заметил перемену");

    elsewhere.let_do(&helper.0, Access::usual(Level::Edit));
    let client = window.connect(&helper).unwrap();
    mark(&client, "1s").expect("права остались прежними");

    let off = DoorAction::Disconnect(helper.0.clone());
    elsewhere.desk.carry_out(off).unwrap();
    assert!(window.connect(&helper).is_err(), "отключённый вошёл");
    drop(stopped);
}

/// В файле лежит отпечаток, а не секрет; прочитать файл может только владелец.
#[test]
fn the_secret_is_shown_once_and_never_kept() {
    let folder = TempDir::new("door-secret");
    let program = Program::over(&folder);
    let (_, secret) = program.add("Helper", Level::Edit);
    let path = settings_in(&folder).join(connectors::FILE_NAME);
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(!kept.contains(secret.reveal()), "секрет лежит в файле");
    let shown = format!("{:?} {:?}", program.desk.view(), secret);
    assert!(!shown.contains(secret.reveal()), "секрет виден в Debug");
    // Отпечаток в файле обязан быть, а показывать его тоже незачем.
    let print = SecretPrint::of(&secret).to_string();
    assert!(kept.contains(&print));
    assert!(!shown.contains(&print), "отпечаток виден в Debug");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        // Кто-то открыл файл другим для чтения — программа закрывает его обратно.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(Program::over(&folder).desk.view().problem, None);
        assert_eq!(mode(&path), 0o600);
    }
    // После замены файлов-черновиков рядом не остаётся: только сам список и пустой замок.
    let left = std::fs::read_dir(settings_in(&folder)).unwrap();
    let mut left: Vec<_> = left.map(|file| file.unwrap().file_name()).collect();
    left.sort();
    assert_eq!(left, ["connectors.json", "connectors.lock"]);
}

/// Файл испорчен или его могли поменять другие: никого не пускают, и поверх него не пишут.
#[test]
fn an_unreadable_list_lets_nobody_in_and_is_not_overwritten() {
    let folder = TempDir::new("door-broken");
    let path = settings_in(&folder).join(connectors::FILE_NAME);
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Edit);
    let good = std::fs::read(&path).unwrap();
    let client = program.connect(&helper).unwrap();
    std::fs::write(&path, "{ \"version\": 1, ").unwrap();
    wait(
        "по испорченному списку не пускают",
        || client.situation().is_err(),
    );
    assert!(program.connect(&helper).is_err());
    let view = program.desk.view();
    assert!(view.problem.is_some() && view.connectors.is_empty());
    let name = "New".to_owned();
    let profile = Profile::CodingAgent;
    let refused = program.desk.carry_out(DoorAction::Add { name, profile });
    assert!(matches!(
        refused,
        Err(DoorError::Connectors(ConnectorsError::Unreadable { .. }))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"{ \"version\": 1, ");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Написать права мог любой: верить им нельзя.
        std::fs::write(&path, &good).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(Program::over(&folder).desk.view().problem.is_some());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    // Файл вернули — список снова действует.
    std::fs::write(&path, &good).unwrap();
    wait("список прочитан снова", || {
        program.desk.view().problem.is_none()
    });
    program.connect(&helper).unwrap();
}

/// Окна нет, и согласия спросить не у кого: ответ — нет, и сразу, а не когда выйдет срок вопроса.
#[test]
fn without_a_window_the_owner_answers_no_at_once() {
    let folder = TempDir::new("door-away");
    let mut program = Program::with(&folder, OwnerIs::Away);
    program.open(&folder);
    let helper = program.add("Helper", Level::Suggest);
    let client = program.connect(&helper).unwrap();
    let refused = mark(&client, "1s").unwrap_err();
    assert_eq!(refused.reason(), Some(reasons::OWNER_SAID_NO));
}

/// С окном решает человек: просьба ждёт его ответа и применяется после «да».
#[test]
fn a_suggestion_waits_for_the_person() {
    let folder = TempDir::new("door-ask");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Suggest);
    let client = program.connect(&helper).unwrap();
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| mark(&client, "1s"));
        wait("вопрос дошёл до окна", || {
            !program.desk.view().questions.is_empty()
        });
        let question = program.desk.view().questions[0].id;
        let answer = Answer::Once;
        program
            .desk
            .carry_out(DoorAction::Answer { question, answer })
            .unwrap();
        asking.join().unwrap().unwrap();
    });
}

/// Страницу браузера пускают только с её адреса, и записан он так, как его назовёт браузер.
#[test]
fn pages_are_kept_as_a_browser_names_them() {
    let folder = TempDir::new("door-pages");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let (id, secret) = program.add("Page", Level::Watch);
    let set = |pages: &[&str]| {
        program.desk.carry_out(DoorAction::SetPages {
            connector: id.clone(),
            pages: pages.iter().map(|page| (*page).to_owned()).collect(),
        })
    };
    let wrong = set(&["https://example.com/app?key=1"]);
    assert!(matches!(
        wrong,
        Err(DoorError::Connectors(ConnectorsError::NotAPage(_)))
    ));
    set(&["http://localhost:5173/", " https://example.com "]).unwrap();
    let pages = program.seen(&id).connector.pages;
    assert_eq!(pages, ["http://localhost:5173", "https://example.com"]);
    // Программа без страницы входит по тому же коннектору.
    let client = Client::connect(program.web(), entrance(&id, &secret), settings()).unwrap();
    let here: Vec<ClientView> = program.seen(&id).clients;
    assert_eq!((here[0].id, here[0].way), (client.id(), channel::Way::Web));
}

/// Когда программа подключалась, помнят и после перезапуска.
#[test]
fn the_last_visit_survives_a_restart() {
    let folder = TempDir::new("door-seen");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Watch);
    assert_eq!(program.seen(&helper.0).last_seen, None);
    let _client = program.connect(&helper).unwrap();
    wait("посещение замечено", || {
        program.seen(&helper.0).last_seen.is_some()
    });
    let seen = program.seen(&helper.0).last_seen;
    drop(program);
    assert_eq!(Program::over(&folder).seen(&helper.0).last_seen, seen);
}

#[test]
fn a_level_is_recognized_by_its_grants() {
    use SettingsAccess::{Change, Closed, See};
    let settings = [Closed, See, Change].into_iter().cycle();
    let every = Level::ALL.into_iter().flat_map(|level| [level; 3]);
    for (level, settings) in every.zip(settings) {
        let access = Access {
            until: Some(2_000_000_000),
            folders: vec!["/tmp/films".to_owned()],
            export: Decision::Ask,
            settings,
            // Каждое из этих прав узнают и само по себе.
            shelves: if settings.sees() {
                Allowed::Yes
            } else {
                Allowed::No
            },
            own_effects: if settings.changes() {
                Allowed::Yes
            } else {
                Allowed::No
            },
            models: if settings == See {
                Allowed::Yes
            } else {
                Allowed::No
            },
            ..Access::usual(level)
        };
        let expected = if level == Level::NoAccess {
            Access::usual(level)
        } else {
            access.clone()
        };
        assert_eq!(Access::read(&access.grants()), Some(expected));
        assert!(!level.title().is_empty() && !level.hint().is_empty());
        // Без папок права на файлы не дают вовсе: пустой список значил бы «где угодно».
        let grants = Access::usual(level).grants();
        let about_files =
            |grant: &&Grant| matches!(grant.right, Right::ReadFiles | Right::WriteFiles);
        assert_eq!(grants.iter().find(about_files), None);
    }
    let mut own = Access::usual(Level::Edit).grants();
    own.pop();
    own.remove(0);
    assert_eq!(Access::read(&own), None);
}

/// Право на одну ветку записывают вместе с проектом, из которого она. Следующий запуск открыл другой — права там нет, а запись цела. Прежние
/// записи проекта не называли: их читают, но веток они не открывают.
#[test]
fn a_right_to_a_branch_is_written_with_its_project() {
    let folder = TempDir::new("door-branch");
    let first = Program::over(&folder);
    let (connector, _secret) = first.add("Helper", Level::NoAccess);
    let grant = |right, variants| Grant {
        right,
        decision: Decision::Allow,
        scope: protocol::Scope {
            variants,
            ..protocol::Scope::default()
        },
    };
    let grants = vec![
        grant(Right::ReadContent, vec![VariantId(2)]),
        grant(Right::ReadProject, Vec::new()),
    ];
    let set = DoorAction::SetGrants {
        connector: connector.clone(),
        grants: grants.clone(),
    };
    assert_eq!(first.desk.carry_out(set), Ok(DoorAnswer::Done));
    let written = first.seen(&connector).connector.grants;
    assert!(written[0].scope.project.is_some());
    assert_eq!(written[1], grants[1]);
    assert_eq!(first.rights_in_the_core(&connector), written);
    drop(first);
    let second = Program::over(&folder);
    assert_eq!(second.seen(&connector).connector.grants, written);
    assert_eq!(second.rights_in_the_core(&connector), written[1..]);
    drop(second);
    // Такой файл записала прежняя программа.
    let path = settings_in(&folder).join(connectors::FILE_NAME);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let scope = &mut file["connectors"][0]["grants"][0]["scope"];
    assert!(scope.as_object_mut().unwrap().remove("project").is_some());
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    let third = Program::over(&folder);
    assert_eq!(third.seen(&connector).connector.grants, grants);
    assert_eq!(third.rights_in_the_core(&connector), grants[1..]);
}

/// Не проверенное на деле так и названо.
#[test]
fn untested_kinds_of_programs_say_so() {
    for profile in Profile::ALL {
        let note = profile.proven().note();
        assert_eq!(note.is_none(), profile == Profile::LocalProgram);
        assert_eq!(profile.proven() == Proven::Tested, note.is_none());
        // Ни одному виду программ полных прав сразу не дают.
        assert!(profile.usual_level() < Level::Edit);
        assert!(!profile.title().is_empty() && !profile.hint().is_empty());
    }
}

/// Нелепое число из файла прижато к краю, а чужой ключ — отказ прочитать.
#[test]
fn silly_door_settings_are_clamped() {
    let text = "connections = 0\nstrangers = 4000000000\ngreeting_seconds = 0\nstalled_seconds = 4000000000";
    let silly: DoorSettings = toml::from_str(text).unwrap();
    let limits = silly.limits(&ClientSettings::default());
    assert_eq!((limits.connections, limits.strangers), (1, 256));
    assert_eq!(limits.greet_within, Duration::from_secs(1));
    assert_eq!(limits.stalled_after, Duration::from_secs(3_600));
    assert_ne!(silly, DoorSettings::default());
    assert!(toml::from_str::<DoorSettings>("adress = 1").is_err());
    let address: DoorSettings = toml::from_str("web_address = \"::1\"").unwrap();
    assert_eq!(address.web_address, WebAddress::V6);
    assert!(toml::from_str::<DoorSettings>("web_address = \"0.0.0.0\"").is_err());
}

/// Обычные значения в описании для чужих разработчиков — те, с которыми программа живёт.
#[test]
fn the_guide_shows_the_usual_settings() {
    #[derive(serde::Deserialize)]
    struct Shown {
        door: DoorSettings,
    }
    let guide = include_str!("../../../docs/core/clients.md");
    let block = guide.split("```toml\n").nth(1).unwrap();
    let block = block.split("```").next().unwrap();
    let shown: Shown = toml::from_str(block).unwrap();
    assert_eq!(shown.door, DoorSettings::default());
    let written = toml::to_string(&DoorSettings::default()).unwrap();
    for name in written.lines().filter_map(|line| line.split(" = ").next()) {
        assert!(block.contains(name), "в описании нет {name}");
    }
}

/// Событие о новых правах и клиентах чужому не рассказывают: видит их только сторож владельца.
#[test]
fn the_door_keeper_is_the_owner_and_not_a_guest() {
    let folder = TempDir::new("door-keeper");
    let mut program = Program::over(&folder);
    program.open(&folder);
    let helper = program.add("Helper", Level::Watch);
    let client = program.connect(&helper).unwrap();
    let topics = [protocol::Topic::Document, protocol::Topic::Clients];
    let heard = client.subscribe(&topics).unwrap();
    assert_eq!(heard.closed.len(), 1, "{:?}", heard.closed);
    program.owner_marks();
    let news = client.next_news(PATIENCE).unwrap();
    let Some(client::News::Event(event)) = news else {
        panic!("ждали события: {news:?}");
    };
    assert!(matches!(event.body, EventBody::Edited { .. }));
}
