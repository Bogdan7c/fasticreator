//! Правила архитектуры как часть обычного `cargo test`. Сами правила — в `tests/architecture/`,
//! их же запускает `cargo xtask check` без сборки приложения.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

// Часть правил (профили по системам, копия с поломкой) нужна только `cargo xtask`.
#[allow(dead_code)]
#[path = "architecture/mod.rs"]
mod rules;

use std::{fs, path::Path};

#[test]
fn architecture_holds_and_exception_lists_are_current() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let report = rules::check(root, rules::Lockfile::MustMatch).unwrap();
    if report.graph == rules::crates::Graph::HostOnly {
        eprintln!("{}", rules::HOST_ONLY_NOTE);
    }
    println!("правила ждут крейты: {}", report.waiting_crates.join(", "));
    let problems: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// Детектор видит настоящие обращения, в том числе внутри макросов, и не видит комментариев, строк и тестов.
#[test]
fn only_production_references_count() {
    let root = std::env::temp_dir().join(format!("fasticut-arch-{}", std::process::id()));
    let model = root.join("src/model");
    fs::create_dir_all(&model).unwrap();
    fs::write(root.join("src/main.rs"), "mod model; mod app; fn main() {}").unwrap();
    fs::write(root.join("src/app.rs"), "").unwrap();
    fs::write(
        model.join("mod.rs"),
        r##"
        mod seen;
        // crate::app::Commented
        /* crate::app::Blocked /* вложенный */ */
        const TEXT: &str = r#"crate::app::Quoted"#;
        #[cfg(test)]
        mod hidden;
        #[cfg(all(test, unix))]
        fn helper<A, B>() { crate::app::OnlyTests }
        struct Kept { #[cfg(test)] probe: crate::app::Probe, size: usize }
        "##,
    )
    .unwrap();
    fs::write(
        model.join("seen.rs"),
        "use super::super::{app::{self as window, Thing}, model};\n\
         fn run(value: u8) -> bool { matches!(value, crate::app::LIMIT) }",
    )
    .unwrap();

    let program = rules::source::load_program(&root).unwrap();
    let mut found: Vec<String> = program
        .iter()
        .flat_map(|file| rules::paths::references(file, &[]).modules)
        .map(|reference| format!("{}:{}", reference.path.join("::"), reference.line))
        .filter(|reference| reference.starts_with("app"))
        .collect();
    found.sort();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(found, ["app::LIMIT:2", "app::Thing:1", "app::self:1"]);
}
