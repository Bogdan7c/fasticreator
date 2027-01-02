//! Отнятое действует сразу, и ядро получает новое, какой бы ни была причина перемены.
use super::*;
use crate::session::door::RightChoice;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::TcpStream,
    path::Path,
};

/// Впускает ли веб-канал страницу с этого адреса: рукопожатие руками, как его начинает браузер.
fn lets_page(program: &Program, page: &str) -> bool {
    let GateView::Open(address) = program.desk.view().web else {
        panic!("веб-канал закрыт");
    };
    let at = address.trim_start_matches("ws://").trim_end_matches('/');
    let mut socket = TcpStream::connect(at).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {at}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {page}\r\n\r\n"
    );
    socket.write_all(request.as_bytes()).unwrap();
    let mut first = String::new();
    BufReader::new(socket).read_line(&mut first).unwrap();
    first.starts_with("HTTP/1.1 101")
}

/// Адрес убрали, а записать не вышло: страницу с него не пускают всё равно, соседнюю — пускают.
#[cfg(unix)]
#[test]
fn a_removed_page_is_refused_though_the_file_is_not_written() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("door-page-at-once");
    let mut program = Program::over(&folder);
    let (id, _) = program.add("Page", Level::Edit);
    program.open(&folder);
    let pages = ["http://one.example", "http://two.example"];
    for page in pages {
        let (connector, page) = (id.clone(), page.to_owned());
        let added = program
            .desk
            .carry_out(DoorAction::AddPage { connector, page });
        assert_eq!(added, Ok(DoorAnswer::Done));
    }
    wait("страницу пускают", || {
        lets_page(&program, pages[0])
    });
    let settings = settings_in(&folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&settings, permissions).unwrap();
    };
    mode(0o500);
    let removed = program.desk.carry_out(DoorAction::RemovePage {
        connector: id.clone(),
        page: pages[0].to_owned(),
    });
    mode(0o700);
    assert!(removed.is_err(), "{removed:?}");
    assert!(!lets_page(&program, pages[0]), "убранный адрес ещё пускают");
    assert!(
        lets_page(&program, pages[1]),
        "соседний адрес перестали пускать"
    );
}

/// Принимает ли ядро от программы файл по этому пути.
fn takes_file(client: &Client, path: &Path) -> bool {
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    edit.command("media.add", json!({ "file": file }))
        .send()
        .is_ok()
}

/// Под незаписанным сужением папка стала вести в другое место: ядро обязано это узнать, хотя запись о программе прежняя.
#[cfg(unix)]
#[test]
fn new_real_paths_reach_the_core_under_an_unwritten_narrowing() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let folder = TempDir::new("door-new-paths");
    let [one, two, link] = ["one", "two", "link"].map(|name| folder.file(name));
    for real in [&one, &two] {
        std::fs::create_dir(real).unwrap();
        std::fs::write(real.join("a.mp4"), "x").unwrap();
    }
    symlink(&one, &link).unwrap();
    let mut program = Program::over(&folder);
    program.open(&folder);
    let [held, other] = ["Held", "Other"].map(|name| {
        let added = program.add(name, Level::Edit);
        let access = Access {
            folders: vec![link.display().to_string()],
            ..Access::usual(Level::Edit)
        };
        program.let_do(&added.0, access);
        added
    });
    let client = program.connect(&held).unwrap();
    let file = link.join("a.mp4");
    wait("права по папке", || takes_file(&client, &file));
    let settings = settings_in(&folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&settings, permissions).unwrap();
    };
    mode(0o500);
    let narrowing = program.desk.carry_out(DoorAction::SetRight {
        connector: held.0.clone(),
        right: Right::Export,
        choice: RightChoice::Deny,
    });
    mode(0o700);
    assert!(narrowing.is_err(), "{narrowing:?}");
    std::fs::remove_file(&link).unwrap();
    symlink(&two, &link).unwrap();
    // Перемена у соседней программы с той же папкой: диск о ней спрашивают заново.
    let (connector, until) = (other.0, Some(u64::from(u32::MAX)));
    let done = program
        .desk
        .carry_out(DoorAction::SetUntil { connector, until });
    assert_eq!(done, Ok(DoorAnswer::Done));
    wait("ядро узнало новый путь", || {
        takes_file(&client, &file)
    });
}

