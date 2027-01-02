//! Проверка проверок: в копию репозитория вносится поломка, и проверка обязана её назвать. Здесь поломки, которые видят
//! правила архитектуры без сборки; те, что видит только собранный код, — в [`mutants`]. Копия без поломок обязана быть
//! зелёной, иначе красное ничего не доказывает. Запускатель тестов и чистоту дерева проверяют тесты самого `xtask`: они
//! идут следом. Что переименованная кнопка и переставленная панель не ломают программу, доказывают тесты `ux` стенда в
//! полном прогоне; что они не пропали, стережёт правило `mandatory`.

mod matrix;

use crate::{
    architecture::{self, Lockfile},
    check::cargo,
    mutants,
    tree::git,
};
use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Что копируется: код, списки и договоры ядра. Договоры берут целиком: с ними сверяют свои слова и проверки самого приложения, и без любого из них оно не соберётся. Остальная документация и эталоны
/// правилам не нужны.
const COPIED_FOLDERS: &[&str] = &[
    "src",
    "crates",
    "tests",
    "xtask",
    "examples",
    ".cargo",
    ".github/workflows",
    "docs/core",
    "tools",
];
const EXCEPTIONS: &str = architecture::ratchet::EXCEPTIONS;
const IGNORED: &str = architecture::ignored::LIST;

