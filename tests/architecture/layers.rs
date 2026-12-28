//! Направления зависимостей внутри `src`, пока крейты из контрактов не вынесены, и внутри `document`.

use super::{Problem, paths, ratchet::Finding, source::SourceFile};
use std::collections::BTreeSet;

/// Модули `src/main.rs` снизу вверх: модуль называет только те, что стоят раньше него.
/// Порядок — это и есть разрешённые направления, поэтому цикл между модулями невозможен без строки
/// в списке исключений. Переставить модуль можно осознанной правкой этого списка.
const ORDER: &[&str] = &[
    // Чистое: понадобится ядру, а движку уже нужно.
    "personal_home",
    "identity",
    "lut_file",
    "spoken",
    "saving",
    // Будущий крейт `engine`.
    "media",
    "engine",
    "sound_balance",
    // Умолчания владельца для движка; окно их только хранит.
    "preferences",
    // Документ и его клиенты: окно, сервис и чужие программы подключаются сюда.
    "session",
    "helper_channel",
    // Владелец чёрного ящика: его зовёт помощник экспорта, а он о настройках окна не знает.
    "black_box",
    "effect_trial",
    "cache_making",
    "export",
    // Будущий крейт `core`: полки, библиотека, сценарии.
    "personal_file",
    "file_watch",
    "refusal_words",
    "desktop",
    "font_shelf",
    "curve_shelf",
    "title_styles",
    "template_shelf",
    "effect_presets",
    "effect_library",
    "library",
    "captions",
    "drawings",
    "scene",
    // Программа с окном.
    "theme",
    "config",
    "painter",
    "gpu_textures",
    "timeline",
    "workspace",
    "state",
    "widgets",
    // Служба без окна: берёт у программы одни настройки.
    "serve",
    "ui",
    "app",
    "shell",
];

/// Модули `crates/document/src/lib.rs` снизу вверх. Программа берёт их в корне (`use document::{model, …}`)
/// и зовёт по-прежнему `crate::model::…`: для неё они ниже любого своего модуля.
const DOCUMENT_ORDER: &[&str] = &["atomic_file", "model", "project_file", "editor"];

const WINDOW: &[&str] = &[
    "egui",
    "egui_winit",
    "winit",
    "rfd",
    "ashpd",
    "wayland_client",
];
const CARD_AND_MEDIA: &[&str] = &[
    "gpu",
    "ash",
    "media_engine",
    "physics",
    "neural",
    "ffmpeg_next",
    "cpal",
];

/// Что запрещено называть модулям будущих крейтов: `(модули, крейты)`.
const EXTERN_BANS: &[(&[&str], &[&[&str]])] = &[
    (
        &["personal_home", "lut_file", "saving", "spoken"],
        &[WINDOW, CARD_AND_MEDIA],
    ),
    (
        &[
            "media",
            "engine",
            "sound_balance",
            "preferences",
            "helper_channel",
            "effect_trial",
            "export",
            "cache_making",
        ],
        &[WINDOW],
    ),
    (
        &[
            "personal_file",
            "file_watch",
            "desktop",
            "font_shelf",
            "curve_shelf",
            "title_styles",
            "template_shelf",
            "effect_presets",
            "effect_library",
            "library",
            "captions",
            "drawings",
            "scene",
        ],
        &[WINDOW, CARD_AND_MEDIA],
    ),
];

/// Цель находки, когда модуль называет не соседа, а сам корень крейта: корень стоит выше всех.
const ROOT: &str = "crate";

/// Порядок модулей одного крейта.
struct Order {
    /// Как крейт называется в сообщениях.
    title: &'static str,
    /// Имя списка в этом файле: его правят, когда появился новый модуль.
    list: &'static str,
    modules: &'static [&'static str],
    /// Что корень крейта берёт из крейта ниже: эти имена стоят под всеми модулями.
    lent: &'static [&'static str],
}

const PROGRAM: Order = Order {
    title: "программе",
    list: "ORDER",
    modules: ORDER,
    lent: DOCUMENT_ORDER,
};

const DOCUMENT: Order = Order {
    title: "крейте `document`",
    list: "DOCUMENT_ORDER",
    modules: DOCUMENT_ORDER,
    lent: &[],
};

pub fn check(
    program: &[SourceFile],
    document: &[SourceFile],
    findings: &mut Vec<Finding>,
    problems: &mut Vec<Problem>,
) {
    PROGRAM.check(program, findings, problems);
    DOCUMENT.check(document, findings, problems);
}

impl Order {
    fn rank(&self, name: &str) -> Option<usize> {
        self.modules.iter().position(|module| *module == name)
    }

    fn check(&self, code: &[SourceFile], findings: &mut Vec<Finding>, problems: &mut Vec<Problem>) {
        let present: BTreeSet<&str> = code
            .iter()
            .filter_map(|file| file.module.first().map(String::as_str))
            .collect();
        for file in code {
            self.check_file(file, &present, findings);
        }
        for module in &present {
            if self.rank(module).is_none() {
                problems.push(Problem {
                    rule: "direction",
                    message: format!(
                        "модуля `{module}` нет в порядке модулей: поставьте его в `{}` файла \
                         tests/architecture/layers.rs ниже всех, кто его называет",
                        self.list
                    ),
                });
            }
        }
        for module in self
            .modules
            .iter()
            .filter(|module| !present.contains(*module))
        {
            problems.push(Problem {
                rule: "direction",
                message: format!(
                    "список устарел: модуля `{module}` в {} нет — уберите его из `{}`",
                    self.title, self.list
                ),
            });
        }
    }

    fn check_file(&self, file: &SourceFile, present: &BTreeSet<&str>, findings: &mut Vec<Finding>) {
        // Корень крейта собирает всё остальное и под правила не попадает.
        let Some(module) = file.module.first() else {
            return;
        };
        let Some(own) = self.rank(module) else {
            return;
        };
        let watched: Vec<&str> = [WINDOW, CARD_AND_MEDIA].concat();
        let banned: Vec<&str> = EXTERN_BANS
            .iter()
            .filter(|(modules, _)| modules.contains(&module.as_str()))
            .flat_map(|(_, groups)| groups.concat())
            .collect();
        let references = paths::references(file, &watched);
        let mut upward = |target: &str, line: u32| {
            findings.push(Finding {
                rule: "direction",
                file: file.path.clone(),
                target: target.to_owned(),
                line,
            });
        };
        for reference in references.modules {
            let Some(target) = reference.path.first() else {
                continue;
            };
            match self.rank(target) {
                Some(theirs) if theirs > own => upward(target, reference.line),
                Some(_) => {}
                None if present.contains(target.as_str())
                    || self.lent.contains(&target.as_str()) => {}
                // Имя не модуля — элемент корня, в том числе переэкспортированный из верхнего.
                None => upward(ROOT, reference.line),
            }
        }
        for line in references.root_imports {
            upward(ROOT, line);
        }
        for reference in references.crates {
            if banned.contains(&reference.name.as_str()) {
                findings.push(Finding {
                    rule: "extern",
                    file: file.path.clone(),
                    target: reference.name,
                    line: reference.line,
                });
            }
        }
    }
}
