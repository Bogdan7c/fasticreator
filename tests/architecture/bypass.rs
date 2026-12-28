//! Правки мимо владельца: кто держит сам документ, кто меняет настройки и кто зовёт запись личных полок напрямую.
//!
//! Документ открытого проекта меняет только сессия ядра, поэтому вне её запрещено даже имя его владельца. У настроек дорога
//! тоже одна, и окно ходит по ней из одного места: там же лежит правило, что делать движку, когда настройка сменилась. У полок
//! сессии ещё нет, и там стерегут запись.
//!
//! Что считается записью на полку, берётся из кода самого владельца: это все его методы `&mut self`. Новый метод
//! попадает под правило сам, без правки перечня; руками названы только те, что ничего не меняют.
//! Ловится вызов по имени получателя; переименованная в локальную переменную ссылка ускользнёт.

use super::{Problem, lexer::Tree, ratchet::Finding, source::SourceFile};
use std::collections::BTreeSet;

/// Что считается записью и кому она позволена без оговорок.
struct Guarded {
    /// Имена, под которыми владельца зовут снаружи: поле и метод доступа.
    receivers: &'static [&'static str],
    /// Файлы и папки владельца: внутри них свои методы зовутся свободно.
    owners: &'static [&'static str],
    /// Запись — все методы `&mut self` этих типов, кроме названных в `harmless` с причиной.
    type_names: &'static [&'static str],
    harmless: &'static [(&'static str, &'static str)],
}

/// Владелец документа.
const EDITOR: &str = "crates/document/src/editor/";
/// Тип, у которого документ меняют напрямую.
const EDITOR_TYPE: &str = "EditorController";
/// Кому позволено его держать. Документом открытого проекта владеет сессия ядра, а окно — её клиент. Сценарий собирает свой
/// отдельный проект ещё до того, как его откроют: клиентов у того нет.
const EDITOR_HOLDERS: &[&str] = &[
    "crates/document/src/",
    "crates/kernel/src/session/",
    "src/scene/",
];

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

/// Методы, которые зовут только в названных местах.
struct OnlyHere {
    calls: &'static [&'static str],
    holders: &'static [&'static str],
}

const ONLY_HERE: &[OnlyHere] = &[PROJECT_FILE, SETTINGS];

const GUARDED: &[Guarded] = &[
    Guarded {
        receivers: &["curves"],
        owners: &["src/curve_shelf.rs"],
        type_names: &["CurveShelf"],
        harmless: &[("take_asked", "забирает просьбы окна, полку не меняет")],
    },
    Guarded {
        receivers: &["title_styles"],
        owners: &["src/title_styles.rs"],
        type_names: &["TitleStyles"],
        harmless: &[],
    },
    Guarded {
        receivers: &["presets"],
        owners: &["src/effect_presets.rs"],
        type_names: &["EffectPresets"],
        harmless: &[],
    },
];

impl Guarded {
    fn owns(&self, file: &str) -> bool {
        self.owners.iter().any(|owner| file.starts_with(owner))
    }
}

/// Правит копию документа тем же кодом, что и контроллер, но без истории и проверок жеста.
const APPLY_TO: &str = "apply_to";

/// Правило одного владельца с уже прочитанными из его кода методами.
struct Watch {
    guarded: &'static Guarded,
    methods: BTreeSet<String>,
}

pub fn check(code: &[SourceFile], findings: &mut Vec<Finding>, problems: &mut Vec<Problem>) {
    let watches: Vec<Watch> = GUARDED
        .iter()
        .map(|guarded| Watch::read(guarded, code, problems))
        .collect();
    for file in code {
        scan(&watches, &file.path, &file.trees, findings);
    }
}

impl Watch {
    fn read(guarded: &'static Guarded, code: &[SourceFile], problems: &mut Vec<Problem>) -> Self {
        let mut methods = BTreeSet::new();
        for type_name in guarded.type_names {
            let known = methods.len();
            let own = code.iter().filter(|file| guarded.owns(&file.path));
            let mut found = BTreeSet::new();
            own.for_each(|file| mutators(&file.trees, type_name, &mut found));
            methods.extend(found);
            // Переименованный тип или перенесённый файл не должны молча выключить правило.
            if methods.len() == known {
                problems.push(problem(format!(
                    "в {} нет ни одного своего метода `&mut self` типа {type_name}: правило смотрит в \
                     пустоту, поправьте GUARDED в tests/architecture/bypass.rs",
                    guarded.owners.join(", ")
                )));
            }
        }
        for (name, _) in guarded.harmless {
            if !methods.remove(*name) {
                problems.push(problem(format!(
                    "список устарел: у {} нет метода {name} — уберите его из GUARDED \
                     в tests/architecture/bypass.rs",
                    guarded.type_names.join(", ")
                )));
            }
        }
        Self { guarded, methods }
    }
}

