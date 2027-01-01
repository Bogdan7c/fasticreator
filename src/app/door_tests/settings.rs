//! Настройки живого окна по просьбе чужой программы: через настоящий сокет, со своими правами и той же дорогой, что у человека.
mod at_the_window;

use super::*;
use crate::{
    model::keyframe::Bend,
    theme::{ThemeChoice, ThemeMode},
    workspace::{SettingsHome, UiScale, Workspace, WorkspaceSettings, WorkspaceStore},
};
use media_engine::films::FilmQuality;
use protocol::{Page, Read, Refusal};

const READS: [Right; 1] = [Right::ReadSettings];
const CHANGES: [Right; 2] = [Right::ReadSettings, Right::ChangeSettings];
/// Менять ещё и то, как и сколько программа считает.
const TUNES: [Right; 3] = [
    Right::ReadSettings,
    Right::ChangeSettings,
    Right::Engineering,
];

impl Bench {
    /// Окно, чьи настройки доходят до клиентов и без его кадров, как в настоящей программе.
    fn keeping_settings() -> Self {
        let mut bench = Self::new();
        bench.window.app().keep_settings().unwrap();
        bench
    }

    /// То же, но настройки лежат в файле. Сессия к этому времени уже есть, поэтому окно собирают заново.
    fn with_settings_file(text: &str) -> (Self, PathBuf) {
        let mut bench = Self::new();
        let file = bench.folder.file("workspace.toml");
        std::fs::write(&file, format!("version = 2\n{text}")).unwrap();
        let settings = bench.window.app().workspace.settings().clone();
        bench.window = Window::with_settings(SettingsHome::at(file.clone()));
        let app = bench.window.app();
        app.change_settings(|own| own.door = settings.door.clone());
        app.keep_settings().unwrap();
        bench.window.settle();
        (bench, file)
    }

    /// Настройки этого мига: окно возьмёт их со следующим кадром.
    fn now(&mut self) -> WorkspaceSettings {
        WorkspaceSettings::clone(&self.window.app().workspace.home().now())
    }
}

fn set(client: &Client, values: Value) -> Result<Value, Error> {
    client.act("settings.set", json!({ "values": values }))
}

fn read(client: &Client, query: &str, input: Value) -> Result<Value, Error> {
    let main = Place::root(VariantId(1));
    let page = client.pages(query, input, main).next();
    page.expect("ответ есть всегда").map(|page| page.items)
}

fn get(client: &Client, names: &[&str]) -> Result<Value, Error> {
    read(client, "settings.get", json!({ "names": names }))
}

fn refusal(refused: Result<Value, Error>) -> Refusal {
    let error = refused.unwrap_err();
    error.refusal().expect("отказало ядро").clone()
}

/// Следующая новость о настройках. Остальные темы сюда не приходят.
fn next_change(client: &Client) -> (u64, Vec<String>) {
    match client.next_news(PATIENCE).unwrap() {
        Some(News::Event(event)) => match event.body {
            EventBody::SettingsChanged { version, names } => (version, names),
            other => panic!("ждали новости о настройках: {other:?}"),
        },
        other => panic!("ждали события: {other:?}"),
    }
}

/// Самые разные настройки: вид окна, правка документа, движок, библиотека и меню. Окно и движок слушаются чужой программы так
/// же, как человека.
#[test]
fn a_program_changes_a_setting_and_the_editor_behaves_differently() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let app = bench.window.app();
    for name in ["a.fcreator", "b.fcreator"] {
        app.workspace.remember_project(Path::new(name));
    }
    let before = app.document().clone();
    let revision = helper.situation().unwrap().revision;
    let told = set(
        &helper,
        json!({
            "interface.theme": "light",
            "interface.scale": "125",
            "motion.round_paths": false,
            "noise.frames": 2,
            "library.favorite_effects": ["glow"],
            "recent.keep": 1,
        }),
    );
    assert_eq!(told.unwrap()["changed"].as_array().unwrap().len(), 6);
    // Настройки — не правка: проект, его версия и отмена прежние.
    assert_eq!(helper.situation().unwrap().revision, revision);
    assert!(!helper.situation().unwrap().can_undo);
    bench.window.settle();
    assert_eq!(*bench.window.app().document(), before);

    assert_eq!(bench.window.app().applied_theme, Some(ThemeMode::Light));
    assert_eq!(bench.window.harness.ctx.zoom_factor(), 1.25);
    let shelves = bench.window.app().playback.shelves();
    assert_eq!(shelves.clean.look().neighbours, 2);
    assert_eq!(bench.window.app().state.library.favorites.len(), 1);
    assert_eq!(bench.window.app().workspace.recent_projects().len(), 1);
    let clip = bench.window.video(0);
    bench.window.app().state.select_clip(clip);
    bench.window.settle();
    bench.window.click("Add Position keyframe at the playhead");
    let window = &bench.window;
    let bend = super::super::path_tests::path(window, clip).track().keys()[0]
        .value
        .bend();
    assert_eq!(bend, Bend::Corner);
}

