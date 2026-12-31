//! Сторож замков. Свободный замок берётся без единого системного вызова, поэтому поймать его на
//! ходу нечем. Зато код вызова карты умещается в нескольких файлах, и видно всё, чем он
//! пользуется: здесь это сверяется со списком разрешённого.

/// Всё, что исполняется внутри вызова карты. Новый файл, который понадобился вызову, вносят сюда
/// вместе с путём к нему в [`KNOWN`].
const SOURCES: [(&str, &str); 5] = [
    ("callback.rs", include_str!("../callback.rs")),
    ("intake.rs", include_str!("../intake.rs")),
    ("dial.rs", include_str!("../dial.rs")),
    ("clock.rs", include_str!("../../clock.rs")),
    ("soft_edge.rs", include_str!("../../../audio/soft_edge.rs")),
];

/// Чем этим файлам можно пользоваться. Ничто отсюда не ждёт, а за памятью следит `guard`.
const KNOWN: [&str; 13] = [
    "std::sync::Arc",
    "std::sync::atomic",
    "std::time",
    // Очередь на одного писателя и одного читателя: оба идут без ожидания.
    "rtrb::Consumer",
    // Просто числа.
    "super::CHANNELS",
    "crate::time::MediaTime",
    "crate::audio::CardReport",
    "crate::audio::Hauled",
    "std::mem::take",
    // Эти четыре сами лежат в [`SOURCES`].
    "super::dial::Dial",
    "super::intake::Intake",
    "crate::playback::clock::AudioClock",
    "crate::audio::SoftEdge",
];

/// Чужой код, который приходит и без пути: проверить его здесь нельзя.
const UNKNOWN_CODE: [&str; 3] = ["Fn", "FnMut", "FnOnce"];

/// Рабочий код файла: без комментариев и без проверок. Проверки, которые лежат в своём файле, рабочего кода не заканчивают.
pub(super) fn working_code(source: &str) -> String {
    let working = source.split("#[cfg(test)]\nmod tests {").next();
    let lines = working.unwrap_or_default().lines();
    let lines = lines.map(|line| line.split("//").next().unwrap_or_default());
    lines.collect::<Vec<_>>().join("\n")
}

const fn is_name(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_'
}

/// Имя или целый путь в начале кода, вместе со скобками: `std::{sync::Arc, time}`.
fn first_path(code: &str) -> &str {
    let mut depth = 0usize;
    let end = code.find(|letter| {
        let is_outside = depth == 0;
        match letter {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        is_outside && letter != '{' && letter != ':' && !is_name(letter)
    });
    &code[..end.unwrap_or(code.len())]
}

/// Разворачивает скобки: каждый путь целиком.
fn unfold(prefix: &str, path: &str, unfolded: &mut Vec<String>) {
    let Some((head, inside)) = path.split_once('{') else {
        let last = path.trim();
        if !last.is_empty() {
            unfolded.push(format!("{prefix}{last}").replace("::self", ""));
        }
        return;
    };
    let prefix = format!("{prefix}{}", head.trim());
    let inside = inside.trim_end().strip_suffix('}').unwrap_or(inside);
    let mut depth = 0usize;
    let branches = inside.split(|letter| {
        match letter {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        letter == ',' && depth == 0
    });
    branches.for_each(|branch| unfold(&prefix, branch, unfolded));
}

fn is_known(path: &str) -> bool {
    let mut rests = KNOWN.iter().filter_map(|known| path.strip_prefix(known));
    rests.any(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// Всё, что код берёт со стороны, но чего нет в списке разрешённого.
fn strangers(source: &str) -> Vec<String> {
    /// Числовые типы пишутся с маленькой буквы, как и модули.
    const NUMBERS: [&str; 6] = ["f32", "f64", "i64", "u32", "u64", "usize"];
    let code = working_code(source);
    let mut found = Vec::new();
    let mut rest = code.as_str();
    while let Some(start) = rest.find(is_name) {
        rest = &rest[start..];
        let path = first_path(rest);
        let root = path.split(':').next().unwrap_or_default();
        if path.contains("::") {
            // Своё имя с большой буквы попало в файл через `use`, а путь оттуда уже проверен.
            let is_module = root.starts_with(|letter: char| letter.is_ascii_lowercase());
            if is_module && !NUMBERS.contains(&root) {
                unfold("", path, &mut found);
            }
            rest = &rest[path.len()..];
        } else {
            rest = &rest[root.len()..];
            // `println!` тоже берёт замок.
            let is_macro = ["!(", "![", "!{"].iter().any(|call| rest.starts_with(call));
            if is_macro || UNKNOWN_CODE.contains(&root) {
                found.push(root.to_owned());
            }
        }
    }
    found.retain(|path| !is_known(path));
    found
}

#[test]
fn the_code_of_the_card_call_has_no_way_to_wait() {
    for (file, source) in SOURCES {
        assert!(!working_code(source).trim().is_empty(), "{file}");
        assert_eq!(strangers(source), Vec::<String>::new(), "{file}");
    }
}

/// Сторож видит замок, в каком бы виде его ни принесли.
#[test]
fn the_watch_notices_every_way_to_bring_a_lock() {
    for (lock, named) in [
        (
            "static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());",
            "std::sync::Mutex",
        ),
        (
            "use std::{\n    sync::{\n        Arc, Mutex,\n    },\n    time::Duration,\n};",
            "std::sync::Mutex",
        ),
        ("use std::sync::*;", "std::sync::"),
        ("use std::sync::{self, Arc};", "std::sync"),
        ("std::thread::sleep(period);", "std::thread::sleep"),
        ("use parking_lot::RwLock;", "parking_lot::RwLock"),
        (
            "use super::speakers::Speakers;",
            "super::speakers::Speakers",
        ),
        ("println!(\"карта просит звук\");", "println"),
        ("hook: Box<dyn FnMut()>,", "FnMut"),
    ] {
        let (_, callback) = SOURCES[0];
        let spoiled = format!("{lock}\n{callback}");
        let found = strangers(&spoiled);
        assert!(found.iter().any(|path| path == named), "{lock}: {found:?}");
    }
    let harmless = "use std::sync::{Arc, atomic::{AtomicU64, Ordering}}; // std::sync::Mutex";
    assert_eq!(strangers(harmless), Vec::<String>::new());
}
