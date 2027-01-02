//! Права руками на странице Connections: первый уровень остаётся простым, всё остальное — под раскрытием, и каждый щелчок
//! доходит до ядра.
use super::{settings::title_only, *};
use crate::{
    session::door::{ConnectorView, EngineeringLine, RightChoice},
    ui::settings::width as settings_width,
    workspace::SettingsHome,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, NodeT as _};
use protocol::{ClientRule, Decision};

/// Что карточка говорит о ступени, правах по-своему, сроке и папках.
mod card;
/// Закон щелчков: показанное, действующее и выданное за вычетом отнятого совпадают после каждого.
#[cfg(unix)]
mod clicks;
/// Закрытие окна, пока перемена в списке не записана.
#[cfg(unix)]
mod closing;
/// Щелчок по строке, о которой ещё пишут.
#[cfg(unix)]
mod unsettled;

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

/// Прокручивает страницу, пока найденный узел не встанет: прокрутка плавная. Отдаёт высоту его строки.
fn settled_line(window: &mut Window, find: impl Fn(&mut Window) -> egui::Rect) -> f32 {
    let mut before = f32::INFINITY;
    for _ in 0..20 {
        let now = find(window).center().y;
        if (now - before).abs() < 0.5 {
            return now;
        }
        before = now;
        window.settle();
    }
    panic!("строка так и не встала");
}

fn line_of(window: &mut Window, row: &str) -> f32 {
    settled_line(window, |window| {
        let node = window.harness.get_by_label(row);
        node.scroll_to_me();
        node.rect()
    })
}

/// Строка права названа для чтения с экрана своим правом: переключатели и пределы различают по ней.
fn right_row(window: &Window, right: Right) -> egui_kittest::Node<'_> {
    window
        .harness
        .get_by_role_and_label(Role::Group, words::title(right))
}

fn right_line(window: &mut Window, right: Right) -> f32 {
    settled_line(window, |window| {
        let row = right_row(window, right);
        let name = row.get_by_role_and_label(Role::Label, words::title(right));
        name.scroll_to_me();
        name.rect()
    })
}