/// Без права нет ни значения, ни намёка на него: ни в ответе, ни в событии, ни в отказе.
#[test]
fn without_the_right_nothing_is_told_and_nothing_changes() {
    const SECRET: &str = "fasticreator.secret_favorite";
    let mut bench = Bench::keeping_settings();
    let helper = bench.helper();
    let subscribed = helper.subscribe(&[Topic::Settings]).unwrap();
    assert_eq!(subscribed.closed, [Topic::Settings]);
    let app = bench.window.app();
    app.change_settings(|own| own.favorite_effects = vec![SECRET.to_owned()]);
    for query in ["settings.list", "settings.get"] {
        let refused = refusal(read(&helper, query, json!({})));
        assert_eq!(refused.missing_right, Some(Right::ReadSettings), "{query}");
        assert!(!format!("{refused:?}").contains(SECRET));
    }
    let refused = refusal(set(&helper, json!({ "noise.strength": 10 })));
    assert_eq!(refused.missing_right, Some(Right::ChangeSettings));
    assert_eq!(bench.now().noise.strength, 100);
    // Право читать — ещё не право менять.
    let (reader, _) = bench.helper_with(READS);
    let refused = refusal(set(&reader, json!({ "noise.strength": 10 })));
    assert_eq!(refused.missing_right, Some(Right::ChangeSettings));
    assert_eq!(bench.now().noise.strength, 100);
    // Новость о перемене к этому времени уже вышла: читающий о ней узнал бы.
    reader.subscribe(&[Topic::Settings]).unwrap();
    bench
        .window
        .app()
        .change_settings(|own| own.noise.strength = 60);
    assert_eq!(next_change(&reader).1, ["noise.strength"]);
    let heard = helper.next_news(Duration::from_millis(50)).unwrap();
    assert!(heard.is_none(), "{heard:?}");
}

/// Право отобрали — с этого мига молчат и ответы, и поток событий, хотя подписка была раньше.
#[test]
fn a_right_taken_back_closes_the_answers_and_the_news() {
    let mut bench = Bench::keeping_settings();
    let (helper, connector) = bench.helper_with(CHANGES);
    helper
        .subscribe(&[Topic::Settings, Topic::Document])
        .unwrap();
    set(&helper, json!({ "noise.strength": 60 })).unwrap();
    assert_eq!(next_change(&helper).1, ["noise.strength"]);
    let grants = Access::usual(Level::Edit).grants();
    let taken = DoorAction::SetGrants { connector, grants };
    bench.window.app().door.carry_out(taken).unwrap();
    let app = bench.window.app();
    app.change_settings(|own| own.noise.strength = 30);
    let refused = refusal(get(&helper, &["noise.strength"]));
    assert_eq!(refused.missing_right, Some(Right::ReadSettings));
    refusal(set(&helper, json!({ "noise.strength": 60 })));
    assert_eq!(bench.now().noise.strength, 30);
    // Правка документа доходит следом, а о настройках ни слова.
    std::thread::sleep(Duration::from_millis(400));
    mark(&helper, "1s").unwrap();
    loop {
        match helper.next_news(PATIENCE).unwrap() {
            Some(News::Event(event)) => match event.body {
                EventBody::Edited { .. } => break,
                EventBody::SettingsChanged { .. } => panic!("новость без права"),
                _ => {}
            },
            other => panic!("ждали события: {other:?}"),
        }
    }
}