/// «Нет», которое не записалось, переживает надетую роль, как пережило бы записанное. Повторное «да» снимает его.
#[cfg(unix)]
#[test]
fn an_unwritten_no_survives_a_role_put_on_and_is_lifted_by_yes() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("door-no-under-role");
    let program = Program::over(&folder);
    let (model, _) = program.add("Model", Level::Edit);
    let (helper, _) = program.add("Helper", Level::Edit);
    let done = |action: DoorAction| {
        let answer = program.desk.carry_out(action.clone());
        assert_eq!(answer, Ok(DoorAnswer::Done), "{action:?}");
    };
    let name = "Editor".to_owned();
    done(DoorAction::MakeRole { name, from: model });
    let role = program.desk.view().roles[0].role.id.clone();
    let choose = |right, choice| DoorAction::SetRight {
        connector: helper.clone(),
        right,
        choice,
    };
    let exports = || {
        let rights = program.rights_in_the_core(&helper);
        let mut exports = rights.iter().filter(|own| own.right == Right::Export);
        exports.any(|own| own.decision != Decision::Deny)
    };
    let settings = settings_in(&folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&settings, permissions).unwrap();
    };
    mode(0o500);
    let refused = program
        .desk
        .carry_out(choose(Right::Export, RightChoice::Deny));
    mode(0o700);
    assert!(refused.is_err(), "{refused:?}");
    let (connector, role) = (helper.clone(), Some(role));
    done(DoorAction::Wear { connector, role });
    assert!(!exports(), "роль вернула отнятое");
    done(choose(Right::Export, RightChoice::Allow));
    assert!(exports(), "повторное «да» не сработало");
}

/// Адрес, набранный иначе, — тот же адрес: добавленный снова, он снимает незаписанное «убрать».
#[cfg(unix)]
#[test]
fn a_page_typed_another_way_is_the_same_page_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("door-page-retyped");
    let program = Program::over(&folder);
    let (id, _) = program.add("Page", Level::Edit);
    let add = |page: &str| {
        let (connector, page) = (id.clone(), page.to_owned());
        let added = program
            .desk
            .carry_out(DoorAction::AddPage { connector, page });
        assert_eq!(added, Ok(DoorAnswer::Done));
    };
    add("http://one.example");
    let settings = settings_in(&folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&settings, permissions).unwrap();
    };
    mode(0o500);
    let removed = program.desk.carry_out(DoorAction::RemovePage {
        connector: id.clone(),
        page: "http://one.example".to_owned(),
    });
    mode(0o700);
    assert!(removed.is_err(), "{removed:?}");
    add("  http://one.example/ ");
    let held = program.seen(&id).held;
    assert!(held.is_empty(), "добавили снова, а держат: {held:?}");
}

/// Снятая роль своих строк не трогает: незаписанное «спрашивать» она переживает, как и удалённая.
#[cfg(unix)]
#[test]
fn an_unwritten_narrowing_survives_a_role_taken_off() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("door-take-off");
    let program = Program::over(&folder);
    let (model, _) = program.add("Model", Level::Edit);
    let (helper, _) = program.add("Helper", Level::Edit);
    let done = |action: DoorAction| {
        let answer = program.desk.carry_out(action.clone());
        assert_eq!(answer, Ok(DoorAnswer::Done), "{action:?}");
    };
    let name = "Editor".to_owned();
    done(DoorAction::MakeRole { name, from: model });
    let role = Some(program.desk.view().roles[0].role.id.clone());
    let connector = helper.clone();
    done(DoorAction::Wear { connector, role });
    let choose = |choice| DoorAction::SetRight {
        connector: helper.clone(),
        right: Right::Export,
        choice,
    };
    done(choose(RightChoice::Allow));
    let settings = settings_in(&folder);
    let mode = |mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&settings, permissions).unwrap();
    };
    mode(0o500);
    let refused = program.desk.carry_out(choose(RightChoice::Ask));
    mode(0o700);
    assert!(refused.is_err(), "{refused:?}");
    let exports = || {
        let rights = program.rights_in_the_core(&helper);
        let export = rights.iter().find(|own| own.right == Right::Export);
        export.map(|own| own.decision)
    };
    // Та же роль ещё раз своих строк не переписывает, значит и незаписанного о них не снимает.
    let (connector, role) = (helper.clone(), program.seen(&helper).connector.role);
    done(DoorAction::Wear { connector, role });
    assert_eq!(exports(), Some(Decision::Ask), "та же роль вернула отнятое");
    let connector = helper.clone();
    done(DoorAction::Wear {
        connector,
        role: None,
    });
    assert_eq!(
        exports(),
        Some(Decision::Ask),
        "снятая роль вернула отнятое"
    );
}
