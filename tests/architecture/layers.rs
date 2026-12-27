//! Направления зависимостей внутри `src`, пока крейты из контрактов не вынесены.

use super::{Problem, paths, ratchet::Finding, source::SourceFile};
use std::collections::BTreeSet;

/// Модули `src/main.rs` снизу вверх: модуль называет только те, что стоят раньше него.
/// Порядок — это и есть разрешённые направления, поэтому цикл между модулями невозможен без строки
/// в списке исключений. Переставить модуль можно осознанной правкой этого списка.
const ORDER: &[&str] = &[
    // Будущий крейт `document`.
    "atomic_file",
    "personal_home",
    "lut_file",
    "model",
    "spoken",
    "project_file",
    "editor",
    "saving",
    // Будущий крейт `engine`.
    "media",
    "engine",
    "sound_balance",
    // Умолчания владельца для движка; окно их только хранит.
    "preferences",
    "helper_channel",
    "effect_trial",
    "export",
    "cache_making",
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
    "ui",
    "app",
    "shell",
];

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
        &[
            "atomic_file",
            "personal_home",
            "lut_file",
            "saving",
            "model",
            "spoken",
            "project_file",
            "editor",
        ],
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

/// Цель находки, когда модуль называет не соседа, а саму программу: её корень стоит выше всех.
const ROOT: &str = "crate";

pub fn check(program: &[SourceFile], findings: &mut Vec<Finding>, problems: &mut Vec<Problem>) {
    let watched: Vec<&str> = [WINDOW, CARD_AND_MEDIA].concat();
    let rank = |name: &str| ORDER.iter().position(|module| *module == name);
    let present: BTreeSet<&str> = program
        .iter()
        .filter_map(|file| file.module.first().map(String::as_str))
        .collect();
    for file in program {
        // Корень программы собирает всё остальное и под правила не попадает.
        let Some(module) = file.module.first() else {
            continue;
        };
        let Some(own) = rank(module) else {
            continue;
        };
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
            match rank(target) {
                Some(theirs) if theirs > own => upward(target, reference.line),
                // Имя не модуля — элемент `main.rs`, в том числе переэкспортированный из верхнего.
                None if !present.contains(target.as_str()) => upward(ROOT, reference.line),
                _ => {}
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
    for module in &present {
        if rank(module).is_none() {
            problems.push(Problem {
                rule: "direction",
                message: format!(
                    "модуля `{module}` нет в порядке модулей: поставьте его в `ORDER` файла \
                     tests/architecture/layers.rs ниже всех, кто его называет"
                ),
            });
        }
    }
    for module in ORDER.iter().filter(|module| !present.contains(*module)) {
        problems.push(Problem {
            rule: "direction",
            message: format!(
                "список устарел: модуля `{module}` в программе нет — уберите его из `ORDER`"
            ),
        });
    }
}