/// Дверь, пределы клиентов, чёрный ящик, автосохранение и модели с предупреждением видит только владелец. Отказ говорит почему, а
/// перемена в них не оставляет следа ни в версии, ни в событиях.
#[test]
fn what_only_the_owner_may_touch_stays_closed() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    helper.subscribe(&[Topic::Settings]).unwrap();
    let closed = [
        "door",
        "door.web",
        "clients.guests",
        "black_box",
        "black_box.disk.folder",
        "project.autosave",
        "proxies.options",
        "storage.limit_gb",
        "tracking.model",
    ];
    for name in closed {
        let refused = refusal(get(&helper, &[name]));
        assert_eq!(refused.reason.as_deref(), Some(reasons::SETTING_CLOSED));
        assert_eq!(refused.code, RefusalCode::Forbidden, "{name}");
        let refused = refusal(set(&helper, json!({ (name): true, "noise.strength": 1 })));
        assert_eq!(refused.reason.as_deref(), Some(reasons::SETTING_CLOSED));
        let names = json!({ "names": [name] });
        let refused = refusal(helper.act("settings.reset", names));
        assert_eq!(refused.reason.as_deref(), Some(reasons::SETTING_CLOSED));
    }
    // Всё или ничего: соседнее открытое не поменялось тоже.
    assert_eq!(bench.now().noise.strength, 100);

    let all = read(&helper, "settings.get", json!({})).unwrap();
    let version = all["version"].as_u64().unwrap();
    let values = all["values"].as_object().unwrap();
    assert!(values.contains_key("noise.strength") && values.len() > 90);
    let is_open = |name: &&str| !values.keys().any(|known| known.starts_with(name));
    assert!(["door", "clients", "black_box"].iter().all(is_open));
    let list = read(&helper, "settings.list", json!({})).unwrap();
    let entry = |name: &str| {
        let mut all = list.as_array().unwrap().iter();
        all.find(|entry| entry["name"] == name).unwrap().clone()
    };
    assert_eq!(entry("door")["access"], "owner_only");
    assert_eq!(entry("door")["why"], "opens_access");
    assert!(entry("door").get("schema").is_none());
    assert_eq!(entry("noise.strength")["schema"]["maximum"], 100);
    // О памяти окна не говорят вовсе.
    assert!(!list.to_string().contains("library_width"));
    // Описание ответа называет все поля, которые в нём бывают: иначе пропажу поля разница описаний не покажет.
    let known = helper.capabilities().unwrap().list;
    let known = known.iter().find(|own| own.id == "settings.list").unwrap();
    let described = known.output["items"]["properties"].as_object().unwrap();
    let required = known.output["items"]["required"].as_array().unwrap();
    for entry in list.as_array().unwrap() {
        let fields = entry.as_object().unwrap();
        assert!(
            fields.keys().all(|name| described.contains_key(name)),
            "{entry}"
        );
        let is_there = |name: &Value| fields.contains_key(name.as_str().unwrap());
        assert!(required.iter().all(is_there), "{entry}");
    }

    let app = bench.window.app();
    app.change_settings(|own| own.black_box.keep_last_seconds = 90);
    app.change_settings(|own| own.autosave_seconds = 77);
    app.change_settings(|own| own.noise.strength = 60);
    assert_eq!(
        next_change(&helper),
        (version + 1, vec!["noise.strength".to_owned()])
    );
}

/// Настройку хода вычислений одним правом на настройки не поменять: ни саму, ни вместе с обычной, ни возвратом к исходной.
/// Читать её это не мешает. С инженерным правом она меняется и действует.
#[test]
fn how_the_editor_computes_is_changed_only_with_the_engineering_right() {
    let mut bench = Bench::keeping_settings();
    let (helper, connector) = bench.helper_with(CHANGES);
    let usual = WorkspaceSettings::default();
    let strength = usual.noise.strength - 1;
    let states = usual.history.states - 1;
    let asked = json!({ "noise.strength": strength, "history.states": states });
    let refused = refusal(set(&helper, asked.clone()));
    assert_eq!(refused.missing_right, Some(Right::Engineering));
    // Всё или ничего: обычная настройка из той же просьбы тоже на месте.
    assert_eq!(bench.now().noise.strength, usual.noise.strength);
    assert_eq!(bench.now().history, usual.history);
    let names = json!({ "names": ["history.states"] });
    let refused = refusal(helper.act("settings.reset", names.clone()));
    assert_eq!(refused.missing_right, Some(Right::Engineering));
    let seen = get(&helper, &["history.states"]).unwrap();
    assert_eq!(seen["values"]["history.states"], usual.history.states);
    let list = read(&helper, "settings.list", json!({})).unwrap();
    let entry = |name: &str| {
        let mut all = list.as_array().unwrap().iter();
        all.find(|entry| entry["name"] == name).unwrap().clone()
    };
    assert_eq!(entry("history.states")["engineering"], true);
    assert!(entry("noise.strength").get("engineering").is_none());
    // Обычную отдельно менять по-прежнему можно.
    set(&helper, json!({ "noise.strength": strength })).unwrap();
    assert_eq!(bench.now().noise.strength, strength);

    let grants = Access::usual(Level::Edit).grants_with(TUNES);
    let trusted = DoorAction::SetGrants { connector, grants };
    bench.window.app().door.carry_out(trusted).unwrap();
    set(&helper, asked).unwrap();
    assert_eq!(bench.now().history.states, states);
    helper.act("settings.reset", names).unwrap();
    assert_eq!(bench.now().history.states, usual.history.states);
}

