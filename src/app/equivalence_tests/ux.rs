//! Регрессия вида: кнопку назвали иначе, панель убрали — сценарий программы остаётся зелёным, а рука по прежним местам
//! честно не находит свою ручку.
use super::{
    compare::{differences, run},
    intents::{self, Intent},
    stand::{Look, Way},
};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Слова, которыми рука падает, когда ручки нет на прежнем месте.
const NOT_FOUND: [&str; 2] = ["No nodes found", "поле числа"];

fn outlives(intent: &Intent, look: Look) {
    let start = (intent.start)();
    let (by_hand_before, _) = run(Way::Hand, intent, &start, Look::Usual);
    let (by_program_after, _) = run(Way::Program, intent, &start, look);
    let found = differences(Way::Program, &by_hand_before, &by_program_after);
    assert!(
        found.is_empty(),
        "{}: программа заметила новый вид:\n{}",
        intent.name,
        found.join("\n")
    );
    let by_hand_after = catch_unwind(AssertUnwindSafe(|| run(Way::Hand, intent, &start, look)));
    let why = by_hand_after.err().expect("рука не заметила нового вида");
    let why = why
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| why.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(
        NOT_FOUND.iter().any(|words| why.contains(words)),
        "{}: рука упала не на пропавшей ручке: {why}",
        intent.name
    );
}

#[test]
fn a_hidden_inspector_does_not_break_the_program() {
    outlives(intents::DIM, Look::NoInspector);
}

#[test]
fn renamed_menu_rows_do_not_break_the_program() {
    outlives(intents::ACCEPT, Look::OtherWords);
}

#[test]
fn a_renamed_button_does_not_break_the_program() {
    outlives(intents::CUT_WORD, Look::OtherWords);
}
