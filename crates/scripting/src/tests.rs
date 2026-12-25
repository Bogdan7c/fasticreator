//! Сценарий считает, ошибается и не вылезает за рамки.

use super::*;

const LIMITS: Limits = Limits {
    time: Duration::from_millis(300),
    memory_bytes: 16 << 20,
};
const WORDS: &str = "const built = []; const put = (thing) => { if (thing === undefined) throw new Error('put needs a thing'); built.push(thing); };";

fn build(source: &str) -> Result<String, ScriptError> {
    let script = Script {
        words: WORDS,
        source,
        result: "built",
    };
    run(script, LIMITS)
}

fn failure(source: &str) -> (String, Option<u32>) {
    match build(source) {
        Err(ScriptError::Failed { message, line }) => (message, line),
        other => panic!("ждали ошибку сценария, вышло {other:?}"),
    }
}

#[test]
fn a_script_builds_with_the_words_it_was_given() {
    let built = build("for (let i = 0; i < 3; i++) put({ x: i * 10, name: `№${i}` });");
    let expected = r#"[{"x":0,"name":"№0"},{"x":10,"name":"№1"},{"x":20,"name":"№2"}]"#;
    assert_eq!(built.as_deref(), Ok(expected));
}

#[test]
fn an_error_names_its_line_in_the_script() {
    let (message, line) = failure("put(1);\n\nputt(2);\n");
    assert!(message.contains("putt"), "{message}");
    assert_eq!(line, Some(3));
    // Ошибку нашло слово, но виновата строка сценария, а не слова.
    assert_eq!(
        failure("put(1);\nput();"),
        ("put needs a thing".into(), Some(2))
    );
    // Опечатка в самом языке.
    assert_eq!(failure("put(1);\nput(;").1, Some(2));
}

#[test]
fn an_endless_loop_is_stopped() {
    assert_eq!(build("while (true) {}"), Err(ScriptError::TooLong));
    // Поймать остановку и продолжить нельзя.
    let stubborn = "while (true) { try { while (true) {} } catch (error) {} }";
    assert_eq!(build(stubborn), Err(ScriptError::TooLong));
}

#[test]
fn a_greedy_script_runs_out_of_memory_not_the_computer() {
    assert!(build("const rows = []; while (true) rows.push(new Array(1000).fill(1));").is_err());
}

#[test]
fn there_is_no_clock_no_net_and_no_hidden_code() {
    let outside = [
        "Date",
        "performance",
        "fetch",
        "require",
        "process",
        "setTimeout",
        "eval",
        "Function",
    ];
    for word in outside {
        assert_eq!(
            build(&format!("put(typeof {word});")).as_deref(),
            Ok(r#"["undefined"]"#),
            "{word}"
        );
    }
    for sample in [
        "() => {}",
        "function* () {}",
        "async () => {}",
        "async function* () {}",
    ] {
        let made = build(&format!("put(({sample}).constructor('return 1')());"));
        assert!(made.is_err(), "{sample}: {made:?}");
    }
    assert!(build("import fs from 'fs'; put(1);").is_err());
}

#[test]
fn chance_is_the_same_every_time() {
    let script = "for (let i = 0; i < 5; i++) put(Math.random());";
    let first = build(script);
    assert!(first.is_ok());
    assert_eq!(first, build(script));
    assert_ne!(
        build("put(Math.random() === Math.random());").as_deref(),
        Ok("[true]")
    );
}
