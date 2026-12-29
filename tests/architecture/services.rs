//! Службы, которыми до сих пор распоряжается окно. Новая служба живёт в `src/session/works`: её заказывают действием, двигают свои потоки, а ход и
//! итог видят все (`docs/core/contracts.md`, «Службы»). В `src/app` остаётся рисунок, рука и слова.
//!
//! Службу в окне выдаёт одно из трёх:
//! - свой поток (`thread::Builder`, `thread::spawn`);
//! - опрос по таймеру кадра: срок из `config.background` в просьбе перерисовать окно;
//! - исполнитель, которого окно держит у себя: `dyn` в `src/app/services.rs`.
//!
//! Нынешние перечислены в `exceptions.txt`, и список только убывает. Чего здесь не поймать: чтения готового без таймера и без потока. Такая служба
//! остановилась бы вместе с кадрами, и это видно сразу.

use super::{lexer::Tree, ratchet::Finding, source::SourceFile};

const WINDOW: &str = "src/app/";
/// Где окну собирают его исполнителей.
const EXECUTORS: &str = "src/app/services.rs";

/// Потоки, которые службами не бывают: без них окно не ответит человеку или системе.
const OWN_THREADS: &[(&str, &str)] = &[
    ("src/app/effect_tiles/mod.rs", "рисует картинки плиток"),
    ("src/app/ending.rs", "ждёт просьбы системы закончить"),
    ("src/app/file_dialogs.rs", "держит системный диалог"),
];

/// Сроки, по которым окно меняет только то, что рисует.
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
];

fn is_named(list: &[(&str, &str)], name: &str) -> bool {
    list.iter().any(|(own, _)| *own == name)
}

pub fn check(code: &[SourceFile], findings: &mut Vec<Finding>) {
    for file in code.iter().filter(|file| file.path.starts_with(WINDOW)) {
        let mut found = Vec::new();
        scan(&file.trees, &file.path, &mut found);
        findings.extend(found.into_iter().map(|(target, line)| Finding {
            rule: "service",
            file: file.path.clone(),
            target,
            line,
        }));
    }
}

fn scan(trees: &[Tree], file: &str, found: &mut Vec<(String, u32)>) {
    for (at, tree) in trees.iter().enumerate() {
        if let Tree::Group { trees, .. } = tree {
            scan(trees, file, found);
            continue;
        }
        let Tree::Ident { name, line } = tree else {
            continue;
        };
        // Имя, которое стоит через знак после этого: `thread::Builder`, `background.poll_interval`.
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
            "background" => {
                if let Some(timer) = after(".").filter(|timer| !is_named(OWN_TIMERS, timer)) {
                    found.push((format!("background.{timer}"), *line));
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
