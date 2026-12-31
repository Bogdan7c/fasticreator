//! Права руками на странице Connections: первый уровень остаётся простым, всё остальное — под раскрытием, и каждый щелчок
//! доходит до ядра.
use super::{settings::title_only, *};
use crate::{
    engine::ports::exports::Finished,
    session::door::{ConnectorView, EngineeringLine, RightChoice, Source},
    workspace::SettingsHome,
};
use protocol::ClientRule;

const ALL_RIGHTS: &str = words::ALL_RIGHTS;

/// Страница с раскрытой карточкой программы и подключённой программой.
fn with_helper() -> (Bench, Client, ConnectorId) {
    let mut bench = Bench::new();
    let (client, connector) = bench.helper_with([]);
    open_page(&mut bench.window);
    press(&mut bench.window, "Change…");
    (bench, client, connector)
}

fn view(window: &mut Window) -> ConnectorView {
    window.app().door_view().connectors[0].clone()
}

/// Прокручивает страницу к названной подписи и отдаёт высоту её строки. Прокрутка плавная: дожидаются, пока строка встанет.
fn line_of(window: &mut Window, row: &str) -> f32 {
    let mut before = f32::INFINITY;
    for _ in 0..20 {
        window.harness.get_by_label(row).scroll_to_me();
        window.settle();
        let now = window.harness.get_by_label(row).rect().center().y;
        if (now - before).abs() < 0.5 {
            return now;
        }
        before = now;
    }
    panic!("строка «{row}» так и не встала");
}

/// Кнопка с этой подписью в строке, где названо `row`: у всех прав переключатели подписаны одинаково.
fn press_in_row(window: &mut Window, row: &str, button: &str) {
    let line = line_of(window, row);
    let place = window
        .harness
        .get_all_by_label(button)
        .map(|node| node.rect().center())
        .find(|place| (place.y - line).abs() < 12.0)
        .unwrap_or_else(|| panic!("в строке «{row}» нет кнопки «{button}»"));
    window.click_at(place, egui::PointerButton::Primary, egui::Modifiers::NONE);
    window.settle();
}

fn is_shown(window: &Window, label: &str) -> bool {
    window.harness.query_by_label(label).is_some()
}

fn type_in(window: &mut Window, field: &str, text: &str) {
    press(window, field);
    window.harness.get_by_label(field).type_text(text);
    window.settle();
}

fn missing(client: &Client, at: &str) -> Option<Right> {
    let refused = mark(client, at).unwrap_err();
    refused.refusal().expect("отказало ядро").missing_right
}

/// Пока не раскрыли, на карточке только ступени; раскрыли — все права группами, и выбранное действует на следующей просьбе.
#[test]
fn every_right_is_behind_one_click_and_works_at_once() {
    let (mut bench, client, _) = with_helper();
    let window = &mut bench.window;
    for (group, _) in words::GROUPS {
        assert!(!is_shown(window, group), "{group} на первом уровне");
    }
    press(window, ALL_RIGHTS);
    for (group, rights) in words::GROUPS {
        assert!(is_shown(window, group), "нет группы {group}");
        for right in rights {
            assert!(
                is_shown(window, words::title(*right)),
                "нет строки {right:?}"
            );
        }
    }
    mark(&client, "1s").unwrap();
    press_in_row(window, words::title(Right::EditDirectly), "No");
    assert_eq!(missing(&client, "2s"), Some(Right::EditDirectly));
    assert!(is_shown(window, "Denied by you"));
    press_in_row(window, words::title(Right::EditDirectly), "Yes");
    mark(&client, "3s").unwrap();
    press_in_row(window, words::title(Right::Engineering), "Yes");
    let access = view(window).access.unwrap();
    assert_eq!((access.level, access.extra.len()), (Level::Edit, 1));
    // Ступень выбрали заново — выданное сверх неё другая не держит.
    press(window, "Watch");
    assert_eq!(missing(&client, "4s"), Some(Right::EditDirectly));
    assert_eq!(view(window).access.unwrap().extra, []);
}