pub enum Change {
    Append(&'static str, &'static str),
    /// Вставить строку после первой строки, равной заданной.
    After(&'static str, &'static str, &'static str),
    /// Удалить первую строку списка, которая не комментарий.
    DropEntry(&'static str),
    /// Переименовать всюду в файле.
    Rename(&'static str, &'static str, &'static str),
}

struct Case {
    title: &'static str,
    changes: &'static [Change],
    /// Что обязано прозвучать; пусто — проверка обязана остаться зелёной.
    expected: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        title: "копия без поломок",
        changes: &[],
        expected: &[],
    },
    Case {
        title: "обход в комментарии и в тестовом коде не считается",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n// self.controller.apply(command); use egui::Vec2;\n#[cfg(test)]\nfn probe() { use crate::app::EditorApp; }\n",
        )],
        expected: &[],
    },
    Case {
        title: "в стенде забыли задержку с пометкой отладки",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n#[cfg(test)]\nfn wait() {} /\u{2f} ПРОБА\n",
        )],
        expected: &["забытое после отладки: ПРОБА"],
    },
    Case {
        title: "новая запрещённая зависимость крейта",
        changes: &[Change::After(
            "crates/property/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | property | egui"],
    },
    Case {
        title: "крейт без правил зависимостей",
        // Крейт по пути внутри репозитория сам становится членом workspace.
        changes: &[
            Change::Append(
                "crates/unlisted/Cargo.toml",
                "[package]\nname = \"unlisted\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
            ),
            Change::Append("crates/unlisted/src/lib.rs", "\n"),
            Change::Append(
                "crates/property/Cargo.toml",
                "\n[dev-dependencies]\nunlisted = { path = \"../unlisted\" }\n",
            ),
        ],
        expected: &["у крейта `unlisted` нет правил"],
    },
    Case {
        title: "окно завело себе второй документ",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(own: &mut crate::editor::EditorController) { own.undo(); }\n",
        )],
        expected: &["новое нарушение: bypass | src/app/preview.rs | EditorController"],
    },
    Case {
        title: "дверь программы правит документ мимо ядра",
        changes: &[Change::Append(
            "src/session/door/view.rs",
            "\nfn probe(own: &mut crate::editor::EditorController) { own.undo(); }\n",
        )],
        expected: &["новое нарушение: bypass | src/session/door/view.rs | EditorController"],
    },
    Case {
        title: "копии читают мимо двери к диску, и перебор сбоев этого не увидит",
        changes: &[Change::Append(
            "src/session/project/places/notes.rs",
            "\nfn probe(note: &Path) -> bool { note.exists() && std::fs::read(note).is_ok() }\n",
        )],
        expected: &[
            "«fs::read(» идёт к диску мимо двери",
            "«.exists()» идёт к диску мимо двери",
        ],
    },
    Case {
        title: "из полной проверки выпал шаг",
        changes: &[Change::Rename(
            "xtask/src/check.rs",
            "    selftest::run(root)?;\n",
            "",
        )],
        expected: &["fn whole: пропала обязательная проверка `selftest::run(root)?;`"],
    },
    Case {
        title: "шаг полной проверки закомментирован",
        changes: &[Change::Rename(
            "xtask/src/check.rs",
            "    language::run(root, Purpose::Compare)?;\n    let lint",
            "    // language::run(root, Purpose::Compare)?;\n    let lint",
        )],
        expected: &[
            "fn whole: пропала обязательная проверка `language::run(root, Purpose::Compare)?;`",
        ],
    },
    Case {
        title: "CI перестал гонять проверку проверок",
        changes: &[Change::Rename(
            ".github/workflows/checks.yml",
            "      - run: cargo xtask selftest\n",
            "",
        )],
        expected: &["пропала обязательная проверка `run: cargo xtask selftest`"],
    },
    Case {
        title: "пропал тест о том, что переименованная кнопка не ломает программу",
        changes: &[Change::Rename(
            "src/app/equivalence_tests/ux.rs",
            "fn a_renamed_button_does_not_break_the_program()",
            "fn gone()",
        )],
        expected: &[
            "пропала обязательная проверка `fn a_renamed_button_does_not_break_the_program()`",
        ],
    },
    Case {
        title: "переименованная кнопка правилам не поломка",
        changes: &[Change::Rename(
            "src/ui/timeline/notes/header.rs",
            "\"Pattern name\"",
            "\"Name of the pattern\"",
        )],
        expected: &[],
    },
    Case {
        title: "двойной щелчок спрашивают у egui мимо своего счёта",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(tile: &egui::Response) -> bool {\n    tile.double_clicked() || egui::Response::triple_clicked(tile)\n}\n",
        )],
        expected: &[
            "новое нарушение: bypass | src/app/preview.rs | double_clicked",
            "новое нарушение: bypass | src/app/preview.rs | triple_clicked",
        ],
    },
    Case {
        title: "настройки и полки меняют мимо их столов",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(app: &mut EditorApp) {\n    app.settings.change_as_owner(patch);\n    \
             app.shelves.home().ask_as_owner(deed);\n}\n",
        )],
        expected: &[
            "новое нарушение: bypass | src/app/preview.rs | change_as_owner",
            "новое нарушение: bypass | src/app/preview.rs | ask_as_owner",
        ],
    },
    Case {
        title: "папку полки открывают мимо её хозяина",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(templates: &mut crate::template_shelf::TemplateFolder, fonts: crate::font_shelf::FontFolder) {\n    \
             crate::effect_library::put_effect_folder(home, id, files);\n}\n",
        )],
        expected: &[
            "новое нарушение: bypass | src/app/preview.rs | TemplateFolder",
            "новое нарушение: bypass | src/app/preview.rs | FontFolder",
            "новое нарушение: bypass | src/app/preview.rs | put_effect_folder",
        ],
    },
    Case {
        title: "новая запись личного файла сразу под охраной",
        changes: &[
            Change::Append("src/personal_file.rs", "\npub fn selftest_write() {}\n"),
            Change::Append(
                "src/app/preview.rs",
                "\nfn probe() { crate::personal_file::selftest_write(); }\n",
            ),
        ],
        expected: &["новое нарушение: bypass | src/app/preview.rs | personal_file"],
    },
    Case {
        title: "сказать, как быть с занятым именем, вправе и окно",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(_: crate::personal_file::IfTaken) {}\n",
        )],
        expected: &[],
    },
    Case {
        title: "переименованный метод не выключает правило",
        changes: &[
            Change::Rename("src/shelves/home.rs", "ask_as_owner", "ask_as_person"),
            Change::Rename("src/app/shelf_desk.rs", "ask_as_owner", "ask_as_person"),
        ],
        expected: &["ask_as_owner больше никто не зовёт"],
    },
    Case {
        title: "рабочий код после тестового `const fn`",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\nstruct Probe;\nimpl Probe {\n    #[cfg(test)]\n    const fn absent() {}\n    \
             fn follow(app: &mut App) { app.settings.change_as_owner(patch); }\n}\n",
        )],
        expected: &["bypass | crates/document/src/model/ids.rs | change_as_owner"],
    },
    Case {
        title: "корень программы звёздочкой",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse super::*;\nfn probe(_: app::EditorApp) {}\n",
        )],
        expected: &["новое нарушение: direction | src/personal_home.rs | crate"],
    },
    Case {
        title: "записанный обход стал повторяться",
        changes: &[
            Change::Append(
                EXCEPTIONS,
                "\nbypass | src/app/preview.rs | change_as_owner | 1 | CORE-04 | проверка проверок\n",
            ),
            Change::Append(
                "src/app/preview.rs",
                "\nfn once(app: &mut EditorApp) { app.settings.change_as_owner(patch); }\n\
                 fn again(app: &mut EditorApp) { app.settings.change_as_owner(patch); }\n",
            ),
        ],
        expected: &["стало 2 вместо 1"],
    },
    Case {
        title: "нижний модуль называет приложение",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nfn probe() -> Option<crate::app::EditorApp> { None }\n",
        )],
        expected: &["новое нарушение: direction | src/personal_home.rs | app"],
    },
    Case {
        title: "модель называет команды",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\nfn probe() -> Option<crate::editor::EditorCommand> { None }\n",
        )],
        expected: &["новое нарушение: direction | crates/document/src/model/ids.rs | editor"],
    },
    Case {
        title: "средства тестов документа рабочим кодом не считаются",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n#[cfg(any(test, feature = \"test-support\"))]\nfn probe() -> Option<crate::editor::EditorCommand> { None }\n",
        )],
        expected: &[],
    },
    Case {
        title: "окно в документе",
        changes: &[Change::After(
            "crates/document/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | document | egui"],
    },
    Case {
        title: "движок в документе",
        changes: &[Change::After(
            "crates/document/Cargo.toml",
            "[dependencies]",
            "physics = { path = \"../physics\" }",
        )],
        expected: &["новое нарушение: crate | document | physics"],
    },
    Case {
        title: "окно в движке",
        changes: &[Change::After(
            "crates/engine/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | engine | egui"],
    },
    Case {
        title: "нижний модуль движка называет верхний и правит настройки окна",
        changes: &[Change::Append(
            "crates/engine/src/cache_folder.rs",
            "\nfn probe(app: &mut App) -> Option<crate::export::ExportJobId> { app.settings.change_as_owner(patch); None }\n",
        )],
        expected: &[
            "новое нарушение: direction | crates/engine/src/cache_folder.rs | export",
            "bypass | crates/engine/src/cache_folder.rs | change_as_owner",
        ],
    },
    Case {
        title: "нижний модуль программы называет движок",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse crate::{engine::plan::PlaybackPlan, media::MediaPath};\n",
        )],
        expected: &[
            "новое нарушение: direction | src/personal_home.rs | engine",
            "новое нарушение: direction | src/personal_home.rs | media",
        ],
    },
    Case {
        title: "окно в модуле будущего ядра",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse egui::Vec2;\n",
        )],
        expected: &["новое нарушение: extern | src/personal_home.rs | egui"],
    },
    Case {
        title: "состояние окна, о котором программы не спросить и причина не названа",
        changes: &[Change::Append(
            "docs/core/coverage/timeline.jsonl",
            "{\"id\": \"timeline.probe\", \"kind\": \"session\", \"adapters\": {}, \"notes\": \"\"}\n",
        )],
        expected: &["timeline.probe: состояние окна без просьбы и без причины"],
    },
    Case {
        title: "лишний выключенный тест",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n#[cfg(test)]\nmod probe {\n    #[test]\n    #[ignore = \"проверка проверок\"]\n    fn switched_off() {}\n}\n",
        )],
        expected: &[
            "новый выключенный тест: crates/document/src/model/ids.rs::probe::switched_off",
        ],
    },
    Case {
        title: "новая служба в окне: свой поток, опрос по таймеру, свой исполнитель и просьба, ответа на которую ждут в кадре",
        changes: &[
            Change::Append(
                "src/app/preview.rs",
                "\nfn probe() { std::thread::Builder::new(); }\n\
                 fn asks(app: &EditorApp, context: &egui::Context) {\n    \
                 context.request_repaint_after(app.config.background.tracking_interval);\n}\n\
                 fn later(app: &EditorApp) -> Duration {\n    \
                 let pace = &app.config.background;\n    pace.tracking_interval\n}\n\
                 fn again(context: &egui::Context) { context.request_repaint_after(ASKED_EVERY); }\n\
                 fn waits(app: &EditorApp, action: Action) {\n    \
                 app.session.handle(app.link, RequestId(0), Request::Act(action));\n}\n",
            ),
            Change::Append(
                "src/app/services.rs",
                "\nstruct Probe { counting: Box<dyn BeatCounting> }\n",
            ),
        ],
        expected: &[
            "новое нарушение: service | src/app/preview.rs | thread",
            "новое нарушение: service | src/app/preview.rs | background.tracking_interval",
            "новое нарушение: service | src/app/preview.rs | config.background",
            "новое нарушение: service | src/app/preview.rs | request_repaint_after(ASKED_EVERY)",
            "новое нарушение: service | src/app/preview.rs | Request::Act",
            "новое нарушение: service | src/app/services.rs | dyn BeatCounting",
        ],
    },
    Case {
        title: "кадр окна взялся двигать ещё одно дело: у свёрнутого оно встанет",
        changes: &[Change::After(
            "src/app/mod.rs",
            "        self.tell_screen();",
            "        self.push_work_forward();",
        )],
        expected: &["compose_content зовёт `push_work_forward`"],
    },
    Case {
        title: "проверка запускает программу в настоящих папках человека",
        changes: &[Change::Append(
            "src/app/clock_tests.rs",
            "\nfn another() { std::process::Command::new(std::env::current_exe().unwrap()); }\n",
        )],
        expected: &["не селит её в папке проверки"],
    },
    Case {
        title: "служба, которая ходит на диск мимо инструментов",
        changes: &[Change::Append(
            "src/session/services/relink.rs",
            "\nfn probe(path: &str) -> bool { std::fs::metadata(path).is_ok() }\n",
        )],
        expected: &["новое нарушение: service | src/session/services/relink.rs | fs"],
    },
    Case {
        title: "служба смотрит на диск, пока решает, чего ей не хватает: зависший остановил бы всех",
        changes: &[Change::Append(
            "src/session/services/relink.rs",
            "\nfn wanted(path: &std::path::Path) -> bool { path.exists() }\n",
        )],
        expected: &["новое нарушение: service | src/session/services/relink.rs | exists"],
    },
    Case {
        title: "снимок двери для кадра читает диск: замолчавшая сетевая папка заморозила бы окно",
        changes: &[Change::Append(
            "src/session/door/view.rs",
            "\nfn probe(folder: &std::path::Path) { drop(kernel::RealPath::find(&kernel::DiskFiles, folder)); }\n",
        )],
        expected: &["новое нарушение: service | src/session/door/view.rs | DiskFiles"],
    },
    Case {
        title: "допуск читает папки программ под замком, которого ждёт кадр",
        changes: &[Change::Append(
            "src/session/door/admission.rs",
            "\nfn probe(folder: &std::path::Path) { drop(kernel::RealPath::find(&kernel::DiskFiles, folder)); }\n",
        )],
        expected: &["новое нарушение: service | src/session/door/admission.rs | DiskFiles"],
    },
    Case {
        title: "служба сама соглашается заменить чужой файл",
        changes: &[Change::Append(
            "src/session/services/relink.rs",
            "\nfn probe(path: &std::path::Path) { drop(FileSeen::agreed_by_person(path)); }\n",
        )],
        expected: &["новое нарушение: service | src/session/services/relink.rs | agreed_by_person"],
    },
    Case {
        title: "служба пишет на диск чужими руками: через документ, личные файлы и под другим именем",
        changes: &[Change::Append(
            "src/session/services/relink.rs",
            "\nfn probe(path: &std::path::Path) {
                drop(document::atomic_file::replace(path, b\"\"));
                drop(crate::personal_file::keep_file(path));
            }
            use document::{atomic_file as quiet, project_file::save_over};\n",
        )],
        expected: &[
            "новое нарушение: service | src/session/services/relink.rs | atomic_file",
            "новое нарушение: service | src/session/services/relink.rs | personal_file",
            "новое нарушение: service | src/session/services/relink.rs | save_over",
        ],
    },
    Case {
        title: "служба, которая заводит процесс мимо ряда: зависшего некому убить",
        changes: &[Change::Append(
            "src/session/services/relink.rs",
            "\nfn probe(command: &mut std::process::Command) { drop(command.spawn()); }\n",
        )],
        expected: &["новое нарушение: service | src/session/services/relink.rs | process.spawn"],
    },
    Case {
        title: "окно ходит на диск: само, прямо из панели и через полку моделей",
        changes: &[
            Change::Append(
                "src/app/preview.rs",
                "\nfn probe(shelf: &dyn ModelLibrary, path: &Path) -> bool { path.is_file() }\n",
            ),
            Change::Append(
                "src/ui/mod.rs",
                "\nfn probe() { let _ = std::fs::metadata(\"film\"); }\n",
            ),
        ],
        expected: &[
            "новое нарушение: service | src/app/preview.rs | ModelLibrary",
            "новое нарушение: service | src/app/preview.rs | is_file",
            "новое нарушение: service | src/ui/mod.rs | fs",
        ],
    },
    Case {
        title: "служба на своём месте, её инструменты и потоки самого окна — не нарушение",
        changes: &[
            Change::Append(
                "src/session/works/tools.rs",
                "\nfn probe() { std::thread::Builder::new(); std::fs::metadata(\"film\"); }\n",
            ),
            Change::Append(
                "src/session/works/helpers.rs",
                "\nfn probe(command: &mut std::process::Command) { drop(command.spawn()); }\n",
            ),
            Change::Append(
                "src/app/preview.rs",
                "\nfn stays(known: &KnownModels, next: Next) { let _ = Next::File; }\n",
            ),
            Change::Append(
                "src/app/file_dialogs.rs",
                "\nfn probe(path: &Path) { std::thread::Builder::new(); FileSeen::agreed_by_person(path); }\n",
            ),
            Change::Append(
                "src/session/services/relink.rs",
                "\ntrait Probe { fn make(&self, path: &std::path::Path) -> bool { path.exists() } }\n",
            ),
            Change::Append(
                "src/app/preview.rs",
                "\n#[cfg(test)]\nfn probe() { std::thread::spawn(|| ()); }\n",
            ),
        ],
        expected: &[],
    },
    Case {
        title: "закрытый канал читают как «новостей пока нет»",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(news: &Receiver<u8>) -> Option<u8> { news.try_recv().ok() }\n\
             fn waits(news: &Receiver<u8>, left: Duration) -> bool { news.recv_timeout(left).is_ok() }\n\
             fn drops(news: &Receiver<u8>) { let _ = news.recv(); }\n",
        )],
        expected: &[
            "новое нарушение: channel | src/app/preview.rs | try_recv",
            "новое нарушение: channel | src/app/preview.rs | recv_timeout",
            "новое нарушение: channel | src/app/preview.rs | recv",
        ],
    },
    Case {
        title: "конец канала назван: не нарушение",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(news: &Receiver<u8>) -> Option<u8> {\n    match news.try_recv() {\n        \
             Ok(own) => Some(own),\n        Err(TryRecvError::Empty) => None,\n        \
             Err(TryRecvError::Disconnected) => Some(0),\n    }\n}\n",
        )],
        expected: &[],
    },
    Case {
        title: "ещё одно место, где убирают файл: у нового хозяина, у прежнего и в любом крейте",
        changes: &[
            Change::Append(
                "src/app/template_desk.rs",
                "\nfn probe(path: &Path) { drop(crate::atomic_file::replace(path, b\"\")); }\n",
            ),
            Change::Append(
                "crates/free-place/src/lib.rs",
                "\npub fn probe(path: &Path) { drop(std::fs::remove_file(path)); }\n",
            ),
            Change::Append(
                "crates/sheets/src/lib.rs",
                "\npub fn probe(path: &std::path::Path) { drop(std::fs::write(path, b\"\")); }\n",
            ),
        ],
        expected: &[
            "новое нарушение: irreversible | src/app/template_desk.rs",
            "новое нарушение: irreversible | crates/free-place/src/lib.rs | места — стало 9 вместо 8",
            "новое нарушение: irreversible | crates/sheets/src/lib.rs",
        ],
    },
    Case {
        title: "у хозяина необратимого шага пропала проверка, где мир меняется перед самым шагом",
        changes: &[Change::Rename(
            "crates/free-place/src/lib.rs",
            "fn what_came_at_the_last_moment_stays()",
            "fn gone()",
        )],
        expected: &[
            "нет проверки `crates/free-place/src/lib.rs::what_came_at_the_last_moment_stays`",
        ],
    },
    Case {
        title: "пропала проверка, где мир меняется посреди работы служб",
        changes: &[Change::Rename(
            "src/session/works/tests/meddling.rs",
            "fn a_newer_edit_of_the_same_thing_wins()",
            "fn gone()",
        )],
        expected: &["пропала обязательная проверка `fn a_newer_edit_of_the_same_thing_wins()`"],
    },
    Case {
        title: "удалённая строка списка исключений",
        changes: &[Change::DropEntry(EXCEPTIONS)],
        expected: &["новое нарушение"],
    },
    Case {
        title: "удалённая строка списка выключенных тестов",
        changes: &[Change::DropEntry(IGNORED)],
        expected: &["новый выключенный тест"],
    },
    Case {
        title: "строка списка, которой нечему соответствовать",
        changes: &[Change::Append(
            EXCEPTIONS,
            "\nbypass | src/app/nowhere.rs | controller.apply | 1 | CORE-04 | проверка проверок\n",
        )],
        expected: &["список устарел"],
    },
];

