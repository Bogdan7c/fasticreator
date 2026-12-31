//! Файл настроек на настоящем диске: что из него берут, чего в нём не трогают и как он переживает прежние имена и форматы.
use super::{
    SettingsHome, UiScale, WindowMemory, Workspace, WorkspaceError, WorkspaceSettings,
    WorkspaceStore, complaint_text,
    patch::{Changes, changes_between},
    registry,
    store::{Contents, FILE_NAME, Loaded, read_text},
};
use crate::{
    config::{BackgroundProgressConfig, LayoutConfig},
    preferences::tree::tree_of,
    test_support::TempDir,
    theme::ThemeChoice,
    workspace::PanelId,
};
use document::file_lock::FileLock;
use kernel::Cause;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

fn home_at(store: WorkspaceStore) -> SettingsHome {
    SettingsHome::load(store, (&BackgroundProgressConfig::default()).into())
}

/// Меняет настройку и сразу пишет файл.
fn change(home: &SettingsHome, edit: impl FnOnce(&mut WorkspaceSettings)) {
    home.change_as_owner(Cause::kernel(), &home.now(), edit);
    // Записать удаётся не всегда, и о беде здесь спрашивают хозяина.
    let _ = home.write_now();
}

fn contents(text: &str) -> Contents {
    read_text(text).unwrap()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Человек правит файл руками: рядом лежат его слова, чужие ключи и собственный порядок.
const BY_HAND: &str = "\
# Мои настройки, не трогать!
version = 2

# тёмная режет глаз
theme = \"light\" # вернуть зимой
pause_on_scrub = false

[plugin_of_a_friend]
secret = \"abc\"

[noise]
# тихий зал
strength = 40
frames = 3
";

#[test]
fn a_change_touches_one_key_and_keeps_every_word_of_the_person() {
    let directory = TempDir::new("settings-by-hand");
    let path = directory.file(FILE_NAME);
    fs::write(&path, BY_HAND).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    // Незнакомое названо, но остального не испортило.
    let Some(WorkspaceError::Skipped { unknown, .. }) = home.take_complaint() else {
        panic!("о незнакомом ключе надо сказать");
    };
    assert_eq!(unknown, ["plugin_of_a_friend"]);
    assert_eq!(home.now().noise.strength, 40);
    change(&home, |own| own.noise.strength = 55);
    assert_eq!(
        read(&path),
        BY_HAND.replace("strength = 40", "strength = 55")
    );
    // Слова за значением остаются при нём.
    change(&home, |own| own.theme = ThemeChoice::System);
    let text = read(&path);
    assert!(
        text.contains("# тёмная режет глаз\ntheme = \"system\" # вернуть зимой\n"),
        "{text}"
    );
    // Новый ключ встаёт в свой раздел, а число — в самой короткой записи.
    change(&home, |own| own.smooth_motion.cut_jump = 3.3);
    let text = read(&path);
    assert!(text.contains("[smooth_motion]\ncut_jump = 3.3\n"), "{text}");
    assert!(
        text.contains("[plugin_of_a_friend]\nsecret = \"abc\""),
        "{text}"
    );
}

/// Пока пишет другая программа, файла не трогают: дождались — накладывают своё уже на её работу.
#[test]
fn a_write_waits_for_the_other_program() {
    let directory = TempDir::new("settings-turn");
    let path = directory.file(FILE_NAME);
    fs::write(&path, BY_HAND).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    let turn = FileLock::take(&path).unwrap();
    std::thread::scope(|scope| {
        let ours = scope.spawn(|| change(&home, |own| own.noise.strength = 55));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!ours.is_finished());
        assert_eq!(read(&path), BY_HAND);
        fs::write(&path, BY_HAND.replace("frames = 3", "frames = 2")).unwrap();
        drop(turn);
    });
    let written = BY_HAND.replace("strength = 40", "strength = 55");
    assert_eq!(read(&path), written.replace("frames = 3", "frames = 2"));
    assert_eq!(home.now().noise.frames, 2);
}