/// Роль заводят из того, что программе уже можно; первый уровень называет её, а правка роли действует на программу сразу.
#[test]
fn a_role_is_made_and_changed_on_the_page() {
    let (mut bench, client, _) = with_helper();
    let window = &mut bench.window;
    assert!(!is_shown(window, "Roles"));
    press(window, ALL_RIGHTS);
    type_in(window, "Name of the new role", "Colorist");
    press(window, words::MAKE_ROLE);
    assert_eq!(view(window).role.as_deref(), Some("Colorist"));
    press(window, words::HIDE_RIGHTS);
    assert!(is_shown(window, "What role “Colorist” allows"));
    assert!(is_shown(window, words::TAKE_OFF_ROLE));
    mark(&client, "1s").unwrap();

    press(window, "Change role…");
    press_in_row(window, words::title(Right::EditDirectly), "No");
    assert_eq!(missing(&client, "2s"), Some(Right::EditDirectly));
    let standing = view(window).standing;
    let own = standing.iter().find(|own| own.right == Right::EditDirectly);
    assert_eq!(own.unwrap().source, Source::Role("Colorist".to_owned()));
    press(window, words::DELETE_ROLE);
    assert!(window.app().door_view().roles.is_empty());
}

/// Одно подключение урезают из его карточки: следующая его просьба отклонена, и окно говорит, что новые получат то же.
#[test]
fn one_connection_is_limited_on_the_page() {
    let (mut bench, client, _) = with_helper();
    let window = &mut bench.window;
    press(window, "Limit…");
    let line = line_of(window, words::title(Right::EditDirectly));
    let list = window
        .harness
        .get_all_by_value(words::rule(ClientRule::AsConnector))
        .map(|node| node.rect().center())
        .find(|place| (place.y - line).abs() < 12.0)
        .expect("у строки есть список");
    window.click_at(list, egui::PointerButton::Primary, egui::Modifiers::NONE);
    window.settle();
    press(window, words::rule(ClientRule::Deny));
    assert_eq!(missing(&client, "1s"), Some(Right::EditDirectly));
    assert!(is_shown(window, words::NEWCOMERS_LIMITED));
    press(window, words::LIFT_NEWCOMERS);
    assert!(!is_shown(window, words::NEWCOMERS_LIMITED));
}

/// Коннектору из прежней версии одна строка с двумя кнопками; после любого решения её нет.
#[test]
fn the_former_program_is_asked_once_about_engineering() {
    for (button, level) in [("Allow it", 1), ("Keep as is", 0)] {
        let folder = TempDir::new("door-former-window");
        let file = folder.file("workspace.toml");
        std::fs::write(&file, "version = 2\n").unwrap();
        // Сперва коннектор заводит нынешнее окно, потом файл переписывают как было до ролей.
        {
            let mut window = Window::with_settings(SettingsHome::at(file.clone()));
            let access = Access {
                settings: crate::session::door::SettingsAccess::Change,
                ..Access::usual(Level::Edit)
            };
            let mut bench = Bench::around(window);
            bench.connector("Tuner", access.grants());
            window = bench.window;
            drop(window);
        }
        let connectors = folder.file("connectors.json");
        let written = std::fs::read_to_string(&connectors).unwrap();
        let former = written.replace("\"version\": 2", "\"version\": 1");
        assert_ne!(written, former);
        std::fs::write(&connectors, former).unwrap();

        let mut window = Window::with_settings(SettingsHome::at(file));
        open_page(&mut window);
        assert!(is_shown(&window, words::ENGINEERING_NOW));
        press(&mut window, button);
        assert!(!is_shown(&window, words::ENGINEERING_NOW));
        let tuner = view(&mut window);
        assert_eq!(tuner.connector.engineering, EngineeringLine::Settled);
        let engineers = tuner
            .connector
            .grants
            .iter()
            .filter(|grant| grant.right == Right::Engineering);
        assert_eq!(engineers.count(), level, "{button}");
    }
}