/// Настоящий щелчок, после которого записи не ждут: [`Window::click_at`] прежде дорисовывает прошлое и ждёт, пока всё
/// прошенное запишут.
#[cfg(unix)]
fn press_unanswered(window: &mut Window, find: impl Fn(&Window) -> egui::Rect) {
    let (mut before, mut stood) = (f32::INFINITY, 0);
    // Прокрутка плавная и начинается не в тот же кадр: ждут, пока узел не простоит несколько подряд.
    for _ in 0..60 {
        let now = find(window).center().y;
        window.harness.step();
        stood = match (now - before).abs() < 0.5 {
            true => stood + 1,
            false => 0,
        };
        before = now;
        if stood == 3 {
            break;
        }
    }
    let place = find(window).center();
    window.harness.event(egui::Event::PointerMoved(place));
    window.harness.step();
    for pressed in [true, false] {
        window.harness.event(egui::Event::PointerButton {
            pos: place,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        window.harness.step();
    }
    window.harness.step();
}

fn press_at(window: &mut Window, place: egui::Pos2) {
    window.click_at(place, egui::PointerButton::Primary, egui::Modifiers::NONE);
    window.settle();
}

/// Ответ в строке права: сегменты у всех строк подписаны одинаково.
fn answer(window: &mut Window, right: Right, button: &str) {
    right_line(window, right);
    let place = right_row(window, right)
        .get_by_label(button)
        .rect()
        .center();
    press_at(window, place);
}

/// Есть ли на странице такая подпись, хоть однажды.
fn is_shown(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

fn has_row(window: &Window, name: &str) -> bool {
    let rows = window
        .harness
        .query_all_by_role_and_label(Role::Group, name);
    rows.count() > 0
}

/// Есть ли под переключателем этого права названное пояснение.
fn is_told(window: &Window, right: Right, words: &str) -> bool {
    let row = right_row(window, right);
    row.query_all_by_label_contains(words).next().is_some()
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
        assert!(!has_row(window, group), "{group} на первом уровне");
    }
    press(window, ALL_RIGHTS);
    for (group, rights) in words::GROUPS {
        assert!(has_row(window, group), "нет группы {group}");
        for right in rights {
            assert!(
                has_row(window, words::title(*right)),
                "нет строки {right:?}"
            );
        }
    }
    // Что уже показал переключатель, словами не повторяют.
    for noise in ["Allowed by you", "Not given", "Denied by you"] {
        assert!(!is_shown(window, noise), "{noise}");
    }
    // Вопрос — не то же, что «да»: переключатель не говорит, что спросят каждый раз.
    assert!(is_told(window, Right::Export, "You are asked each time"));
    // Пояснение чувствительного права остаётся.
    assert!(is_told(window, Right::ReadFrames, "Pictures of your video"));
    mark(&client, "1s").unwrap();
    answer(window, Right::EditDirectly, "No");
    assert_eq!(missing(&client, "2s"), Some(Right::EditDirectly));
    assert!(!is_told(window, Right::EditDirectly, "Denied"));
    answer(window, Right::EditDirectly, "Yes");
    mark(&client, "3s").unwrap();
    answer(window, Right::Engineering, "Yes");
    let access = view(window).access.unwrap();
    assert_eq!((access.level, access.extra.len()), (Level::Edit, 1));
    // Ступень выбрали заново — выданное сверх неё другая не держит.
    press(window, "Watch");
    assert_eq!(missing(&client, "4s"), Some(Right::EditDirectly));
    assert_eq!(view(window).access.unwrap().extra, []);
}

/// Что программе выходит по выводу видео: слова коннектора об этом праве.
fn export_words(window: &mut Window) -> Vec<Decision> {
    let connector = view(window).connector;
    let grants = connector.grants.iter();
    let export = grants.filter(|grant| grant.right == Right::Export);
    export.map(|grant| grant.decision).collect()
}

/// Прямой запрет вывода снимает только сам вывод: другая ступень подставляет «спрашивать», но это не его изменение.
#[test]
fn another_step_does_not_lift_a_denied_export() {
    for is_on_the_card in [true, false] {
        let (mut bench, _client, _) = with_helper();
        let window = &mut bench.window;
        if is_on_the_card {
            press(window, ALL_RIGHTS);
            answer(window, Right::Export, "No");
            press(window, words::HIDE_RIGHTS);
        } else {
            press(window, "No");
        }
        for step in ["Suggest", "Watch", "No access", "Edit"] {
            press(window, step);
            assert_eq!(export_words(window), [Decision::Deny], "{step}");
        }
        press(window, "Ask me");
        assert_eq!(export_words(window), [Decision::Ask], "само право изменили");
    }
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
    // Роль переключатель не называет — это говорит пояснение под ним.
    let allowed = "Allowed by role “Colorist”";
    assert!(is_told(window, Right::EditDirectly, allowed));
    let asks = "Role “Colorist” asks you each time";
    assert!(is_told(window, Right::Export, asks));
    let without = "Role “Colorist” does not give it";
    assert!(is_told(window, Right::RunPrograms, without));
    // Запрет поверх роли назван вместе с ней, и его снимают возвратом к роли.
    answer(window, Right::EditDirectly, "No");
    let over = "Denied by you, over role “Colorist”";
    assert!(is_told(window, Right::EditDirectly, over));
    answer(window, Right::EditDirectly, "Role");
    assert!(is_told(window, Right::EditDirectly, allowed));
    press(window, words::HIDE_RIGHTS);
    assert!(is_shown(window, "What role “Colorist” allows"));
    assert!(is_shown(window, words::TAKE_OFF_ROLE));
    mark(&client, "1s").unwrap();

    press(window, "Change role…");
    answer(window, Right::EditDirectly, "No");
    assert_eq!(missing(&client, "2s"), Some(Right::EditDirectly));
    let rulings = view(window).rulings;
    let own = rulings.iter().find(|own| own.right == Right::EditDirectly);
    assert_eq!(own.unwrap().origin, Some(kernel::Origin::Role));
    press(window, words::DELETE_ROLE);
    assert!(window.app().door_view().roles.is_empty());
}

/// Одно подключение урезают из его карточки тем же переключателем, и в списке только то, что у программы есть.
#[test]
fn one_connection_is_limited_on_the_page() {
    let (mut bench, client, _) = with_helper();
    let window = &mut bench.window;
    press(window, "Limit…");
    assert!(has_row(window, words::title(Right::EditDirectly)));
    assert!(!has_row(window, words::title(Right::RunPrograms)));
    assert!(!has_row(window, words::title(Right::Engineering)));
    answer(window, Right::EditDirectly, "No");
    assert_eq!(missing(&client, "1s"), Some(Right::EditDirectly));
    assert!(is_told(
        window,
        Right::EditDirectly,
        words::NEW_CONNECTIONS_TOO
    ));
    let stays = |window: &Window| {
        let lines = window
            .harness
            .query_all_by_label_contains(words::NEWCOMERS_LIMITED);
        // Что именно урезано и что перезапуск это забудет, сказано той же строкой.
        lines
            .map(|line| line.accesskit_node().value().unwrap_or_default())
            .next()
    };
    let told = stays(window).expect("строка о новых подключениях");
    assert!(told.contains("Your variants denied"), "{told}");
    assert!(told.contains(words::NEWCOMERS_FORGOTTEN), "{told}");
    press(window, words::LIFT_NEWCOMERS);
    assert_eq!(stays(window), None);
    // То же, что у программы, снимает отдельное решение.
    answer(window, Right::EditDirectly, "Yes");
    assert_eq!(view(window).clients[0].rules, []);
    mark(&client, "2s").unwrap();
    // «Да» там, где программу спрашивают, — разрешение этому подключению до отключения.
    answer(window, Right::Export, "Yes");
    let rules = view(window).clients[0].rules.clone();
    let rules: Vec<_> = rules.iter().map(|own| (own.right, own.rule)).collect();
    assert_eq!(rules, [(Right::Export, ClientRule::AllowWhileHere)]);
    assert!(is_told(window, Right::Export, words::UNTIL_DISCONNECT));
}

/// Поле своего предела у кадров. К его названию поле приписывает нынешнее число.
fn own_field(window: &Window) -> egui_kittest::Node<'_> {
    let fields =
        right_row(window, Right::ReadFrames).query_all_by_label_contains("Own limit in MB");
    let mut fields: Vec<_> = fields.collect();
    fields.pop().expect("поле своего предела")
}

/// Срок и папки принадлежат программе и при роли: что роль заменит, сказано до нажатия, а папку ей добавляют отсюда же.
#[test]
fn a_program_with_a_role_keeps_its_time_and_folders_on_the_page() {
    let (mut bench, _client, connector) = with_helper();
    let folder = bench.folder.file("shots");
    std::fs::create_dir(&folder).unwrap();
    let app = bench.window.app();
    // Роль заводят с другой программы: у этой есть свои ответы, и роль их заменит.
    let added = app.door.carry_out(DoorAction::Add {
        name: "Looker".to_owned(),
        profile: Profile::LocalProgram,
    });
    let Ok(DoorAnswer::Secret {
        connector: looker, ..
    }) = added
    else {
        panic!("коннектор не заведён: {added:?}");
    };
    app.door
        .carry_out(DoorAction::MakeRole {
            name: "Look".to_owned(),
            from: looker,
        })
        .unwrap();
    bench.window.settle();
    let window = &mut bench.window;
    press(window, ALL_RIGHTS);
    assert!(is_shown(window, words::WEARING_DROPS));
    let role = window.app().door_view().roles[0].role.id.clone();
    window
        .app()
        .door
        .carry_out(DoorAction::Wear {
            connector: connector.clone(),
            role: Some(role),
        })
        .unwrap();
    window.settle();
    assert!(is_shown(window, "What role “Look” allows"));
    assert!(is_shown(window, "Works"), "срок виден и при роли");
    assert!(is_shown(window, "Add folder…"), "папки видны и при роли");
    let had = window.app().door_view().connectors[0]
        .connector
        .folders
        .clone();
    window.app().open_folder_to(&connector, &folder);
    window.settle();
    let now = window.app().door_view().connectors[0]
        .connector
        .folders
        .clone();
    let mut wanted = had;
    wanted.push(folder.display().to_string());
    assert_eq!(now, wanted);
}

/// Предел отданного называют своим числом; нелепое прижимается к границе поля.
#[test]
fn a_limit_of_ones_own_is_typed_and_kept_in_bounds() {
    let (mut bench, _client, _) = with_helper();
    let window = &mut bench.window;
    press(window, ALL_RIGHTS);
    let most = |window: &mut Window| {
        let grants = view(window).connector.grants;
        let frames = grants.iter().find(|own| own.right == Right::ReadFrames);
        frames.unwrap().scope.most_bytes
    };
    let open_list = |window: &mut Window, chosen: &str| {
        right_line(window, Right::ReadFrames);
        let list = right_row(window, Right::ReadFrames)
            .get_by_value(chosen)
            .rect();
        press_at(window, list.center());
    };
    open_list(window, "No limit");
    press(window, "Other…");
    assert_eq!(most(window), Some(500 << 20));
    // Подпись слева стоит по середине списка, а не выше его.
    right_line(window, Right::ReadFrames);
    let row = right_row(window, Right::ReadFrames);
    let label = By::new()
        .label("  Give out at most")
        .include_labels()
        .role(Role::Label);
    let name = row.get(label).rect();
    let list = row.get_by_value("Other…").rect();
    assert!(
        (name.center().y - list.center().y).abs() <= 1.5,
        "{name:?} {list:?}"
    );
    for (typed, megabytes) in [("1536", 1536), ("999999999", 1 << 20), ("0", 1)] {
        right_line(window, Right::ReadFrames);
        let field = own_field(window).rect();
        press_at(window, field.center());
        window.press(Modifiers::CTRL, Key::A);
        // В наборе поле показывает обычный ввод без своего названия.
        let row = right_row(window, Right::ReadFrames);
        row.get_by_role(Role::TextInput).type_text(typed);
        window.settle();
        window.press(Modifiers::NONE, Key::Enter);
        assert_eq!(most(window), Some(megabytes << 20), "набрали {typed}");
    }
    open_list(window, "Other…");
    press(window, "1 GB");
    assert_eq!(most(window), Some(1 << 30));
    let row = right_row(window, Right::ReadFrames);
    let fields = row.query_all_by_label_contains("Own limit in MB");
    assert_eq!(fields.count(), 0);
}

/// Всё на странице не правее самого окна настроек. Ширина у него одна, уже или шире оно не бывает.
fn assert_fits(window: &Window, when: &str) {
    let edge = window.harness.get_by_label("Settings").rect().left() + settings_width();
    let heading = window
        .harness
        .get_by_role_and_label(Role::Label, "Connections");
    let scale = f64::from(window.harness.ctx.pixels_per_point());
    // Всё, что нарисовано внутри колонки страницы: от неё и вглубь.
    let page = heading.accesskit_node().parent().expect("колонка страницы");
    let mut left = vec![page];
    let mut wider = Vec::new();
    while let Some(node) = left.pop() {
        left.extend(node.children());
        let Some(place) = node.bounding_box() else {
            continue;
        };
        if place.x1 / scale > f64::from(edge) + 0.5 {
            let words = node.label().or_else(|| node.value());
            wider.push(format!("{words:?} до {:.0}", place.x1 / scale));
        }
    }
    assert!(wider.is_empty(), "{when}, правый край {edge}: {wider:#?}");
}

/// Ни длинные имена роли, программы и подключения, ни длинные путь и адрес не выносят ничего за край окна.
#[test]
fn nothing_on_the_page_is_wider_than_the_settings_window() {
    // Самые широкие буквы самой большой длины имени.
    let long = "W".repeat(60);
    let mut bench = Bench::new();
    let folder = bench.folder.path().join("f".repeat(100));
    std::fs::create_dir(&folder).unwrap();
    let access = Access {
        folders: vec![folder.display().to_string()],
        ..Access::usual(Level::Edit)
    };
    let (connector, secret) = bench.connector(&long, access.grants());
    let _client = bench.enter_as(&long, &connector, &secret);
    let connector = ConnectorId::new(connector).unwrap();
    let app = bench.window.app();
    let pages = vec![format!("http://{}.example:5173", "a".repeat(60))];
    app.door
        .carry_out(DoorAction::SetPages {
            connector: connector.clone(),
            pages,
        })
        .unwrap();
    // Окно программы уже самих настроек не делает их уже.
    bench.window.harness.set_size(egui::Vec2::new(900.0, 700.0));
    let window = &mut bench.window;
    open_page(window);
    assert_fits(window, "карточка");
    press(window, "Change…");
    assert_fits(window, "первый уровень");
    press(window, "Limit…");
    assert_fits(window, "урезание подключения");
    press(window, "Done limiting");
    press(window, ALL_RIGHTS);
    assert_fits(window, "все права");
    let role = long.clone();
    window
        .app()
        .door
        .carry_out(DoorAction::MakeRole {
            name: role,
            from: connector,
        })
        .unwrap();
    window.settle();
    assert_fits(window, "все права при роли");
    press(window, words::HIDE_RIGHTS);
    assert_fits(window, "первый уровень при роли");
    press(window, "Change role…");
    assert_fits(window, "роль раскрыта");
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
    // Урезали вместе с новыми подключениями: строка об этом и о том, что перезапуск её забудет.
    answer(&mut bench.window, Right::EditDirectly, "No");
    let told = words::NEWCOMERS_LIMITED;
    settled_line(&mut bench.window, |window| {
        let line = window.harness.get_by_label_contains(told);
        line.scroll_to_me();
        line.rect()
    });
    shot(&mut bench.window, "rights-new-connections");
    press(&mut bench.window, words::LIFT_NEWCOMERS);
    answer(&mut bench.window, Right::EditDirectly, "Yes");
    press(&mut bench.window, "Done limiting");
    press(&mut bench.window, ALL_RIGHTS);
    for (right, name) in [
        (Right::ReadFrames, "rights-all-sees"),
        (Right::SaveProject, "rights-all-changes"),
        (Right::Network, "rights-all-outside"),
    ] {
        right_line(&mut bench.window, right);
        shot(&mut bench.window, name);
    }
    right_line(&mut bench.window, Right::ReadFrames);
    let row = right_row(&bench.window, Right::ReadFrames);
    let list = row.get_by_value("No limit").rect().center();
    press_at(&mut bench.window, list);
    press(&mut bench.window, "Other…");
    right_line(&mut bench.window, Right::ReadFrames);
    shot(&mut bench.window, "rights-own-limit");
    type_in(&mut bench.window, "Name of the new role", "Colorist");
    press(&mut bench.window, words::MAKE_ROLE);
    right_line(&mut bench.window, Right::ReadFrames);
    shot(&mut bench.window, "rights-by-role");
    press(&mut bench.window, words::HIDE_RIGHTS);
    press(&mut bench.window, "Change role…");
    right_line(&mut bench.window, Right::Merge);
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
    // Роль на программе со своими ответами: сперва что она заменит, потом срок и папки, которые остаются.
    let (mut bench, _client, connector) = with_helper();
    let app = bench.window.app();
    let added = app.door.carry_out(DoorAction::Add {
        name: "Looker".to_owned(),
        profile: Profile::LocalProgram,
    });
    let Ok(DoorAnswer::Secret {
        connector: looker, ..
    }) = added
    else {
        panic!("коннектор не заведён: {added:?}");
    };
    let name = "Look".to_owned();
    let from = looker;
    app.door
        .carry_out(DoorAction::MakeRole { name, from })
        .unwrap();
    bench.window.settle();
    press(&mut bench.window, ALL_RIGHTS);
    line_of(&mut bench.window, words::WEARING_DROPS);
    shot(&mut bench.window, "rights-wearing-a-role");
    let role = bench.window.app().door_view().roles[0].role.id.clone();
    let folder = bench.folder.file("shots");
    std::fs::create_dir(&folder).unwrap();
    let app = bench.window.app();
    let worn = DoorAction::Wear {
        connector: connector.clone(),
        role: Some(role),
    };
    app.door.carry_out(worn).unwrap();
    app.open_folder_to(&connector, &folder);
    bench.window.settle();
    line_of(&mut bench.window, "Add folder…");
    shot(&mut bench.window, "rights-role-time-and-folders");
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
    app.gets_ready_to_export();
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