/// Редактор текста замков не знает и сохранил своё, пока программа считала. Его работа остаётся, а наша перемена ложится поверх.
#[test]
fn a_save_in_the_middle_of_a_write_is_not_lost() {
    let directory = TempDir::new("settings-middle");
    let path = directory.file(FILE_NAME);
    let store = WorkspaceStore::at(path.clone());
    let quiet = {
        let mut settings = WorkspaceSettings::default();
        settings.noise.strength = 55;
        settings
    };
    let trees = (registry::usual(), &tree_of(&quiet));
    let changes = changes_between(registry::settings(), trees, registry::usual());
    // Файла ещё не было, поэтому программа собирает новый целиком, и в этот миг человек кладёт на его место свой.
    let whole = || {
        fs::write(&path, BY_HAND).unwrap();
        Changes::new()
    };
    let written = store
        .change(&changes, &serde_json::Value::Null, whole)
        .unwrap();
    assert_eq!(
        read(&path),
        BY_HAND.replace("strength = 40", "strength = 55")
    );
    assert!(written.found.is_some());
}

/// Настройки, которых мы сами уже не прочли бы, не пишут: следующий запуск начался бы с исходных.
#[test]
fn settings_never_grow_past_what_can_be_read() {
    let directory = TempDir::new("workspace-full");
    let path = directory.file(FILE_NAME);
    let edge = usize::try_from(crate::personal_file::LARGEST_FILE).unwrap();
    let mut text = BY_HAND.to_owned();
    text.push_str("# ");
    text.push_str(&"x".repeat(edge - text.len()));
    fs::write(&path, &text).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    assert_eq!(home.now().noise.strength, 40);
    // Числу нужна ещё одна цифра, а места ей уже нет.
    change(&home, |own| own.noise.strength = 100);
    let refused = home.write_now();
    assert!(
        matches!(&refused, Err(WorkspaceError::Write { kind, .. }) if *kind == std::io::ErrorKind::FileTooLarge),
        "{refused:?}"
    );
    assert!(complaint_text(&refused.unwrap_err()).contains("too large"));
    assert!(read(&path) == text, "файл тронут");
}

/// Редактор текста сохраняет файл вплотную за нашей записью. Приметы, которые мы запомнили, обязаны быть приметами своего файла: принятый
/// за своё чужой файл уже никто не прочёл бы. А когда рядом никто не пишет, приметы известны: иначе каждая своя запись читалась бы заново.
#[test]
fn a_foreign_file_is_never_taken_for_our_own() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    /// Этого значения мы сами не пишем.
    const THEIRS: &str = "strength = 40";
    /// Сколько раз сосед пишет вдогонку. Попадает он каждый раз в другое место нашей записи.
    const ROUNDS: u8 = 200;
    let directory = TempDir::new("workspace-foreign-stamp");
    let path = directory.file(FILE_NAME);
    fs::write(&path, BY_HAND).unwrap();
    let store = WorkspaceStore::at(path.clone());
    let write = |round: u8| {
        let mut other = WorkspaceSettings::default();
        other.noise.strength = round % 30 + 1;
        let trees = (registry::usual(), &tree_of(&other));
        let changes = changes_between(registry::settings(), trees, registry::usual());
        store.change(&changes, &serde_json::Value::Null, Changes::new)
    };
    let is_over = AtomicBool::new(false);
    // Соседу говорят, когда ждать нашей записи, а он отвечает, что написал своё. Часов здесь нет: на занятой машине круг идёт дольше, а
    // проверяет то же самое.
    let (order, ordered) = mpsc::channel::<()>();
    let (report, written) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let (path, is_over) = (&path, &is_over);
        scope.spawn(move || {
            let is_ours = || fs::read_to_string(path).is_ok_and(|text| !text.contains(THEIRS));
            for () in ordered {
                // Увидел нашу запись — тут же поверх неё своя.
                while !is_ours() {
                    if is_over.load(Ordering::Acquire) {
                        return;
                    }
                }
                fs::write(path, BY_HAND).unwrap();
                report.send(()).unwrap();
            }
        });
        // Упавшая проверка отпускает соседа: иначе он ждал бы нашей записи вечно.
        let _release = Release(is_over);
        for round in 0..ROUNDS {
            order.send(()).unwrap();
            let ours = write(round).unwrap();
            written.recv().unwrap();
            assert!(read(path).contains(THEIRS));
            let now = store.stamp();
            assert!(ours.stamp.is_none() || ours.stamp != now, "{round}: чужое");
            // Сосед ждёт следующего слова, и теперь пишем мы одни.
            let ours = write(round).unwrap();
            assert!(ours.stamp.is_some(), "{round}: приметы неизвестны");
            assert_eq!(ours.stamp, store.stamp(), "{round}");
            fs::write(path, BY_HAND).unwrap();
        }
        // Больше слов не будет, и сосед кончает.
        drop(order);
    });
}

