//! Службы, которыми до сих пор распоряжается окно. Новая служба живёт в `src/session/services`: её заказывают действием, двигают потоки образца
//! (`src/session/works`), а ход и итог видят все (`docs/core/contracts.md`, «Службы»). В `src/app` остаётся рисунок, рука и слова.
//!
//! Службу в окне выдаёт одно из трёх:
//! - свой поток (`thread::Builder`, `thread::spawn`);
//! - опрос по таймеру кадра: срок из `config.background` в просьбе перерисовать окно, под своим ли он именем или отложен под другое, или срок постоянным числом. О конце
//!   дела окну говорит тот, кто его делал (`engine::answering::Answering`);
//! - исполнитель, которого окно держит у себя: `dyn` в `src/app/services.rs`;
//! - просьба, ответа на которую ждут в кадре: `Request::Act`. Просят через `WindowController::order`.
//!
//! И на диск окно не ходит: он умеет зависнуть, а вместе с ним завис бы кадр. Это два запрета. Сам поход виден по имени (`fs`, `is_file`,
//! `metadata`), в `src/app` и в `src/ui`. А поход через чужой крейт виден по типу, у которого каждый вопрос — это диск ([`DISK_TYPES`]): таких у столов
//! окна нет вовсе, им достаётся память о том же, например `KnownModels`.
//!
//! Кадр ходит и не только по `src/app` и `src/ui`: снимки, которые окно строит, пока открыта страница, собирают в `session`, а замки, которые он берёт, держат соседи
//! ([`FRAME_VIEWS`]). Там диска нет так же: пути читают отдельным потоком вместе с правами, а снимок берёт готовое. Чужих функций, которые читают диск внутри себя, это
//! правило не видит.
//!
//! А сама служба ходит на диск только через `Tools`: у `Craft::make` они есть, у `Craft::order` — нет, и заказчик не ждёт того, что должен делать
//! поток работ. Поэтому `fs`, `File` и `canonicalize` не пишут ни в службах, ни в образце. Файлы, где живут сами инструменты, названы здесь.
//!
//! Взгляд на диск (`exists`, `metadata`, `is_file`) выглядит безобидно, а зависает так же. Просьбу и то, чего службе не хватает, решают в общем потоке, и встал бы он у
//! всех. Поэтому смотреть на диск можно только внутри `fn make` ([`GLANCES`]).
//!
//! И чужими руками служба не пишет: `atomic_file` и остальное, что пишет на диск само, ей не по чину ([`writers`]). Файл на место ставит образец.
//!
//! Согласие заменить чужой файл даёт человек в системном окне. Поэтому вид файла для согласия снимают в `src/app`, и больше нигде ([`CONSENT`]): служба иначе выдала бы
//! его себе сама.
//!
//! И процессы служба заводит только через `underway.help`: такого помощника ряд знает и убьёт, если тот завис. Процесс, заведённый мимо, держал бы поток
//! до конца программы. Поэтому `spawn()`, `output()` и `status()` стоят в одном файле ([`HELPERS`]).
//!
//! Нынешние нарушения в окне перечислены в `exceptions.txt`, и список только убывает. Чего здесь не поймать: чтения готового без таймера и без
//! потока. Такая служба остановилась бы вместе с кадрами, и это видно сразу.

use super::{lexer::Tree, ratchet::Finding, source::SourceFile, writers};

const WINDOW: &str = "src/app/";
/// Образец служб и сами службы.
const WORKS: &[&str] = &["src/session/works/", SERVICES];
const SERVICES: &str = "src/session/services/";
/// Согласие человека на замену файла. Заведено оно в черновиках, а зовёт его окно.
const CONSENT: &str = "agreed_by_person";
const CONSENT_IS_MADE: &str = "src/session/works/drafts.rs";
/// Где окну собирают его исполнителей.
const EXECUTORS: &str = "src/app/services.rs";

