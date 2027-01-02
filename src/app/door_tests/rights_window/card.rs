//! Карточка программы: срок и папки видны всегда, а выбранная ступень заменяет всё прежнее. Всё нажатиями в окне, и
//! записанное перечитывает заново открытый редактор.
use super::*;
use crate::{app::editing_tests::Window, session::door::Level};

/// Окно, настройки и список коннекторов которого лежат в своей папке: его можно закрыть и открыть заново.
struct Kept {
    home: TempDir,
    bench: Bench,
    connector: ConnectorId,
}

impl Kept {
    /// Программа со ступенью `Edit` и одной папкой, её карточка раскрыта.
    fn with_a_card() -> Self {
        let home = TempDir::new("door-card");
        let file = home.file("workspace.toml");
        std::fs::write(&file, "version = 2\n").unwrap();
        let mut bench = Bench::around(Window::with_settings(SettingsHome::at(file)));
        let (_, connector) = bench.helper_with([]);
        open_page(&mut bench.window);
        press(&mut bench.window, "Change…");
        Self {
            home,
            bench,
            connector,
        }
    }

    fn window(&mut self) -> &mut Window {
        &mut self.bench.window
    }

    /// Один ответ из полного списка прав: после него права составлены по-своему.
    fn answer_one(&mut self, right: Right, answer_as: &str) {
        let window = self.window();
        press(window, ALL_RIGHTS);
        answer(window, right, answer_as);
        press(window, words::HIDE_RIGHTS);
    }

    /// Закрывает окно и открывает новое над теми же файлами.
    fn reopened(self) -> (TempDir, Window) {
        let Self { home, bench, .. } = self;
        drop(bench);
        let file = home.file("workspace.toml");
        let mut window = Window::with_settings(SettingsHome::at(file));
        open_page(&mut window);
        // Наша программа заведена первой, и её карточка стоит первой.
        let first = window.harness.query_all_by_label("Change…").next();
        let first = first.expect("карточка программы").rect().center();
        press_at(&mut window, first);
        (home, window)
    }
}

fn says_step(window: &Window, level: Level) {
    assert!(is_shown(window, level.hint()), "{level:?}");
    assert!(!is_shown(window, words::CUSTOM), "{level:?}");
}

/// Что записано о праве на запись файлов.
fn writing(window: &mut Window) -> Vec<(Decision, Vec<String>)> {
    let grants = view(window).connector.grants;
    let writes = grants.iter().filter(|own| own.right == Right::WriteFiles);
    writes
        .map(|own| (own.decision, own.scope.folders.clone()))
        .collect()
}

/// Права, составленные по-своему, не прячут то, что принадлежит программе: срок и папки меняют прямо на карточке.
#[test]
fn a_card_of_hand_made_rights_still_has_its_time_and_folders() {
    let mut kept = Kept::with_a_card();
    kept.answer_one(Right::Merge, "No");
    let shots = kept.home.file("shots");
    std::fs::create_dir(&shots).unwrap();
    let connector = kept.connector.clone();
    let window = kept.window();
    assert!(is_shown(window, words::CUSTOM));
    assert!(is_shown(window, "Add folder…"));
    assert!(!is_shown(window, words::NO_FOLDERS));

    // Папку, выбранную в диалоге, записывают на саму программу.
    window.app().open_folder_to(&connector, &shots);
    window.settle();
    let shots = shots.display().to_string();
    assert!(view(window).connector.folders.contains(&shots));

    line_of(window, "Add folder…");
    let works = window.harness.get_by_value("Until I turn it off").rect();
    press_at(window, works.center());
    press(window, "1 hour");
    let until = view(window).connector.until;
    assert!(until.is_some());

    let (_home, mut window) = kept.reopened();
    assert!(is_shown(&window, words::CUSTOM));
    assert!(is_shown(&window, &shots));
    assert_eq!(view(&mut window).connector.until, until);
}