/// Говорит соседнему потоку, что ждать больше нечего, как бы проверка ни кончилась.
struct Release<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Ключ, который уже стоит в файле, при возврате к исходному меняется на месте: слова рядом с ним остаются о нём. А нового ключа
/// ради исходного значения не заводят.
#[test]
fn a_usual_value_changes_its_key_in_place_and_brings_no_new_one() {
    let directory = TempDir::new("settings-usual");
    let path = directory.file(FILE_NAME);
    fs::write(&path, BY_HAND).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    let usual = WorkspaceSettings::default();
    change(&home, |own| own.matter_seconds = 7.0);
    let before = read(&path);
    assert!(before.contains("matter_seconds = 7"), "{before}");
    change(&home, |own| {
        own.pause_on_scrub = usual.pause_on_scrub;
        own.noise = usual.noise;
        own.theme = usual.theme;
        own.matter_seconds = usual.matter_seconds;
        own.keep_music = usual.keep_music;
    });
    let expected = before
        .replace("theme = \"light\"", "theme = \"dark\"")
        .replace("pause_on_scrub = false", "pause_on_scrub = true")
        .replace("strength = 40", "strength = 100")
        .replace("frames = 3", &format!("frames = {}", usual.noise.frames))
        .replace(
            "matter_seconds = 7",
            &format!("matter_seconds = {}", usual.matter_seconds),
        );
    assert_eq!(read(&path), expected);
}

/// Ключ, которого не стало совсем, уносит только себя.
#[test]
fn words_about_a_key_that_is_gone_stay_in_the_file() {
    let directory = TempDir::new("settings-gone");
    let path = directory.file(FILE_NAME);
    let text = "version = 2\n[storage]\n# быстрый диск\nfolder = \"/fast\"\nlimit_gb = 20\n";
    fs::write(&path, text).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    change(&home, |own| own.storage.folder = None);
    let text = read(&path);
    assert_eq!(
        text,
        "version = 2\n[storage]\n# быстрый диск\nlimit_gb = 20\n"
    );
}

#[test]
fn a_new_file_explains_itself_and_holds_only_what_was_chosen() {
    let directory = TempDir::new("settings-new");
    let path = directory.file("deep/inside/workspace.toml");
    let home = home_at(WorkspaceStore::at(path.clone()));
    assert_eq!(home.take_complaint(), None, "первый запуск — не беда");
    change(&home, |own| own.scale = UiScale::Percent125);
    let text = read(&path);
    assert!(text.starts_with("# Настройки Fasticreator"), "{text}");
    let keys: Vec<_> = text.lines().filter(|line| line.contains('=')).collect();
    assert_eq!(keys, ["version = 2", "scale = \"125\""]);
}

/// Всё, что бывает в настройках, проходит через файл и возвращается тем же.
#[test]
fn every_setting_survives_the_file() {
    let directory = TempDir::new("settings-round-trip");
    let path = directory.file(FILE_NAME);
    let home = home_at(WorkspaceStore::at(path.clone()));
    let mut expected = WorkspaceSettings::default();
    for setting in registry::settings() {
        let mut tree = tree_of(&expected);
        let Some(other) = another(setting, setting.value_in(&tree)) else {
            continue;
        };
        crate::preferences::tree::put(&mut tree, &setting.key.0, other);
        expected = crate::preferences::tree::settings_of(&tree).unwrap();
    }
    let changed = changes_between(
        registry::settings(),
        (registry::usual(), &tree_of(&expected)),
        registry::usual(),
    );
    assert!(changed.len() > 90, "проверка выродилась: {}", changed.len());
    change(&home, |own| *own = expected.clone());
    let text = read(&path);
    assert_eq!(contents(&text).skipped, None, "{text}");
    assert_eq!(contents(&text).settings, expected);
    assert_eq!(*home_at(WorkspaceStore::at(path)).now(), expected);
}