/// Чем ходят на диск мимо [`Tools`].
const DISK: &[&str] = &["fs", "File", "OpenOptions", "canonicalize", "read_dir"];
/// Взгляды на диск: службе они разрешены только там, где она уже делает работу.
const GLANCES: &[&str] = &[
    "exists",
    "try_exists",
    "metadata",
    "symlink_metadata",
    "is_file",
    "is_dir",
    "is_symlink",
];
/// Где служба делает работу.
const MAKING: &str = "make";
/// То же для окна. Слово `File` здесь ещё и имя вариантов, а настоящий `File` без `fs` не назвать.
const LOOKS: &[&str] = &[
    "fs",
    "OpenOptions",
    "canonicalize",
    "read_dir",
    "metadata",
    "symlink_metadata",
    "is_file",
    "is_dir",
    "try_exists",
];
/// Типы, у которых любой вопрос — поход на диск. В окне им места нет: диском занята служба, а окно спрашивает то, что она запомнила.
const DISK_TYPES: &[&str] = &[
    "DiskFiles",
    "ModelLibrary",
    "ModelShelf",
    "StoredModels",
    "FileStamp",
];
/// Что вне окна строит снимки для его кадра или держит замки, которые берёт кадр. Папки программ здесь не читают: это делает
/// `src/session/door/reading.rs`, отдельным потоком и вне замков.
const FRAME_VIEWS: &[&str] = &[
    "src/session/door/view.rs",
    "src/session/door/admission.rs",
    "src/session/door/connectors.rs",
    "src/session/door/roles.rs",
    "src/session/door/errand.rs",
    "src/session/door/meet.rs",
    "src/session/door/holds.rs",
];
/// Где окну собирают его исполнителей и отдают их службам.
const ASSEMBLY: &[&str] = &["src/app/services.rs", "src/app/mod.rs"];
/// Инструменты служб: здесь диску и место.
const TOOLS: &[&str] = &[
    "src/session/works/tools.rs",
    "src/session/works/drafts.rs",
    "src/session/works/draft_book.rs",
    "src/session/works/own_draft.rs",
];
/// Где службам заводят процессы.
const HELPERS: &str = "src/session/works/helpers.rs";
/// Чем запускают команду. У потока `spawn` всегда с телом, а у команды скобки пусты.
const STARTS: &[&str] = &["spawn", "output", "status"];
const PANELS: &str = "src/ui/";
/// Где окно берёт свои сроки.
const CONFIG: &str = "config";

/// Потоки, которые службами не бывают: без них окно не ответит человеку или системе.
const OWN_THREADS: &[(&str, &str)] = &[
    (
        "src/app/effect_preview.rs",
        "читает таблицу цвета, пока над ней держат курсор: в проект не идёт ничего",
    ),
    ("src/app/effect_tiles/mod.rs", "рисует картинки плиток"),
    ("src/app/ending.rs", "ждёт просьбы системы закончить"),
    ("src/app/file_dialogs.rs", "держит системный диалог"),
    (
        "src/app/variant_comparer.rs",
        "сравнивает ветки, пока открыто их окно: принимает приём человек, обычной правкой",
    ),
];

/// Сроки, по которым окно меняет только то, что рисует.
///
/// Дело, которого ждёт окно, сюда не вписывают: о его конце окну обязаны сказать.
const OWN_TIMERS: &[(&str, &str)] = &[
    (
        "diagnostics_interval",
        "страница диагностики обновляет числа",
    ),
    ("surface_settle", "курсор остановился"),
];

/// Чем окно и должно распоряжаться само или что уже общее у всех клиентов.
const OWN_EXECUTORS: &[(&str, &str)] = &[
    ("PlaybackDevice", "показ в этом окне"),
    ("VoiceInput", "микрофон открыт, только пока запись видна"),
    ("ExportRunner", "очередь экспорта общая с клиентами"),
    ("ModelLibrary", "каталог моделей общий со службами"),
    // Миниатюры карточек и полоски клипов. Просят их по тому, что видно в этом окне, лежат они в его текстурах, и без окна не нужны никому: ни файлов, ни проекта они
    // не меняют. Ничего другого у этого исполнителя и не попросить: `MediaIntent` знает одну просьбу.
    ("MediaProvider", "картинки того, что видно в этом окне"),
    // Что под мышью, отвечают ещё до решения человека, и в проект оно не идёт.
    ("ObjectFinding", "наведение под рукой"),
    ("SurfaceFinding", "наведение под рукой"),
    ("FaceFinding", "наведение под рукой"),
];

fn is_named(list: &[(&str, &str)], name: &str) -> bool {
    list.iter().any(|(own, _)| *own == name)
}

pub fn check(code: &[SourceFile], document: &[SourceFile], findings: &mut Vec<Finding>) {
    let writing = writers::modules(code.iter().chain(document));
    for file in code {
        let mut found = Vec::new();
        if file.path.starts_with(WINDOW) {
            scan(&file.trees, &file.path, Within::Statement, &mut found);
            scan_for_names(&file.trees, &[LOOKS], &mut found);
            if !ASSEMBLY.contains(&file.path.as_str()) {
                scan_for_names(&file.trees, &[DISK_TYPES], &mut found);
            }
        } else if file.path.starts_with(PANELS) || FRAME_VIEWS.contains(&file.path.as_str()) {
            scan_for_names(&file.trees, &[LOOKS, DISK_TYPES], &mut found);
        } else if WORKS.iter().any(|own| file.path.starts_with(own)) {
            if !TOOLS.contains(&file.path.as_str()) {
                scan_for_names(&file.trees, &[DISK], &mut found);
                scan_for_glances(&file.trees, &mut found);
            }
            if file.path != HELPERS {
                scan_for_processes(&file.trees, &mut found);
            }
            if file.path.starts_with(SERVICES) {
                writers::scan(&file.trees, &writing, &mut found);
            }
        }
        if !file.path.starts_with(WINDOW) && file.path != CONSENT_IS_MADE {
            scan_for_names(&file.trees, &[&[CONSENT]], &mut found);
        }
        findings.extend(found.into_iter().map(|(target, line)| Finding {
            rule: "service",
            file: file.path.clone(),
            target,
            line,
        }));
    }
}

