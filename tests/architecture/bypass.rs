//! Правки мимо владельца: кто держит сам документ, кто меняет настройки и кто пишет личные полки человека.
//!
//! Документ открытого проекта меняет только сессия ядра, поэтому вне её запрещено даже имя его владельца. У настроек дорога
//! тоже одна, и окно ходит по ней из одного места: там же лежит правило, что делать движку, когда настройка сменилась. У полок
//! так же: файлы и папки открывает их хозяин, а окно просит его из одного места. Сюда же — щелчки: двойной и тройной спрашивают
//! у своего счёта, а не у egui.
//!
//! Ловится имя: переименованная в локальную переменную ссылка ускользнёт.

use super::{Problem, lexer::Tree, ratchet::Finding, source::SourceFile};

/// Владелец документа.
const EDITOR: &str = "crates/document/src/editor/";

/// Имена, которые вправе произносить только названные места.
struct NamedOnly {
    names: &'static [&'static str],
    holders: &'static [&'static str],
}

/// Документ меняют напрямую через этот тип. Документом открытого проекта владеет сессия ядра, а окно — её клиент. Сценарий собирает
/// свой отдельный проект ещё до того, как его откроют: клиентов у того нет.
const DOCUMENT: NamedOnly = NamedOnly {
    names: &["EditorController"],
    holders: &[
        "crates/document/src/",
        "crates/kernel/src/session/",
        "src/scene/",
    ],
};

/// Папки полок: ходит в них и кладёт в них один хозяин.
const SHELF_FOLDERS: NamedOnly = NamedOnly {
    names: &["TemplateFolder", "FontFolder", "put_effect_folder"],
    holders: &[
        "src/effect_library/",
        "src/font_shelf.rs",
        "src/shelves/",
        "src/template_shelf/",
    ],
};

const NAMED_ONLY: &[NamedOnly] = &[DOCUMENT, SHELF_FOLDERS];

/// Личный файл человека пишут под замком и сверяя, что его никто не сменил. Умеет это один модуль, а зовут его только владельцы файлов.
const PERSONAL_FILE: &str = "personal_file";
const PERSONAL_FILE_HOLDERS: &[&str] = &[
    "src/font_shelf.rs",
    "src/main.rs",
    "src/shelves/",
    "src/template_shelf/",
    "src/workspace/store.rs",
];
/// Просящий вправе сказать, как быть с занятым именем: файла это не открывает.
const PERSONAL_FILE_WISH: &str = "IfTaken";

/// Методы ядра, которые меняют открытый проект или его сохранность. Документ и место файла меняются вместе, под одним замком,
/// поэтому зовёт их один владелец обоих: иначе один проект однажды записали бы в файл другого.
const PROJECT_FILE: OnlyHere = OnlyHere {
    calls: &["open_losing", "complete_save", "fail_save"],
    holders: &[
        "crates/document/src/",
        "crates/kernel/src/",
        "src/session/project/home.rs",
    ],
};

/// Перемена настроек от имени человека. Позвали бы её из другого места окна — движок и панели узнали бы о ней не так, как о
/// той же перемене от чужой программы.
const SETTINGS: OnlyHere = OnlyHere {
    calls: &["change_as_owner"],
    holders: &["src/workspace/", "src/app/settings_desk.rs"],
};

/// egui считает двойной и тройной щелчок, не сверяя места и кнопки каждого: щелчок в одном месте и двойной в другом для него тройной. Спрашивают поэтому свой счёт, а эти
/// имена зовёт только он. Пропажи вызовов здесь не ждут: большинству из них в коде делать нечего.
const EGUI_CLICK_COUNTS: &[&str] = &[
    "double_clicked",
    "double_clicked_by",
    "triple_clicked",
    "triple_clicked_by",
    "button_double_clicked",
    "button_triple_clicked",
];
const CLICK_COUNT: &str = "src/widgets/clicks.rs";

/// Методы, которые зовут только в названных местах.
struct OnlyHere {
    calls: &'static [&'static str],
    holders: &'static [&'static str],
}

/// Просьба к хозяину полок от имени человека. Ответ на неё ждут в одном месте: оно же скажет, что не вышло.
const SHELVES: OnlyHere = OnlyHere {
    calls: &["ask_as_owner"],
    holders: &["src/shelves/", "src/app/shelf_desk.rs"],
};

const ONLY_HERE: &[OnlyHere] = &[PROJECT_FILE, SETTINGS, SHELVES];

/// Правит копию документа тем же кодом, что и контроллер, но без истории и проверок жеста.
const APPLY_TO: &str = "apply_to";

pub fn check(code: &[SourceFile], findings: &mut Vec<Finding>, problems: &mut Vec<Problem>) {
    for file in code {
        scan(&file.path, &file.trees, findings);
    }
    // Переименованный тип или метод не должны молча выключить правило.
    let named = NAMED_ONLY.iter().flat_map(|own| own.names);
    let called = ONLY_HERE.iter().flat_map(|own| own.calls);
    for name in named.chain(called) {
        if !code.iter().any(|file| mentions(&file.trees, name)) {
            problems.push(problem(format!(
                "{name} больше никто не зовёт: правило смотрит в пустоту, поправьте tests/architecture/bypass.rs"
            )));
        }
    }
}

fn mentions(trees: &[Tree], name: &str) -> bool {
    trees.iter().any(|tree| match tree {
        Tree::Group { trees, .. } => mentions(trees, name),
        tree => tree.is_ident(name),
    })
}

fn is_within(file: &str, places: &[&str]) -> bool {
    places.iter().any(|place| file.starts_with(place))
}

fn scan(file: &str, trees: &[Tree], findings: &mut Vec<Finding>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { trees, .. } = tree {
            scan(file, trees, findings);
            continue;
        }
        let Tree::Ident { name, line } = tree else {
            continue;
        };
        let mut note = |target: &str| {
            findings.push(Finding {
                rule: "bypass",
                file: file.to_owned(),
                target: target.to_owned(),
                line: *line,
            });
        };
        let after = |step: usize| trees.get(at + step);
        if name == APPLY_TO
            && !file.starts_with(EDITOR)
            && after(1).is_some_and(|next| next.group('(').is_some())
            && !(at > 0 && trees[at - 1].is_ident("fn"))
        {
            note(APPLY_TO);
        }
        let is_foreign =
            |own: &NamedOnly| own.names.contains(&name.as_str()) && !is_within(file, own.holders);
        if NAMED_ONLY.iter().any(is_foreign) {
            note(name);
        }
        let is_wish = after(1).is_some_and(|next| next.is_punct("::"))
            && after(2).is_some_and(|next| next.is_ident(PERSONAL_FILE_WISH));
        if name == PERSONAL_FILE && !is_wish && !is_within(file, PERSONAL_FILE_HOLDERS) {
            note(PERSONAL_FILE);
        }
        let is_call = at > 0 && trees[at - 1].is_punct(".");
        let is_out_of_place =
            |own: &OnlyHere| own.calls.contains(&name.as_str()) && !is_within(file, own.holders);
        if is_call && ONLY_HERE.iter().any(is_out_of_place) {
            note(name);
        }
        // Метод зовут и путём типа: `Response::double_clicked`.
        let is_method = is_call || at > 0 && trees[at - 1].is_punct("::");
        if is_method && EGUI_CLICK_COUNTS.contains(&name.as_str()) && file != CLICK_COUNT {
            note(name);
        }
    }
}

fn problem(message: String) -> Problem {
    Problem {
        rule: "bypass",
        message,
    }
}