/// Карточка обещает: выбор ступени заменяет то, что было. Запрет, оставшийся от прежнего, подпись не держит, а папки
/// программы ступень берёт с неё самой — и после «No access», где выдач нет вовсе.
#[test]
fn a_chosen_step_replaces_a_former_no() {
    for level in Level::ALL {
        let mut kept = Kept::with_a_card();
        kept.answer_one(Right::WriteFiles, "No");
        let window = kept.window();
        assert!(is_shown(window, words::CUSTOM), "{level:?}");
        let folders = view(window).connector.folders;
        assert_eq!(folders.len(), 1);

        press(window, level.title());
        says_step(window, level);
        assert!(writing(window).iter().all(|own| own.0 != Decision::Deny));
        assert_eq!(view(window).connector.folders, folders, "{level:?}");
        assert!(is_shown(window, "Add folder…"), "{level:?}");

        // Со следующей ступени всё как положено: прежнего запрета нет и в файле.
        let next = if level == Level::Suggest {
            Level::Edit
        } else {
            Level::Suggest
        };
        press(window, next.title());
        says_step(window, next);
        let (_home, mut window) = kept.reopened();
        says_step(&window, next);
        assert_eq!(writing(&mut window), [(Decision::Allow, folders)]);
    }
}

/// Роль надели, убрали под ней папку, сняли: на месте разрешения остался запрет. Выбранная ступень заменяет и его.
#[test]
fn a_step_after_a_role_replaces_the_no_it_left() {
    let mut kept = Kept::with_a_card();
    let connector = kept.connector.clone();
    let app = kept.window().app();
    let name = "Renderer".to_owned();
    let added = app.door.carry_out(DoorAction::Add {
        name: "Model".to_owned(),
        profile: Profile::LocalProgram,
    });
    let Ok(DoorAnswer::Secret {
        connector: model, ..
    }) = added
    else {
        panic!("коннектор не заведён: {added:?}");
    };
    app.door
        .carry_out(DoorAction::MakeRole { name, from: model })
        .unwrap();
    let role = app.door_view().roles[0].role.id.clone();
    // Своё разрешение на файлы поверх роли: убранная папка выключит именно его.
    app.door
        .carry_out(DoorAction::Wear {
            connector: connector.clone(),
            role: Some(role),
        })
        .unwrap();
    app.door
        .carry_out(DoorAction::SetRight {
            connector: connector.clone(),
            right: Right::WriteFiles,
            choice: RightChoice::Allow,
        })
        .unwrap();
    let window = kept.window();
    window.settle();
    line_of(window, "Add folder…");
    press(window, "Remove");
    let denied = (Decision::Deny, Vec::new());
    assert_eq!(writing(window), std::slice::from_ref(&denied));
    press(window, words::TAKE_OFF_ROLE);
    assert_eq!(writing(window), [denied]);

    let shots = kept.home.file("shots");
    std::fs::create_dir(&shots).unwrap();
    let window = kept.window();
    window.app().open_folder_to(&connector, &shots);
    window.settle();
    press(window, "Suggest");
    says_step(window, Level::Suggest);
    let shots = vec![shots.display().to_string()];
    assert_eq!(writing(window), [(Decision::Allow, shots)]);
    let (_home, window) = kept.reopened();
    says_step(&window, Level::Suggest);
}

/// Файлы выключили в полном списке. Папка программы остаётся на карточке и подписана выключенной: иначе следующая ступень вернула бы доступ к папке, про которую только что сказано, что её нет.
#[test]
fn a_folder_that_is_switched_off_stays_on_the_card() {
    let mut kept = Kept::with_a_card();
    let folders = view(kept.window()).connector.folders;
    kept.answer_one(Right::ReadFiles, "No");
    kept.answer_one(Right::WriteFiles, "No");
    let window = kept.window();
    assert!(!is_shown(window, words::NO_FOLDERS));
    assert!(is_shown(window, &folders[0]));
    assert!(is_shown(window, words::FOLDER_OFF));

    // Смена срока папку не теряет.
    line_of(window, "Works");
    let works = window.harness.get_by_value("Until I turn it off").rect();
    press_at(window, works.center());
    press(window, "1 hour");
    assert!(view(window).connector.until.is_some());
    assert_eq!(view(window).connector.folders, folders);
    assert!(is_shown(window, &folders[0]));

    // Убрали на карточке — и ступень, выбранная следом, файлов не открывает.
    press(window, "Remove");
    assert_eq!(view(window).connector.folders, Vec::<String>::new());
    press(window, "Suggest");
    assert_eq!(writing(window), []);
}

/// Тумблер под ступенью: слово строки и сам переключатель подписаны одинаково.
fn flip(window: &mut Window, label: &str) {
    let knob = |window: &mut Window| {
        let mut named = window.harness.get_all_by_label(label);
        let knob = named.find(|node| node.accesskit_node().role() != Role::Label);
        let knob = knob.expect("тумблер");
        knob.scroll_to_me();
        knob.rect()
    };
    settled_line(window, knob);
    let place = knob(window).center();
    press_at(window, place);
}

