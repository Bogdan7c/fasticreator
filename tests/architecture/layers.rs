//! Направления зависимостей внутри `src`, пока крейты из контрактов не вынесены, и внутри `engine` и `document`.

use super::{Problem, paths, ratchet::Finding, source::SourceFile};
use std::collections::BTreeSet;

/// Модули `src/main.rs` снизу вверх: модуль называет только те, что стоят раньше него.
/// Порядок — это и есть разрешённые направления, поэтому цикл между модулями невозможен без строки
/// в списке исключений. Переставить модуль можно осознанной правкой этого списка.
const ORDER: &[&str] = &[
    // Чистое: понадобится ядру, а движку уже нужно.
    "terminal",
    "personal_home",
    "identity",
    "lut_file",
    "saving",
    // Умолчания владельца для движка; окно их только хранит.
    "preferences",
    // Чистое о чужих файлах: этим пользуются и службы сессии.
    "captions",
    "drawings",
    "disk_news",
    "file_watch",
    // Документ и его клиенты: окно, сервис и чужие программы подключаются сюда.
    "session",
    // Будущий крейт `core`: полки, библиотека, сценарии.
    "personal_file",
    "refusal_words",
    // Конец работы одинаков у окна и у службы.
    "ending",
    "desktop",
    "font_shelf",
    "curve_shelf",
    "title_styles",
    "template_shelf",
    "effect_presets",
    "effect_library",
    "library",
    "scene",
    // Программа с окном.
    "theme",
    "config",
    "painter",
    "gpu_textures",
    "timeline",
    "workspace",
    // Личные полки: их хозяин спрашивает настройки, где держать шаблоны.
    "shelves",
    "state",
    "widgets",
    // Проверка отчёта о беде: ни окна, ни проекта ей не нужно.
    "report_check",
    // Служба без окна: берёт у программы одни настройки.
    "serve",
    "ui",
    "app",
    "shell",
];

/// Модули `crates/document/src/lib.rs` снизу вверх. Программа берёт их в корне (`use document::{model, …}`)
/// и зовёт по-прежнему `crate::model::…`: для неё они ниже любого своего модуля.
const DOCUMENT_ORDER: &[&str] = &[
    "disk",
    "file_look",
    "atomic_file",
    "file_lock",
    "file_stamp",
    "model",
    "project_file",
    "editor",
];

/// Модули `crates/engine/src/lib.rs`, которые программа берёт в корне по тому же правилу; сам крейт — тоже.
const ENGINE_LENT: &[&str] = &[
    "engine",
    "black_box",
    "cache_making",
    "effect_trial",
    "export",
    "media",
    "sound_balance",
    "spoken",
];

/// Модули `crates/engine/src/lib.rs` снизу вверх.
const ENGINE_ORDER: &[&str] = &[
    // Как чужой поток отвечает спящему.
    "answering",
    // Место кеша, язык помощников и журнал.
    "cache_folder",
    "cache_kind",
    "cache_gate",
    "cache_care",
    "refusal",
    "helper_channel",
    "helpers",
    "journal",
    "black_box",
    "coder",
    // Что известно об этой видеокарте, эффектах и моделях.
    "recipe_check",
    "file_paces",
    "format_trials",
    "frame_costs",
    "detail_pace",
    "effect_permits",
    "models",
    "sound_graphs",
    // Чего просят у движка окно и библиотека.
    "media",
    "playback",
    // Монтаж: см. `MONTAGE`.
    "cutouts",
    "smooth_frames",
    "shelves",
    "steady_making",
    "parts",
    "copies_guide",
    "shapes",
    "titles",
    "motion",
    "effect_past",
    "masks",
    "effects",
    "frame_look",
    "automation",
    "solids",
    "plan",
    "timeline",
    // Разбор файлов и речь.
    "provider",
    "spoken",
    "speech",
    // Что считают по готовому монтажу.
    "made_sounds",
    "ears",
    "sound_balance",
    "face_finding",
    "object_finding",
    "object_tracking",
    "surface_finding",
    "mask_making",
    "voice_cleaning",
    "recorder",
    "ahead",
    // Работа в отдельном процессе.
    "effect_trial",
    // Весь монтаж разом: для помощников и для клиентов ядра.
    "broken_physics",
    "whole_montage",
    "cache_making",
    "export",
    // Порты сессии: что из всего этого видят клиенты.
    "ports",
];