/// Имена методов `&mut self` из всех блоков `impl Тип { … }`; реализации трейтов не в счёт.
fn mutators(trees: &[Tree], type_name: &str, found: &mut BTreeSet<String>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { trees, .. } = tree {
            mutators(trees, type_name, found);
        }
        if !tree.is_ident("impl") {
            continue;
        }
        let rest = &trees[at + 1..];
        let Some(body_at) = rest.iter().position(|next| next.group('{').is_some()) else {
            continue;
        };
        let header = &rest[..body_at];
        let is_own = header.iter().any(|word| word.is_ident(type_name))
            && !header.iter().any(|word| word.is_ident("for"));
        if let Some(body) = rest[body_at].group('{').filter(|_| is_own) {
            for (position, word) in body.iter().enumerate() {
                if word.is_ident("fn")
                    && let Some(name) = body.get(position + 1).and_then(Tree::ident)
                    && takes_mutable_self(&body[position + 2..])
                {
                    found.insert(name.to_owned());
                }
            }
        }
    }
}

/// Начинаются ли параметры после имени функции с `&mut self`. Обобщения `<…>` пропускаются:
/// в них бывают свои круглые скобки (`F: Fn(u8) -> u8`).
fn takes_mutable_self(after_name: &[Tree]) -> bool {
    let mut depth = 0_usize;
    let mut previous_was_minus = false;
    for tree in after_name {
        if tree.is_punct("<") {
            depth += 1;
        } else if tree.is_punct(">") && !previous_was_minus {
            depth = depth.saturating_sub(1);
        } else if depth == 0
            && let Some(parameters) = tree.group('(')
        {
            // Время жизни разборщик уже отбросил: `&'a mut self` выглядит как `&mut self`.
            return matches!(parameters, [reference, mutable, own, ..]
                if reference.is_punct("&") && mutable.is_ident("mut") && own.is_ident("self"));
        }
        previous_was_minus = tree.is_punct("-");
    }
    false
}

fn scan(watches: &[Watch], file: &str, trees: &[Tree], findings: &mut Vec<Finding>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { trees, .. } = tree {
            scan(watches, file, trees, findings);
            continue;
        }
        let Tree::Ident { name, line } = tree else {
            continue;
        };
        let mut note = |target: String| {
            findings.push(Finding {
                rule: "bypass",
                file: file.to_owned(),
                target,
                line: *line,
            });
        };
        if name == APPLY_TO
            && !file.starts_with(EDITOR)
            && trees
                .get(at + 1)
                .is_some_and(|next| next.group('(').is_some())
            && !(at > 0 && trees[at - 1].is_ident("fn"))
        {
            note(APPLY_TO.to_owned());
        }
        if name == EDITOR_TYPE && !EDITOR_HOLDERS.iter().any(|place| file.starts_with(place)) {
            note(EDITOR_TYPE.to_owned());
        }
        let is_call = at > 0 && trees[at - 1].is_punct(".");
        let is_out_of_place = |own: &OnlyHere| {
            own.calls.contains(&name.as_str())
                && !own.holders.iter().any(|place| file.starts_with(place))
        };
        if is_call && ONLY_HERE.iter().any(is_out_of_place) {
            note(name.clone());
        }
        for watch in watches {
            if watch.guarded.owns(file) {
                continue;
            }
            // `CurveShelf::forget`, переданный как функция, — тоже запись.
            if watch.guarded.type_names.contains(&name.as_str())
                && trees.get(at + 1).is_some_and(|next| next.is_punct("::"))
                && let Some(method) = trees.get(at + 2).and_then(Tree::ident)
                && watch.methods.contains(method)
            {
                note(format!("{}.{method}", watch.guarded.receivers[0]));
            }
            if !watch.guarded.receivers.contains(&name.as_str()) {
                continue;
            }
            // Получатель бывает полем (`x.curves`) и методом (`x.curves_mut()`).
            let mut next = at + 1;
            if trees
                .get(next)
                .is_some_and(|tree| tree.group('(').is_some())
            {
                next += 1;
            }
            if trees.get(next).is_some_and(|tree| tree.is_punct("."))
                && let Some(method) = trees.get(next + 1).and_then(Tree::ident)
                && trees
                    .get(next + 2)
                    .is_some_and(|tree| tree.group('(').is_some())
                && watch.methods.contains(method)
            {
                note(format!("{}.{method}", watch.guarded.receivers[0]));
            }
        }
    }
}

fn problem(message: String) -> Problem {
    Problem {
        rule: "bypass",
        message,
    }
}