/// Переключатели под ступенью — настройки, заготовки, свои эффекты, сети — новая ступень возвращает в своё исходное.
#[test]
fn a_chosen_step_resets_what_was_switched_on_beside_it() {
    let mut kept = Kept::with_a_card();
    let window = kept.window();
    for switch in [
        words::CHANGE_SETTINGS,
        words::CHANGE_SHELVES,
        words::OWN_EFFECTS,
        words::DOWNLOAD_MODELS,
    ] {
        flip(window, switch);
    }
    let on = view(window).access.unwrap();
    assert!(
        on.settings.changes()
            && on.shelves.is_yes()
            && on.own_effects.is_yes()
            && on.models.is_yes()
    );
    let folders = view(window).connector.folders;
    for level in [Level::Watch, Level::Edit] {
        press(window, level.title());
        let chosen = Access {
            folders: folders.clone(),
            ..Access::usual(level)
        };
        assert_eq!(view(window).access, Some(chosen), "{level:?}");
    }
}

/// Сроку и тумблерам под ступенью файлы не названы: ответ «спрашивать», запомненный при уборке папки, их переживает, и следующая папка открывается с ним, а не безусловно.
#[test]
fn a_remembered_ask_survives_a_change_that_does_not_name_files() {
    for change in [change_term, switch_models] {
        let mut kept = Kept::with_a_card();
        let connector = kept.connector.clone();
        kept.answer_one(Right::WriteFiles, "Ask");
        let shots = kept.home.file("shots");
        std::fs::create_dir(&shots).unwrap();
        let window = kept.window();
        window.settle();
        line_of(window, "Add folder…");
        press(window, "Remove");
        // Спрашивающая строка помнит убранную папку, но писать по ней нельзя нигде, а карточка по-прежнему читается ступенью.
        assert_eq!(may(window, Right::WriteFiles).0, Decision::Deny);
        says_step(window, Level::Edit);
        change(window);
        window.app().open_folder_to(&connector, &shots);
        window.settle();
        let shots = vec![shots.display().to_string()];
        assert_eq!(
            may(window, Right::WriteFiles),
            (Decision::Ask, shots.clone())
        );
        assert_eq!(may(window, Right::ReadFiles), (Decision::Allow, shots));
    }
}

/// Что ядро отвечает о праве: решение и папки действующих строк.
fn may(window: &mut Window, right: Right) -> (Decision, Vec<String>) {
    let mut rulings = view(window).rulings.into_iter();
    let ruling = rulings.find(|own| own.right == right);
    let ruling = ruling.expect("ядро отвечает о каждом праве");
    let folders = ruling.grants.into_iter();
    let folders = folders.flat_map(|own| own.scope.folders).collect();
    (ruling.decision, folders)
}

fn change_term(window: &mut Window) {
    line_of(window, "Works");
    let works = window.harness.get_by_value("Until I turn it off").rect();
    press_at(window, works.center());
    press(window, "1 hour");
    assert!(view(window).connector.until.is_some());
}

fn switch_models(window: &mut Window) {
    flip(window, words::DOWNLOAD_MODELS);
    assert!(view(window).access.unwrap().models.is_yes());
}

/// Строки о файлах называют только первую папку (так пишут и руками): подпись «off» стоит у второй, а не у обеих и не ни у одной.
#[test]
fn each_folder_says_for_itself_whether_it_is_off() {
    let mut kept = Kept::with_a_card();
    let connector = kept.connector.clone();
    let shots = kept.home.file("shots");
    std::fs::create_dir(&shots).unwrap();
    let window = kept.window();
    window.app().open_folder_to(&connector, &shots);
    window.settle();
    let folders = view(window).connector.folders;
    assert_eq!(folders.len(), 2);
    let file = kept.home.file("connectors.json");
    let mut listed: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for grant in listed["connectors"][0]["grants"].as_array_mut().unwrap() {
        if grant["scope"]["folders"].is_array() {
            grant["scope"]["folders"] = serde_json::json!([folders[0]]);
        }
    }
    std::fs::write(&file, serde_json::to_vec(&listed).unwrap()).unwrap();

    let (_home, window) = kept.reopened();
    let middle = |label: &str| window.harness.get_by_label(label).rect().center().y;
    // Подпись одна, и стоит она в строке второй папки или переносом под ней: строка первой вся выше.
    assert!(middle(words::FOLDER_OFF) > middle(&folders[1]) - 4.0);
}