/// Части одного целого: монтаж собирают, спрашивая друг друга. Клип плана несёт с собой физику, физика считает по плану,
/// а таймлайн переводит обоих на язык `media-engine`.
const MONTAGE: &[&str] = &[
    "cutouts",
    "smooth_frames",
    "shelves",
    "steady_making",
    "parts",
    "copies_guide",
    "shapes",
    "titles",
    "motion",
    "effect_past",
    "masks",
    "effects",
    "frame_look",
    "automation",
    "solids",
    "plan",
    "timeline",
];

/// Инструменты слушают монтаж, а движения монтажа — инструменты.
const HEARING: &[&str] = &["made_sounds", "ears"];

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
        &["personal_home", "lut_file", "saving"],
        &[WINDOW, CARD_AND_MEDIA],
    ),
    (&["preferences"], &[WINDOW]),
    (
        &[
            "personal_file",
            "file_watch",
            "disk_news",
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
    /// Группы модулей, которым позволено называть друг друга, где бы они ни стояли.
    tied: &'static [&'static [&'static str]],
    /// Что корень крейта берёт из крейтов ниже.
    lent: &'static [Lent],
}

/// Имена чужого крейта в корне этого: они стоят под всеми модулями, кроме названных.
struct Lent {
    names: &'static [&'static str],
    /// Кому этот крейт знать незачем: модули ниже него по смыслу.
    closed_to: &'static [&'static str],
}

const PROGRAM: Order = Order {
    title: "программе",
    list: "ORDER",
    modules: ORDER,
    tied: &[],
    lent: &[
        Lent {
            names: DOCUMENT_ORDER,
            closed_to: &[],
        },
        Lent {
            names: ENGINE_LENT,
            closed_to: &["personal_home", "identity", "lut_file", "saving"],
        },
    ],
};

const ENGINE: Order = Order {
    title: "крейте `engine`",
    list: "ENGINE_ORDER",
    modules: ENGINE_ORDER,
    tied: &[MONTAGE, HEARING],
    lent: &[Lent {
        names: DOCUMENT_ORDER,
        closed_to: &[],
    }],
};

const DOCUMENT: Order = Order {
    title: "крейте `document`",
    list: "DOCUMENT_ORDER",
    modules: DOCUMENT_ORDER,
    tied: &[],
    lent: &[],
};

pub fn check(
    program: &[SourceFile],
    engine: &[SourceFile],
    document: &[SourceFile],
    findings: &mut Vec<Finding>,
    problems: &mut Vec<Problem>,
) {
    PROGRAM.check(program, findings, problems);
    ENGINE.check(engine, findings, problems);
    DOCUMENT.check(document, findings, problems);
}

impl Order {
    fn rank(&self, name: &str) -> Option<usize> {
        self.modules.iter().position(|module| *module == name)
    }

    fn are_tied(&self, one: &str, other: &str) -> bool {
        let mut groups = self.tied.iter();
        groups.any(|group| group.contains(&one) && group.contains(&other))
    }

    /// Дан ли модулю `own` чужой крейт под именем `name`. `None` — такого имени корню никто не давал.
    fn lends(&self, name: &str, own: &str) -> Option<bool> {
        let lent = self.lent.iter().find(|lent| lent.names.contains(&name))?;
        Some(!lent.closed_to.contains(&own))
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
                Some(theirs) if theirs > own && !self.are_tied(module, target) => {
                    upward(target, reference.line);
                }
                Some(_) => {}
                None if self.lends(target, module) == Some(false) => {
                    upward(target, reference.line);
                }
                None if present.contains(target.as_str())
                    || self.lends(target, module).is_some() => {}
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
