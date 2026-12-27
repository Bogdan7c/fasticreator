//! Пример каждой операции исполняется на демо-проекте и меняет его.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, run};
use operations::Operation;

#[test]
fn every_example_really_edits_the_demo() {
    let demo = Demo::new();
    let mut failed = Vec::new();
    for operation in Operation::all() {
        match run(&demo.project, &[demo.example(operation)]) {
            Ok(done) if done.changes.iter().all(|change| change.is_unchanged()) => {
                failed.push(format!("{}: ничего не изменила", operation.name));
            }
            Ok(_) => {}
            Err(refusal) => failed.push(format!("{}: {refusal:?}", operation.name)),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