pub fn run(root: &Path) -> Result<()> {
    let copy = std::env::temp_dir().join(format!("fasticreator-selftest-{}", std::process::id()));
    let outcome = copy_repository(root, &copy).and_then(|()| {
        let rules = try_cases(&copy, CASES, rules_said);
        rules.and(try_cases(&copy, matrix::CASES, matrix::said))
    });
    // Копия нужна только на время прогона, удаляется и после провала.
    fs::remove_dir_all(&copy).with_context(|| format!("не удалилась {}", copy.display()))?;
    let runner = cargo(root, ["test", "--locked"], &["-p", "xtask"]);
    let built = mutants::run(root, |tree| copy_repository(root, tree));
    outcome.and(runner).and(built)
}

fn copy_repository(root: &Path, copy: &Path) -> Result<()> {
    let listed = git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    let listed = String::from_utf8(listed)?;
    for path in listed.split('\0').filter(|path| !path.is_empty()) {
        let mut folders = COPIED_FOLDERS.iter();
        let is_wanted =
            !path.contains('/') || folders.any(|folder| Path::new(path).starts_with(folder));
        let source = root.join(path);
        // Удалённый, но ещё не закоммиченный файл git называет, а на диске его нет.
        if !is_wanted || !source.is_file() {
            continue;
        }
        let target = copy.join(path);
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(&source, &target).with_context(|| format!("не копируется {path}"))?;
    }
    Ok(())
}