/// Где стоит имя.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    /// В теле: там значение откладывают под своё имя.
    Statement,
    /// В скобках вызова: там его кому-то отдают.
    Call,
}

fn scan(trees: &[Tree], file: &str, within: Within, found: &mut Vec<(String, u32)>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { open, trees } = tree {
            let within = match open {
                '{' => Within::Statement,
                _ => Within::Call,
            };
            scan(trees, file, within, found);
            continue;
        }
        let Tree::Ident { name, line } = tree else {
            continue;
        };
        // Имя, которое стоит через знак после этого: `thread::Builder`, `background.surface_settle`.
        let after = |sign: &str| {
            let is_joined = trees.get(at + 1).is_some_and(|next| next.is_punct(sign));
            let next = trees.get(at + 2).filter(|_| is_joined);
            next.and_then(Tree::ident)
        };
        match name.as_str() {
            "thread" if !is_named(OWN_THREADS, file) => {
                if let Some("Builder" | "spawn" | "scope") = after("::") {
                    found.push(("thread".to_owned(), *line));
                }
            }
            "Request" if after("::") == Some("Act") => {
                found.push(("Request::Act".to_owned(), *line));
            }
            "background" => match after(".") {
                Some(timer) if !is_named(OWN_TIMERS, timer) => {
                    found.push((format!("background.{timer}"), *line));
                }
                // Отложили все сроки сразу, и по имени не видно, который из них просят. Отдать их сторожу, у которого свой поток, можно: он окна не спрашивает.
                None if within == Within::Statement && is_field_of(CONFIG, trees, at) => {
                    found.push((format!("{CONFIG}.background"), *line));
                }
                _ => {}
            },
            // Срок, записанный числом: ждут не мига, который известен заранее, а ответа. Посчитанный срок так не выглядит.
            "request_repaint_after" => {
                if let Some(Tree::Group { trees, .. }) = trees.get(at + 1)
                    && let [Tree::Ident { name, .. }] = &trees[..]
                    && !name.contains(char::is_lowercase)
                {
                    found.push((format!("request_repaint_after({name})"), *line));
                }
            }
            "dyn" if file == EXECUTORS => {
                let executor = trees.get(at + 1).and_then(Tree::ident);
                if let Some(executor) = executor.filter(|own| !is_named(OWN_EXECUTORS, own)) {
                    found.push((format!("dyn {executor}"), *line));
                }
            }
            _ => {}
        }
    }
}

/// Стоит ли имя после `owner.`.
fn is_field_of(owner: &str, trees: &[Tree], at: usize) -> bool {
    let before = |steps: usize| at.checked_sub(steps).map(|place| &trees[place]);
    before(1).is_some_and(|dot| dot.is_punct("."))
        && before(2).is_some_and(|name| name.is_ident(owner))
}

/// `command.spawn()` и ему подобное: точка, имя и пустые скобки.
fn scan_for_processes(trees: &[Tree], found: &mut Vec<(String, u32)>) {
    for (at, tree) in trees.iter().enumerate() {
        match tree {
            Tree::Group { trees, .. } => scan_for_processes(trees, found),
            Tree::Ident { name, line } if STARTS.contains(&name.as_str()) => {
                let is_method = at
                    .checked_sub(1)
                    .is_some_and(|dot| trees[dot].is_punct("."));
                let is_bare = matches!(trees.get(at + 1), Some(Tree::Group { trees, .. }) if trees.is_empty());
                if is_method && is_bare {
                    found.push((format!("process.{name}"), *line));
                }
            }
            _ => {}
        }
    }
}

/// Взгляды на диск везде, кроме тела `fn make`.
fn scan_for_glances(trees: &[Tree], found: &mut Vec<(String, u32)>) {
    let mut is_making = false;
    for (at, tree) in trees.iter().enumerate() {
        match tree {
            Tree::Group { open: '{', .. } if is_making => is_making = false,
            Tree::Group { trees, .. } => scan_for_glances(trees, found),
            Tree::Ident { name, .. } if name == "fn" => {
                is_making = trees.get(at + 1).is_some_and(|name| name.is_ident(MAKING));
            }
            Tree::Ident { name, line } if GLANCES.contains(&name.as_str()) => {
                found.push((name.clone(), *line));
            }
            _ => {}
        }
    }
}

fn scan_for_names(trees: &[Tree], names: &[&[&str]], found: &mut Vec<(String, u32)>) {
    let is_named = |name: &str| names.iter().any(|names| names.contains(&name));
    for tree in trees {
        match tree {
            Tree::Group { trees, .. } => scan_for_names(trees, names, found),
            Tree::Ident { name, line } if is_named(name) => {
                found.push((name.clone(), *line));
            }
            _ => {}
        }
    }
}