/// Оба уровня окна картинками: смотрит человек.
#[test]
#[ignore = "пишет картинки в FASTICREATOR_GALLERY"]
fn rights_gallery() {
    let folder = std::env::var("FASTICREATOR_GALLERY").expect("папка для картинок");
    let folder = PathBuf::from(folder);
    let (mut bench, client, connector) = with_helper();
    let shot = |window: &mut Window, name: &str| {
        window.settle();
        let picture = window.harness.render().expect("кадр нарисован");
        picture.save(folder.join(format!("{name}.png"))).unwrap();
    };
    shot(&mut bench.window, "rights-card");
    line_of(&mut bench.window, ALL_RIGHTS);
    shot(&mut bench.window, "rights-first-level");
    press(&mut bench.window, "Limit…");
    shot(&mut bench.window, "rights-one-connection");
    press(&mut bench.window, "Done limiting");
    press(&mut bench.window, ALL_RIGHTS);
    for (row, name) in [
        (words::title(Right::ReadFrames), "rights-all-sees"),
        (words::title(Right::SaveProject), "rights-all-changes"),
        (words::title(Right::Network), "rights-all-outside"),
    ] {
        line_of(&mut bench.window, row);
        shot(&mut bench.window, name);
    }
    type_in(&mut bench.window, "Name of the new role", "Colorist");
    press(&mut bench.window, words::MAKE_ROLE);
    line_of(&mut bench.window, words::title(Right::ReadFrames));
    shot(&mut bench.window, "rights-by-role");
    press(&mut bench.window, words::HIDE_RIGHTS);
    press(&mut bench.window, "Change role…");
    line_of(&mut bench.window, words::title(Right::Merge));
    shot(&mut bench.window, "rights-role");
    press(&mut bench.window, "Close role");
    // Запрещено программе, но разрешено этому подключению: видно отдельной строкой.
    let deny = DoorAction::SetRight {
        connector,
        right: Right::Network,
        choice: RightChoice::Deny,
    };
    let allow = DoorAction::SetClientRule {
        client: client.id(),
        right: Right::Network,
        rule: ClientRule::AllowWhileHere,
    };
    for action in [deny, allow] {
        bench.window.app().door.carry_out(action).unwrap();
    }
    bench.window.settle();
    line_of(&mut bench.window, "Connected now");
    shot(&mut bench.window, "rights-until-it-disconnects");
}

/// Роль урезали, пока по ней писали видео: экспорт останавливается той же дорогой, что по «Стоп», и недописанное убирает
/// он сам.
#[test]
fn a_narrowed_role_stops_the_export_it_started() {
    let mut bench = Bench::new();
    let (helper, connector) = bench.helper_with([]);
    let access = Access {
        folders: vec![bench.folder.path().display().to_string()],
        export: Decision::Allow,
        ..Access::usual(Level::Edit)
    };
    let grants = access.grants();
    let app = bench.window.app();
    for action in [
        DoorAction::SetGrants {
            connector: connector.clone(),
            grants,
        },
        DoorAction::MakeRole {
            name: "Renderer".to_owned(),
            from: connector,
        },
    ] {
        app.door.carry_out(action).unwrap();
    }
    app.replace_document(title_only(), crate::editor::DocumentOrigin::New);
    app.card = Some(crate::session::works::fake::card());
    let host = app.controller.host().clone();
    app.engine_ports
        .carry_exports(&host, Finished::StaysListed)
        .unwrap();
    bench.window.settle();
    helper.situation().unwrap();
    let path = bench.folder.file("film.mp4");
    let order = json!({ "path": path });
    helper.act("export.video", order.clone()).unwrap();
    let runner = bench.window.app().fake_exports.clone();
    let wait = |window: &mut Window, what: &str, ready: &dyn Fn() -> bool| {
        let until = Instant::now() + PATIENCE;
        while !ready() {
            assert!(Instant::now() < until, "не дождались: {what}");
            window.settle();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(&mut bench.window, "экспорт начался", &|| {
        runner.script().started.len() == 1
    });
    assert_eq!(runner.script().cancelled, 0);
    let app = bench.window.app();
    let role = app.door_view().roles[0].role.id.clone();
    app.door
        .carry_out(DoorAction::SetRoleRight {
            role,
            right: Right::Export,
            choice: RightChoice::Deny,
        })
        .unwrap();
    wait(
        &mut bench.window,
        "экспорт остановлен",
        &|| runner.script().cancelled == 1,
    );
    let refused = helper.act("export.video", order).unwrap_err();
    let refusal = refused.refusal().expect("отказало ядро");
    assert_eq!(refusal.missing_right, Some(Right::Export));
}