/// Что сказали об этой копии правила архитектуры.
fn rules_said(copy: &Path) -> Result<Vec<String>> {
    let report = architecture::check(copy, Lockfile::MayChange)?;
    Ok(report.problems.iter().map(ToString::to_string).collect())
}

fn try_cases(copy: &Path, cases: &[Case], checked: fn(&Path) -> Result<Vec<String>>) -> Result<()> {
    let mut failed = 0;
    for case in cases {
        let originals = apply(copy, case.changes)?;
        let said = checked(copy);
        restore(originals)?;
        let said = said.with_context(|| format!("поломка «{}»", case.title))?;
        let is_said = |expected: &&str| said.iter().any(|problem| problem.contains(expected));
        let is_right = if case.expected.is_empty() {
            said.is_empty()
        } else {
            case.expected.iter().all(is_said)
        };
        if is_right {
            println!("поймано как надо: {}", case.title);
        } else {
            failed += 1;
            println!("НЕ ПОЙМАНО: {}\n{}", case.title, said.join("\n"));
        }
    }
    if failed > 0 {
        bail!("проверки пропустили поломок: {failed}");
    }
    Ok(())
}

/// Что вернуть на место: путь и прежнее содержимое, `None` — файла не было.
pub type Originals = Vec<(PathBuf, Option<String>)>;