/// Нелепое число, чужой вид значения и незнакомое имя — отказ с именем и пределами, и ни одна настройка из просьбы не меняется.
#[test]
fn a_wrong_value_changes_nothing_at_all() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let before = bench.now();
    let wrong = [
        (
            json!({ "noise.strength": 0 }),
            reasons::SETTING_OUT_OF_RANGE,
        ),
        (
            json!({ "noise.strength": 1e30 }),
            reasons::SETTING_OUT_OF_RANGE,
        ),
        (
            json!({ "noise.strength": 50.5 }),
            reasons::SETTING_WRONG_VALUE,
        ),
        (
            json!({ "noise.strength": "много" }),
            reasons::SETTING_WRONG_VALUE,
        ),
        (
            json!({ "matter.seconds": -5.5 }),
            reasons::SETTING_OUT_OF_RANGE,
        ),
        (
            json!({ "matter.seconds": null }),
            reasons::SETTING_WRONG_VALUE,
        ),
        (
            json!({ "interface.theme": "neon" }),
            reasons::SETTING_WRONG_VALUE,
        ),
        (json!({ "noise.volume": 5 }), reasons::SETTING_UNKNOWN),
        (
            json!({ "library.favorite_effects": vec!["glow"; 1001] }),
            reasons::SETTING_TOO_LARGE,
        ),
    ];
    for (value, reason) in wrong {
        let mut together = json!({ "interface.scale": "150", "noise.frames": 3 });
        let more = value.as_object().unwrap().clone();
        together.as_object_mut().unwrap().extend(more);
        let refused = refusal(set(&helper, together));
        assert_eq!(refused.reason.as_deref(), Some(reason), "{value}");
        // Присланное в отказ не попадает: он идёт и в журнал.
        assert!(!format!("{refused:?}").contains("много"));
        assert_eq!(bench.now(), before, "{value}");
    }
    let refused = refusal(set(&helper, json!({ "noise.strength": 101 })));
    assert_eq!(
        (&refused.details["least"], &refused.details["most"]),
        (&json!(1.0), &json!(100.0))
    );
    // Годное из той же просьбы проходит, а целое в дробном поле — то же число.
    set(&helper, json!({ "matter.seconds": 5, "noise.frames": 3 })).unwrap();
    assert_eq!(
        (bench.now().matter_seconds, bench.now().noise.frames),
        (5.0, 3)
    );
}

/// Версия защищает от правки вслепую: человек успел сдвинуть тот же ползунок.
#[test]
fn a_program_that_missed_a_change_is_told_so() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let seen = get(&helper, &["noise.strength"]).unwrap()["version"].clone();
    let app = bench.window.app();
    app.change_settings(|own| own.noise.strength = 60);
    let blind = json!({ "values": { "noise.strength": 10 }, "expected": seen });
    let refused = refusal(helper.act("settings.set", blind));
    assert_eq!(refused.reason.as_deref(), Some(reasons::SETTINGS_MOVED_ON));
    assert_eq!(refused.code, RefusalCode::Conflict);
    assert_eq!(refused.details["names"], json!(["noise.strength"]));
    assert_eq!(bench.now().noise.strength, 60);
    // Чего никто не трогал, меняют и по старой версии.
    let other = json!({ "values": { "noise.frames": 3 }, "expected": seen });
    helper.act("settings.set", other).unwrap();
    let version = refused.details["version"].clone();
    let informed = json!({ "values": { "noise.strength": 10 }, "expected": version });
    helper.act("settings.set", informed).unwrap();
    assert_eq!(bench.now().noise.strength, 10);
}

