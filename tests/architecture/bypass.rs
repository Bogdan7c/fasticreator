//! Правки мимо владельца: кто зовёт запись документа, настроек, доски тел и личных полок напрямую.
//!
//! Перечень путей взят из аудита (`inv-*.jsonl`, `critic-paths.md`, `mutation.md`). Ловится вызов по имени
//! получателя; переименованная в локальную переменную ссылка ускользнёт. Настоящая граница — крейт
//! `document` без изменяемого доступа наружу (CORE-02); до неё эта проверка не даёт обходам множиться.

use super::{lexer::Tree, ratchet::Finding, source::SourceFile};

/// Что считается записью и кому она позволена без оговорок.
struct Guarded {
    receiver: &'static str,
    /// Имена методов; `*` на конце — любое продолжение.
    methods: &'static [&'static str],
    owner: &'static str,
}

const GUARDED: &[Guarded] = &[
    Guarded {
        receiver: "controller",
        methods: &[
            "apply",
            "complete",
            "preview",
            "preview_nothing",
            "begin_gesture",
            "commit_gesture",
            "cancel_gesture",
            "finish_typing",
            "hear",
            "show_steady_pictures",
            "replace_document",
            "undo",
            "redo",
        ],
        owner: "src/editor/",
    },
    Guarded {
        receiver: "workspace",
        methods: &["apply", "set_*", "toggle_*", "remember_*"],
        owner: "src/workspace/",
    },
    // Плеер вывешивает тела на доску документа в обход команд.
    Guarded {
        receiver: "body_board",
        methods: &["show"],
        owner: "src/model/",
    },
    Guarded {
        receiver: "curves",
        methods: &["save", "forget"],
        owner: "src/curve_shelf.rs",
    },
    Guarded {
        receiver: "title_styles",
        methods: &["save", "forget"],
        owner: "src/title_styles.rs",
    },
    Guarded {
        receiver: "presets",
        methods: &["save", "forget"],
        owner: "src/effect_presets.rs",
    },
];

/// Тип контроллера: `EditorController::undo`, переданный как функция, — тоже запись.
const CONTROLLER_TYPE: &str = "EditorController";
/// Правит копию документа тем же кодом, что и контроллер, но без истории и проверок жеста.
const APPLY_TO: &str = "apply_to";

pub fn check(program: &[SourceFile], findings: &mut Vec<Finding>) {
    for file in program {
        scan(&file.path, &file.trees, findings);
    }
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
        let mut note = |target: String| {
            findings.push(Finding {
                rule: "bypass",
                file: file.to_owned(),
                target,
                line: *line,
            });
        };
        let is_outside = |owner: &str| !file.starts_with(owner);
        if name == APPLY_TO
            && is_outside("src/editor/")
            && trees
                .get(at + 1)
                .is_some_and(|next| next.group('(').is_some())
            && !(at > 0 && trees[at - 1].is_ident("fn"))
        {
            note(APPLY_TO.to_owned());
        }
        if name == CONTROLLER_TYPE
            && is_outside("src/editor/")
            && trees.get(at + 1).is_some_and(|next| next.is_punct("::"))
            && let Some(method) = trees.get(at + 2).and_then(Tree::ident)
        {
            let writes = GUARDED
                .iter()
                .any(|guarded| guarded.receiver == "controller" && guarded.writes(method));
            if writes {
                note(format!("controller.{method}"));
            }
        }
        for guarded in GUARDED {
            if name != guarded.receiver || !is_outside(guarded.owner) {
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
                && guarded.writes(method)
            {
                note(format!("{}.{method}", guarded.receiver));
            }
        }
    }
}

impl Guarded {
    fn writes(&self, method: &str) -> bool {
        self.methods
            .iter()
            .any(|pattern| match pattern.strip_suffix('*') {
                Some(start) => method.starts_with(start),
                None => method == *pattern,
            })
    }
}
