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
    let program = program_of(
        "references",
        &[
            (
                "mod.rs",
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
            ),
            (
                "seen.rs",
                "use super::super::{app::{self as window, Thing}, model};\n\
                 fn run(value: u8) -> bool { matches!(value, crate::app::LIMIT) }",
            ),
        ],
    );

    assert_eq!(
        app_references(&program),
        ["app::LIMIT:2", "app::Thing:1", "app::self:1"]
    );
}

/// Вырезание тестового элемента не захватывает рабочий код за ним, даже когда элемент начинается с
/// приставок `const`, `unsafe`, `extern`.
#[test]
fn code_after_a_test_only_item_is_still_checked() {
    let program = program_of(
        "after-tests",
        &[(
            "mod.rs",
            "struct Desk;
             impl Desk {
                 #[cfg(test)]
                 const fn absent() -> u8 { 1 }
                 fn follow() { crate::app::AfterConstFn }
             }
             #[cfg(test)]
             unsafe impl Send for Desk {}
             fn after_impl() { crate::app::AfterUnsafeImpl }
             impl Desk {
                 #[cfg(test)]
                 pub(crate) const unsafe extern \"C\" fn raw() {}
                 fn follow_raw() { crate::app::AfterExternFn }
             }
             fn body() {
                 #[cfg(test)]
                 let probe: Map<u8, u8> = Probe { at: crate::app::InTestLet };
                 crate::app::AfterTestLet;
             }",
        )],
    );

    assert_eq!(
        app_references(&program),
        [
            "app::AfterConstFn:5",
            "app::AfterExternFn:13",
            "app::AfterTestLet:18",
            "app::AfterUnsafeImpl:9",
        ]
    );
}

/// Корень программы, взятый целиком или под другим именем, назван: иначе модули за ним не выследить.
#[test]
fn importing_the_program_root_is_reported() {
    let program = program_of(
        "root-imports",
        &[
            (
                "mod.rs",
                "mod inner;
                 use super::*;
                 use super::super as above;",
            ),
            (
                "inner.rs",
                "use crate::*;
                 use super::super::{self as root};
                 extern crate self as whole;
                 use crate as other;
                 use super::*;
                 pub(crate) fn visible(value: &crate::model::Kept) {}",
            ),
        ],
    );

    let mut found: Vec<String> = program
        .iter()
        .flat_map(|file| {
            let lines = rules::paths::references(file, &[]).root_imports;
            lines
                .into_iter()
                .map(move |line| format!("{}:{line}", file.path))
        })
        .collect();
    found.sort();

    // Строка 5 (`use super::*` внутри `model::inner`) берёт только модуль `model` и разрешена.
    assert_eq!(
        found,
        [
            "src/model/inner.rs:1",
            "src/model/inner.rs:2",
            "src/model/inner.rs:3",
            "src/model/inner.rs:4",
            "src/model/mod.rs:2",
            "src/model/mod.rs:3",
        ]
    );
}

/// Программа из модуля `model` с такими файлами: разбор идёт тем же кодом, что и по настоящей.
fn program_of(name: &str, model_files: &[(&str, &str)]) -> Vec<rules::source::SourceFile> {
    let root =
        std::env::temp_dir().join(format!("fasticreator-arch-{name}-{}", std::process::id()));
    let model = root.join("src/model");
    fs::create_dir_all(&model).unwrap();
    fs::write(root.join("src/main.rs"), "mod model; mod app; fn main() {}").unwrap();
    fs::write(root.join("src/app.rs"), "").unwrap();
    for (file, text) in model_files {
        fs::write(model.join(file), text).unwrap();
    }
    let program = rules::source::load_program(&root).unwrap();
    fs::remove_dir_all(&root).unwrap();
    program
}

fn app_references(program: &[rules::source::SourceFile]) -> Vec<String> {
    let mut found: Vec<String> = program
        .iter()
        .flat_map(|file| rules::paths::references(file, &[]).modules)
        .map(|reference| format!("{}:{}", reference.path.join("::"), reference.line))
        .filter(|reference| reference.starts_with("app"))
        .collect();
    found.sort();
    found
}