/// Сброс возвращает исходное названному, а соседей не трогает.
#[test]
fn a_reset_returns_the_usual_values() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let usual = WorkspaceSettings::default();
    let chosen = json!({ "noise.strength": 10, "noise.frames": 1, "motion.seconds": 2.5, "interface.theme": "light" });
    set(&helper, chosen).unwrap();
    assert_eq!(bench.now().motion_seconds, Some(2.5));
    let names = json!({ "names": ["noise.strength", "motion.seconds", "interface.theme"] });
    let told = helper.act("settings.reset", names).unwrap();
    assert_eq!(told["changed"].as_array().unwrap().len(), 3);
    bench.window.settle();
    let now = bench.now();
    assert_eq!(
        (now.noise.strength, now.noise.frames),
        (usual.noise.strength, 1)
    );
    assert_eq!(
        (now.motion_seconds, now.theme),
        (None, ThemeChoice::default())
    );
    assert_eq!(bench.window.app().applied_theme, Some(ThemeMode::Dark));
}

/// Человек ведёт ползунок: файл пишут один раз, а программе рассказывают не о каждом шаге, но последнее слово доходит.
#[test]
fn a_slider_under_the_hand_does_not_flood_anybody() {
    let (mut bench, file) = Bench::with_settings_file("");
    let (helper, _) = bench.helper_with(READS);
    helper.subscribe(&[Topic::Settings]).unwrap();
    let wait = Instant::now() + PATIENCE;
    while !std::fs::read_to_string(&file).unwrap().contains("[door]") {
        assert!(Instant::now() < wait, "дверь так и не записана");
        std::thread::sleep(Duration::from_millis(2));
    }
    let untouched = std::fs::read_to_string(&file).unwrap();
    let started = Instant::now();
    for step in 0..300_u32 {
        let strength = (step % 99 + 1) as u8;
        let app = bench.window.app();
        app.change_settings(|own| own.noise.strength = strength);
        bench.window.harness.step();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), untouched);
    }
    bench
        .window
        .app()
        .change_settings(|own| own.noise.strength = 42);
    let hand = started.elapsed();
    let mut told = 0;
    loop {
        let (version, names) = next_change(&helper);
        assert_eq!(names, ["noise.strength"]);
        told += 1;
        let now = get(&helper, &["noise.strength"]).unwrap();
        if now["version"] == version {
            assert_eq!(now["values"]["noise.strength"], 42);
            break;
        }
    }
    // Первая новость сразу, дальше не чаще четырёх в секунду, и ещё последняя.
    let most = hand.as_millis() / 250 + 2;
    assert!(told <= most, "новостей {told} за {hand:?}");
    let until = Instant::now() + PATIENCE;
    while !std::fs::read_to_string(&file)
        .unwrap()
        .contains("strength = 42")
    {
        assert!(Instant::now() < until, "файл так и не записан");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Папку видно и меняют только с правом на неё саму. Без права не показывают ни пути, ни того, что он назван.
#[test]
fn a_folder_needs_the_right_to_that_folder() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let outside = TempDir::new("settings-outside");
    let secret = outside.file("private-cache");
    let app = bench.window.app();
    app.change_settings(|own| own.storage.folder = Some(secret.clone()));
    let is_silent = |told: &str| !told.contains("private-cache");
    let told = get(&helper, &["storage.folder", "noise.strength"]).unwrap();
    assert_eq!(told["hidden"], json!(["storage.folder"]));
    assert_eq!(told["values"]["noise.strength"], 100);
    let whole = read(&helper, "settings.get", json!({})).unwrap();
    assert!(is_silent(&whole.to_string()));
    let list = read(&helper, "settings.list", json!({})).unwrap();
    assert!(is_silent(&list.to_string()));
    // Чего не видит, того и не затрёт, даже своей папкой.
    let own = bench.folder.file("fast");
    std::fs::create_dir(&own).unwrap();
    let refused = refusal(set(&helper, json!({ "storage.folder": own })));
    assert_eq!(refused.missing_right, Some(Right::WriteFiles));
    assert!(is_silent(&format!("{refused:?}")));
    // Чужую папку не назвать, а сброс места не называет вовсе.
    let app = bench.window.app();
    app.change_settings(|own| own.storage.folder = None);
    let refused = refusal(set(&helper, json!({ "storage.folder": outside.path() })));
    assert_eq!(refused.reason.as_deref(), Some(reasons::OUTSIDE_FOLDERS));
    let names = json!({ "names": ["storage.folder"] });
    let refused = refusal(helper.act("settings.reset", names));
    assert_eq!(refused.missing_right, Some(Right::WriteFiles));
    assert_eq!(bench.now().storage.folder, None);
    // Своя папка годится, и кеш, как и по просьбе человека, получает в ней свой угол.
    set(&helper, json!({ "storage.folder": own })).unwrap();
    let corner = own.canonicalize().unwrap().join("fasticreator-cache");
    assert_eq!(bench.now().storage.folder.as_deref(), Some(&*corner));
    assert!(corner.is_dir());
    let told = get(&helper, &["storage.folder"]).unwrap();
    assert_eq!(told["values"]["storage.folder"], json!(corner));
}

