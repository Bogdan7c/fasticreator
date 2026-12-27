//! Правки мимо владельца: кто зовёт запись документа, настроек, доски тел и личных полок напрямую.
//!
//! Что считается записью, берётся из кода самого владельца: это все его методы `&mut self`. Новый метод
//! попадает под правило сам, без правки перечня; руками названы только те, что ничего не меняют.
//! Ловится вызов по имени получателя; переименованная в локальную переменную ссылка ускользнёт. Настоящая
//! граница — видимость в крейте `document`: чего он не отдал, того снаружи не позвать. Эта проверка не даёт
//! множиться обходам через то, что программе пока отдано.

use super::{Problem, lexer::Tree, ratchet::Finding, source::SourceFile};
use std::collections::BTreeSet;

/// Что считается записью и кому она позволена без оговорок.
struct Guarded {
    /// Имена, под которыми владельца зовут снаружи: поле и метод доступа.
    receivers: &'static [&'static str],
    /// Файл или папка владельца: внутри неё свои методы зовутся свободно.
    owner: &'static str,
    writes: Writes,
}

enum Writes {
    /// Все методы `&mut self` типа, кроме названных здесь с причиной.
    Mutators {
        type_name: &'static str,
        harmless: &'static [(&'static str, &'static str)],
    },
    /// Владелец меняется через `&self` (внутренняя изменяемость): имена перечислены руками.
    Named(&'static [&'static str]),
}

/// Владелец документа.
const EDITOR: &str = "crates/document/src/editor/";

const GUARDED: &[Guarded] = &[
    Guarded {
        receivers: &["controller", "controller_mut"],
        owner: EDITOR,
        writes: Writes::Mutators {
            type_name: "EditorController",
            harmless: &[],
        },
    },
    Guarded {
        receivers: &["workspace", "workspace_mut"],
        owner: "src/workspace/",
        writes: Writes::Mutators {
            type_name: "Workspace",
            harmless: &[
                (
                    "take_new_complaint",
                    "отдаёт сообщение об ошибке, настроек не меняет",
                ),
                ("tick", "записывает в файл уже принятое"),
                ("flush", "записывает в файл уже принятое"),
                ("apply_scale", "передаёт окну записанный масштаб"),
            ],
        },
    },
    // Плеер вывешивает тела на доску документа в обход команд.
    Guarded {
        receivers: &["body_board"],
        owner: "crates/document/src/model/",
        writes: Writes::Named(&["show"]),
    },
    Guarded {
        receivers: &["curves"],
        owner: "src/curve_shelf.rs",
        writes: Writes::Mutators {
            type_name: "CurveShelf",
            harmless: &[("take_asked", "забирает просьбы окна, полку не меняет")],
        },
    },
    Guarded {
        receivers: &["title_styles"],
        owner: "src/title_styles.rs",
        writes: Writes::Mutators {
            type_name: "TitleStyles",
            harmless: &[],
        },
    },
    Guarded {
        receivers: &["presets"],
        owner: "src/effect_presets.rs",
        writes: Writes::Mutators {
            type_name: "EffectPresets",
            harmless: &[],
        },
    },
];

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
        let methods = match &guarded.writes {
            Writes::Named(names) => names.iter().map(|name| (*name).to_owned()).collect(),
            Writes::Mutators {
                type_name,
                harmless,
            } => {
                let mut methods = BTreeSet::new();
                for file in code
                    .iter()
                    .filter(|file| file.path.starts_with(guarded.owner))
                {
                    mutators(&file.trees, type_name, &mut methods);
                }
                // Переименованный тип или перенесённый файл не должны молча выключить правило.
                if methods.is_empty() {
                    problems.push(problem(format!(
                        "в {} нет ни одного метода `&mut self` типа {type_name}: правило смотрит в \
                         пустоту, поправьте GUARDED в tests/architecture/bypass.rs",
                        guarded.owner
                    )));
                }
                for (name, _) in *harmless {
                    if !methods.remove(*name) {
                        problems.push(problem(format!(
                            "список устарел: у {type_name} нет метода {name} — уберите его из GUARDED \
                             в tests/architecture/bypass.rs"
                        )));
                    }
                }
                methods
            }
        };
        Self { guarded, methods }
    }

    fn type_name(&self) -> Option<&'static str> {
        match self.guarded.writes {
            Writes::Mutators { type_name, .. } => Some(type_name),
            Writes::Named(_) => None,
        }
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
        for watch in watches {
            if file.starts_with(watch.guarded.owner) {
                continue;
            }
            // `EditorController::undo`, переданный как функция, — тоже запись.
            if watch.type_name() == Some(name.as_str())
                && trees.get(at + 1).is_some_and(|next| next.is_punct("::"))
                && let Some(method) = trees.get(at + 2).and_then(Tree::ident)
                && watch.methods.contains(method)
            {
                note(format!("{}.{method}", watch.guarded.receivers[0]));
            }
            if !watch.guarded.receivers.contains(&name.as_str()) {
                continue;
            }
            // Получатель бывает полем (`x.controller`) и методом (`x.body_board()`).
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