/// Другое годное значение той же настройки. `None` — придумать не из чего.
fn another(setting: &registry::Setting, now: &serde_json::Value) -> Option<serde_json::Value> {
    use crate::preferences::kind::Kind;
    use serde_json::Value;
    fn of(kind: &Kind, now: &Value) -> Option<Value> {
        match kind {
            Kind::Flag => Some((now != &Value::Bool(true)).into()),
            Kind::Whole { .. } | Kind::Number => {
                Some(now.as_f64().map_or(7.0.into(), |now| (now + 1.0).into()))
            }
            Kind::Text => Some("other".into()),
            Kind::OneOf(words) => {
                let plain = words.iter().filter(|(_, carried)| carried.is_none());
                let mut plain = plain.map(|(word, _)| Value::from(*word));
                plain.find(|word| word != now)
            }
            Kind::Maybe(of_what) => of(of_what, now),
            _ => None,
        }
    }
    let whole = |value: Value| match value.as_f64() {
        Some(number) if !setting.field.accepts(&value) => Value::from(number as i64),
        _ => value,
    };
    let other = whole(of(&setting.field.kind(), now)?);
    let other = setting.held(other);
    (setting.field.accepts(&other) && !setting.is_closed()).then_some(other)
}

/// Одна опечатка не отменяет остального файла.
#[test]
fn a_wrong_value_is_skipped_by_name() {
    let text = "version = 2\nscale = \"сто двадцать пять\"\ninspector_width = 0.0\npause_on_scrub = false\n\
                [proxies]\nheavy_percent = \"много\"\ndivisor = 4\n[door]\nweb = true\nport = \"тот\"\n";
    let read = contents(text);
    assert!(!read.settings.pause_on_scrub);
    assert_eq!(read.settings.proxies.divisor, 4);
    assert_eq!(read.settings.scale, UiScale::System);
    // Закрытый раздел разбирают так же, ключ за ключом.
    assert!(read.settings.door.web);
    assert_eq!(read.memory.inspector_width, None);
    let Some(WorkspaceError::Skipped {
        impossible,
        unknown,
    }) = read.skipped
    else {
        panic!("пропущенное надо назвать");
    };
    assert_eq!(unknown, Vec::<String>::new());
    let expected = [
        "scale",
        "door.port",
        "proxies.heavy_percent",
        "inspector_width",
    ];
    assert_eq!(impossible, expected);
}

#[test]
fn a_silly_number_meets_its_limit() {
    let text = "version = 2\n[proxies]\nheavy_percent = 900\n[noise]\nstrength = -5\n";
    // Отрицательное в поле без знака — тоже число за краем, а не опечатка.
    let read = contents(text);
    assert_eq!(read.skipped, None);
    assert_eq!(read.settings.proxies.heavy_percent, 100);
    assert_eq!(read.settings.noise.strength, 1);
}

/// Файл, который не разобрать или который записала более новая программа, остаётся байт в байт, а перемены живут в памяти.
#[test]
fn a_file_we_do_not_understand_is_never_rewritten() {
    for (text, is_expected) in [
        (
            "version = \nscale = \"125\"",
            (|error| matches!(error, WorkspaceError::Malformed { line: 1, .. }))
                as fn(&WorkspaceError) -> bool,
        ),
        ("version = 99\nscale = \"125\"\n", |error| {
            matches!(error, WorkspaceError::UnsupportedVersion { found: 99, .. })
        }),
        // Чужой TOML, который назвали по ошибке.
        ("[package]\nname = \"other\"\n", |error| {
            matches!(error, WorkspaceError::Malformed { .. })
        }),
    ] {
        let directory = TempDir::new("settings-damaged");
        let path = directory.file(FILE_NAME);
        fs::write(&path, text).unwrap();
        let home = home_at(WorkspaceStore::at(path.clone()));
        assert_eq!(*home.now(), WorkspaceSettings::default());
        assert!(
            home.take_complaint()
                .is_some_and(|error| is_expected(&error))
        );
        assert_eq!(home.take_complaint(), None, "об одном и том же говорят раз");
        change(&home, |own| own.pause_on_scrub = false);
        assert_eq!(read(&path), text);
        assert!(!home.now().pause_on_scrub);
        assert!(home.seen().trouble.is_some_and(|error| is_expected(&error)));
        // Починили — перемена легла поверх починенного.
        fs::write(&path, "version = 2\nscale = \"125\"\n").unwrap();
        home.write_now().unwrap();
        let found = contents(&read(&path)).settings;
        assert_eq!(
            (found.scale, found.pause_on_scrub),
            (UiScale::Percent125, false)
        );
        assert_eq!(home.now().scale, UiScale::Percent125, "и чужое подхвачено");
    }
}