pub fn apply(copy: &Path, changes: &[Change]) -> Result<Originals> {
    let mut originals = Vec::new();
    for change in changes {
        let (Change::Append(file, _)
        | Change::After(file, _, _)
        | Change::DropEntry(file)
        | Change::Rename(file, _, _)) = change;
        let path = copy.join(file);
        let before = path
            .is_file()
            .then(|| fs::read_to_string(&path))
            .transpose()?;
        let text = before.clone().unwrap_or_default();
        let after = match change {
            Change::Append(_, added) => format!("{text}{added}"),
            Change::After(_, line, added) => {
                let marker = format!("{line}\n");
                if !text.contains(&marker) {
                    bail!("в {file} нет строки {line}: поломка не вносится");
                }
                text.replacen(&marker, &format!("{marker}{added}\n"), 1)
            }
            Change::DropEntry(_) => {
                let entry = text
                    .lines()
                    .find(|line| !line.trim().is_empty() && !line.starts_with('#'))
                    .with_context(|| format!("список {file} пуст: удалять нечего"))?;
                text.replacen(&format!("{entry}\n"), "", 1)
            }
            Change::Rename(_, from, to) => {
                if !text.contains(from) {
                    bail!("в {file} нет имени {from}: поломка не вносится");
                }
                text.replace(from, to)
            }
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, after)?;
        originals.push((path, before));
    }
    Ok(originals)
}

fn restore(originals: Originals) -> Result<()> {
    // В обратном порядке: один файл мог меняться дважды.
    for (path, before) in originals.into_iter().rev() {
        match before {
            Some(text) => fs::write(&path, text)?,
            None => fs::remove_file(&path)?,
        }
    }
    Ok(())
}