/// Угол для кеша внутри разрешённой папки подменили ссылкой наружу: писать туда программа не станет.
#[cfg(unix)]
#[test]
fn a_link_does_not_lead_the_cache_out_of_the_folder() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let outside = TempDir::new("settings-link-outside");
    let own = bench.folder.file("fast");
    std::fs::create_dir(&own).unwrap();
    std::os::unix::fs::symlink(outside.path(), own.join("fasticreator-cache")).unwrap();
    let refused = refusal(set(&helper, json!({ "storage.folder": own })));
    assert_eq!(refused.reason.as_deref(), Some(reasons::OUTSIDE_FOLDERS));
    assert_eq!(bench.now().storage.folder, None);
}

/// Экспорт пишет так, как просили в миг заказа. Следующий — уже по-новому, и ждать кадра окна для этого не надо.
#[test]
fn an_export_keeps_the_settings_it_was_ordered_with() {
    let mut bench = Bench::keeping_settings();
    let (helper, connector) = bench.helper_with(CHANGES);
    let access = Access {
        folders: vec![bench.folder.path().display().to_string()],
        export: Decision::Allow,
        ..Access::usual(Level::Edit)
    };
    let grants = access.grants_with(TUNES);
    let trusted = DoorAction::SetGrants { connector, grants };
    bench.window.app().door.carry_out(trusted).unwrap();
    let app = bench.window.app();
    app.replace_document(title_only(), crate::editor::DocumentOrigin::New);
    app.gets_ready_to_export();
    bench.window.settle();
    // Проект сменили у окна: программа сначала смотрит, что теперь открыто, иначе её заказ был бы о прежнем.
    helper.situation().unwrap();
    let export = |name: &str| {
        let path = bench.folder.file(name);
        helper.act("export.video", json!({ "path": path })).unwrap();
    };
    let usual = WorkspaceSettings::default().noise.look().neighbours;
    let known = WorkspaceSettings::default().render_cache.quality;
    let better = FilmQuality::High;
    assert_ne!(known, better);
    export("first.mp4");
    // Окно за всё это время не нарисовало ни кадра.
    let asked = json!({ "noise.frames": usual - 1, "render_cache.quality": better });
    set(&helper, asked).unwrap();
    export("second.mp4");
    let runner = bench.window.app().fake_exports.clone();
    let started = |count: usize, window: &mut Window| {
        let until = Instant::now() + PATIENCE;
        while runner.script().started.len() < count {
            assert!(Instant::now() < until, "экспорт не начался");
            window.settle();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    started(1, &mut bench.window);
    set(&helper, json!({ "noise.frames": usual - 2 })).unwrap();
    bench.window.settle();
    runner.send(crate::export::RunEvent::Finished);
    started(2, &mut bench.window);
    let looks: Vec<_> = runner
        .script()
        .started
        .iter()
        .map(|snapshot| (snapshot.noise().neighbours, snapshot.prepared().quality))
        .collect();
    // Чем писать недостающие кадры, решают в тот же миг.
    assert_eq!(looks, [(usual, known), (usual - 1, better)]);
}

/// Надпись, а не файл: потерянный файл остановил бы экспорт раньше помощника.
pub(super) fn title_only() -> crate::model::project::Project {
    use crate::{
        model::{
            project::{ClipSpec, Project, TrackKind},
            time::{Time, TimeRange},
        },
        test_support::DirectEdits as _,
    };
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    project
        .add_clip(track, ClipSpec::text("Title", "Title", range))
        .unwrap();
    project
}

/// Перемены чужой программы ложатся в тот же файл: комментарии человека и незнакомые ключи целы, а перезапуск их помнит.
#[test]
fn a_change_from_outside_reaches_the_file_of_the_person() {
    let text = "# моё\n[noise]\n# тихо\nstrength = 40\n[someone_else]\nkey = 1\n";
    let (mut bench, file) = Bench::with_settings_file(text);
    assert_eq!(bench.now().noise.strength, 40);
    let (helper, _) = bench.helper_with(CHANGES);
    set(
        &helper,
        json!({ "noise.strength": 25, "interface.scale": "150" }),
    )
    .unwrap();
    let until = Instant::now() + PATIENCE;
    let written = loop {
        let text = std::fs::read_to_string(&file).unwrap();
        if text.contains("strength = 25") {
            break text;
        }
        assert!(Instant::now() < until, "не записано: {text}");
        std::thread::sleep(Duration::from_millis(2));
    };
    for kept in ["# моё", "# тихо", "[someone_else]", "key = 1"] {
        assert!(written.contains(kept), "пропало «{kept}»: {written}");
    }
    let next = WorkspaceStore::at(file).load().contents.settings;
    assert_eq!((next.noise.strength, next.scale), (25, UiScale::Percent150));
}

/// Файл настроек сломан: программа узнаёт, что перемена действует, но до файла не дошла, а сам файл никто не трогает.
#[test]
fn a_damaged_file_is_named_and_left_alone() {
    let (mut bench, file) = Bench::with_settings_file("[noise]\nstrength = 40\n");
    let (helper, _) = bench.helper_with(CHANGES);
    const DAMAGED: &str = "version = 2\n[noise\nstrength = 40\n";
    std::fs::write(&file, DAMAGED).unwrap();
    let until = Instant::now() + PATIENCE;
    while get(&helper, &["noise.strength"])
        .unwrap()
        .get("trouble")
        .is_none()
    {
        assert!(Instant::now() < until, "беды так и не заметили");
        std::thread::sleep(Duration::from_millis(5));
    }
    let told = set(&helper, json!({ "noise.strength": 20 })).unwrap();
    assert_eq!(told["trouble"], reasons::SETTINGS_FILE_DAMAGED);
    assert_eq!(bench.now().noise.strength, 20, "действует и без файла");
    bench.window.app().workspace.flush();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), DAMAGED);
    // Человек видит то же самое словами.
    bench.window.settle();
    let notice = bench.window.app().state.last_notice.clone();
    assert!(notice.unwrap_or_default().contains("mistake on line 2"));
}