#[test]
fn a_disk_that_refuses_is_told_about() {
    let directory = TempDir::new("settings-no-folder");
    // Файл там, где ожидается папка.
    let blocker = directory.file("blocker");
    fs::write(&blocker, b"not a directory").unwrap();
    let home = home_at(WorkspaceStore::at(blocker.join(FILE_NAME)));
    drop(home.take_complaint());
    change(&home, |own| own.pause_on_scrub = false);
    let told = home.take_complaint();
    assert!(
        matches!(told, Some(WorkspaceError::Write { .. })),
        "{told:?}"
    );
}

/// Настройки часто держат в своей папке, а на место кладут ссылку.
#[cfg(unix)]
#[test]
fn a_link_to_the_file_stays_a_link() {
    let directory = TempDir::new("settings-link");
    let (real, link) = (directory.file("dotfiles.toml"), directory.file(FILE_NAME));
    fs::write(&real, "version = 2\n").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let home = home_at(WorkspaceStore::at(link.clone()));
    change(&home, |own| own.pause_on_scrub = false);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert!(read(&real).contains("pause_on_scrub = false"));
}

/// Память окна лежит в том же файле под прежними именами и переживает перезапуск.
#[test]
fn the_memory_of_the_window_shares_the_file() {
    let directory = TempDir::new("settings-memory");
    let path = directory.file(FILE_NAME);
    let text = "version = 2\nlibrary_width = 404.0\n[recent]\nkeep = 3\nfiles = [\"/films/a.fcreator\"]\n\
                [notes]\ngrid = \"sixteenth\"\nnew_clip_bars = 8\n[scopes]\nopen = true\n";
    fs::write(&path, text).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    assert_eq!(home.take_complaint(), None);
    let mut window = Workspace::new(home.clone());
    assert_eq!(window.memory().library_width, Some(404.0));
    assert_eq!(window.recent_projects().len(), 1);
    assert_eq!(window.settings().notes.new_clip_bars, 8);
    assert!(window.memory().scopes.open);
    window.remember_project(Path::new("/films/b.fcreator"));
    window.toggle_mixer();
    change(&home, |own| own.notes.new_clip_bars = 2);
    let next = Workspace::new(home_at(WorkspaceStore::at(path)));
    assert_eq!(next.memory(), window.memory());
    assert_eq!(next.recent_projects()[0], Path::new("/films/b.fcreator"));
    assert_eq!(next.settings().notes.new_clip_bars, 2);
}

// Прежний формат и прежнее имя программы.

const FORMER_FORMAT: &str = "\
version = 1
scale = \"125\"
library_width = 520.0
library_visible = false
inspector_width = 0.0
timeline_height = 268.0
pause_on_scrub = false
";

/// Первый формат хранил размеры панелей всегда, и выбор человека в них не отличить от исходного: берут всё остальное.
#[test]
fn the_first_format_keeps_choices_and_drops_pixel_sizes() {
    let directory = TempDir::new("settings-first-format");
    let path = directory.file(FILE_NAME);
    fs::write(&path, FORMER_FORMAT).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    assert_eq!(home.take_complaint(), None, "переход не ругается на файл");
    let mut window = Workspace::new(home);
    let expected = WindowMemory {
        library_visible: false,
        ..WindowMemory::default()
    };
    assert_eq!(*window.memory(), expected);
    assert_eq!(window.settings().scale, UiScale::Percent125);
    // Человек двигает таймлайн: с этого мига размер его.
    let plan = window.plan(egui::Vec2::new(1360.0, 780.0), &LayoutConfig::default());
    window.observe_size(PanelId::Timeline, plan.sizes.timeline + 40.0, &plan);
    window.flush();
    let text = read(&path);
    assert!(
        text.contains("version = 2") && text.contains("timeline_height"),
        "{text}"
    );
    assert!(
        !text.contains("library_width") && !text.contains("inspector_width"),
        "{text}"
    );
    assert!(text.contains("pause_on_scrub = false"), "{text}");
}

fn former_path(directory: &TempDir) -> PathBuf {
    directory.file(&format!("opencut/{FILE_NAME}"))
}