/// Список читают страницами, как и всё длинное.
#[test]
fn the_list_comes_in_pages_and_is_whole() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(READS);
    let whole = read(&helper, "settings.list", json!({})).unwrap();
    let whole = whole.as_array().unwrap();
    let (mut names, mut after) = (Vec::new(), None);
    loop {
        let page = helper
            .read(Read {
                query: "settings.list".to_owned(),
                input: json!({}),
                place: Place::root(VariantId(1)),
                state: Default::default(),
                at: None,
                page: Some(Page { most: 7, after }),
            })
            .unwrap();
        let items = page.items.as_array().unwrap();
        assert!(items.len() <= 7);
        names.extend(items.iter().map(|entry| entry["name"].clone()));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    let expected: Vec<_> = whole.iter().map(|entry| entry["name"].clone()).collect();
    assert_eq!(names, expected);
    assert!(names.len() > 100);
}

/// Окно второй раз не заводит памяти чужого окна: панели у каждого свои, а выбор человека общий.
#[test]
fn a_second_window_takes_the_choice_and_not_the_panels() {
    let (mut bench, file) = Bench::with_settings_file("");
    let mut second = Window::with_settings(SettingsHome::at(file));
    second.app().keep_settings().unwrap();
    let app = bench.window.app();
    app.workspace.toggle_mixer();
    app.change_settings(|own| own.theme = ThemeChoice::Light);
    let until = Instant::now() + PATIENCE;
    while second.app().applied_theme != Some(ThemeMode::Light) {
        assert!(Instant::now() < until, "выбор до второго окна не дошёл");
        second.harness.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    let memory = |workspace: &Workspace| workspace.memory().mixer_visible;
    assert!(memory(&bench.window.app().workspace));
    assert!(!memory(&second.app().workspace));
}