fn write_former(directory: &TempDir, text: &str) {
    let path = former_path(directory);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn settings_of_the_former_name_move_and_the_old_file_stays() {
    let directory = TempDir::new("settings-former-name");
    let text = "version = 2\nscale = \"125\"\nlibrary_visible = false\n";
    write_former(&directory, text);
    let home = home_at(WorkspaceStore::in_config_directory(
        directory.path().to_owned(),
    ));
    assert_eq!(home.now().scale, UiScale::Percent125);
    change(&home, |own| own.pause_on_scrub = false);
    // Новый файл собран целиком: из старого читать больше нечего.
    let moved = directory.file(&format!("fasticreator/{FILE_NAME}"));
    let moved = contents(&read(&moved));
    assert_eq!(moved.settings, *home.now());
    assert!(!moved.memory.library_visible);
    assert_eq!(read(&former_path(&directory)), text);
}

#[test]
fn a_file_under_the_new_name_wins_even_when_it_is_broken() {
    let directory = TempDir::new("settings-new-name-wins");
    write_former(&directory, "version = 2\nscale = \"125\"\n");
    let current = directory.file(&format!("fasticreator/{FILE_NAME}"));
    fs::create_dir_all(current.parent().unwrap()).unwrap();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    fs::write(&current, "version = 2\nscale = \"150\"\n").unwrap();
    assert_eq!(store.load().contents.settings.scale, UiScale::Percent150);
    fs::write(&current, "version = [").unwrap();
    let Loaded { trouble, .. } = store.load();
    assert!(matches!(trouble, Some(WorkspaceError::Malformed { .. })));
}

#[test]
fn a_former_file_that_cannot_be_read_is_named() {
    let directory = TempDir::new("settings-former-unreadable");
    let path = former_path(&directory);
    fs::create_dir_all(&path).unwrap();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    let trouble = store.load().trouble;
    assert!(
        matches!(&trouble, Some(WorkspaceError::Read { path: found, .. }) if *found == path),
        "{trouble:?}"
    );
}

#[test]
fn looking_for_settings_creates_nothing_and_a_named_file_has_no_neighbours() {
    let directory = TempDir::new("settings-absent");
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    assert_eq!(store.load(), Loaded::default());
    assert!(directory.entries().is_empty());
    write_former(&directory, "version = 2\nscale = \"125\"\n");
    let named = directory.file(&format!("fasticreator/{FILE_NAME}"));
    assert_eq!(WorkspaceStore::at(named).load(), Loaded::default());
}

/// Файл настроек — ссылка в папку, которой сейчас нет: диск не подключён. Ссылку файлом не подменяют, об этом говорят, а вернулась
/// папка — перемена ложится в настоящий файл.
#[cfg(unix)]
#[test]
fn a_link_to_a_missing_file_is_never_replaced() {
    let directory = TempDir::new("settings-lost-link");
    let (path, real) = (
        directory.file(FILE_NAME),
        directory.file("dotfiles/real.toml"),
    );
    std::os::unix::fs::symlink(&real, &path).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    let complaint = home.take_complaint().expect("о пропаже говорят сразу");
    assert!(
        complaint_text(&complaint).contains("real.toml"),
        "{complaint:?}"
    );
    change(&home, |own| own.noise.strength = 55);
    assert!(path.symlink_metadata().unwrap().is_symlink());
    assert!(!real.exists(), "и папку на том конце не заводят");
    assert!(home.seen().trouble.is_some());

    fs::create_dir(real.parent().unwrap()).unwrap();
    fs::write(&real, BY_HAND).unwrap();
    home.write_now().unwrap();
    assert_eq!(
        read(&real),
        BY_HAND.replace("strength = 40", "strength = 55")
    );
    assert!(path.symlink_metadata().unwrap().is_symlink());
    assert_eq!(home.seen().trouble, None);
}

/// Человек писал и возле размеров панелей, которых новый формат не берёт: слова остаются в файле.
#[test]
fn words_about_former_sizes_survive_the_new_format() {
    let directory = TempDir::new("settings-former-words");
    let path = directory.file(FILE_NAME);
    let text = "version = 1\n# узкая библиотека\nlibrary_width = 200.0 # для ноутбука\n\
                pause_on_scrub = false\ntimeline_height = 268.0 # низкий\n";
    fs::write(&path, text).unwrap();
    let home = home_at(WorkspaceStore::at(path.clone()));
    change(&home, |own| own.noise.strength = 55);
    let text = read(&path);
    assert!(!text.contains("library_width = "), "{text}");
    for words in ["# узкая библиотека", "# для ноутбука", "# низкий"]
    {
        assert!(text.contains(words), "пропало «{words}»: {text}");
    }
}
