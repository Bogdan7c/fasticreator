//! Пока о строке пишут, щелчок по ней уходит всегда, даже совпавший с показанным: на карточке тогда ещё прежнее, и без
//! этого отменить прошенное было бы нечем. Надписи названы здесь словами, как их читает человек.
use super::{closing::Opened, *};

const SAVING: &str = "Saving…";

/// Щелчок по ответу в строке права, записи которого не ждут.
fn answer_unanswered(window: &mut Window, right: Right, label: &str) {
    press_unanswered(window, |window| {
        let button = right_row(window, right).get_by_label(label);
        button.scroll_to_me();
        button.rect()
    });
}

fn press_named(window: &mut Window, label: &str) {
    press_unanswered(window, |window| {
        let button = window.harness.get_by_label(label);
        button.scroll_to_me();
        button.rect()
    });
}

/// «Yes» ещё пишется, на переключателе прежнее «No», и по нему щёлкают: выдавать не надо.
#[test]
fn a_no_said_while_yes_is_being_written_wins() {
    let mut opened = Opened::new();
    press(&mut opened.bench.window, ALL_RIGHTS);
    right_line(&mut opened.bench.window, Right::Network);
    let lock = opened.lock();
    let window = &mut opened.bench.window;
    answer_unanswered(window, Right::Network, "Yes");
    assert!(is_shown(window, SAVING), "о записи не сказано");
    answer_unanswered(window, Right::Network, "No");
    drop(lock);
    window.settle();
    let rulings = view(window).rulings;
    let network = rulings.iter().find(|own| own.right == Right::Network);
    assert_eq!(network.unwrap().decision, Decision::Deny);
    assert!(!is_shown(window, SAVING), "записано, а строка ждёт");
}

/// То же в карточке роли: она показывает записанное, а незаписанное не показывает вовсе.
#[test]
fn a_no_said_in_a_role_while_yes_is_being_written_wins() {
    let mut opened = Opened::new();
    let window = &mut opened.bench.window;
    let from = view(window).connector.id;
    let name = "Editor".to_owned();
    let made = window
        .app()
        .door
        .carry_out(DoorAction::MakeRole { name, from });
    assert_eq!(made, Ok(DoorAnswer::Done));
    window.settle();
    press(window, "Change role…");
    right_line(window, Right::Network);
    let lock = opened.lock();
    let window = &mut opened.bench.window;
    answer_unanswered(window, Right::Network, "Yes");
    assert!(is_shown(window, SAVING), "о записи не сказано");
    answer_unanswered(window, Right::Network, "No");
    drop(lock);
    window.settle();
    let role = window.app().door_view().roles[0].role.clone();
    let mut network = role.grants.iter().filter(|own| own.right == Right::Network);
    assert!(
        network.all(|own| own.decision == Decision::Deny),
        "роль выдала отменённое: {:?}",
        role.grants
    );
}

/// «Turn on» ещё пишется, на карточке «выключен»: передумать есть чем.
#[test]
fn turn_off_takes_back_a_turn_on_that_is_being_written() {
    let mut opened = Opened::new();
    press(&mut opened.bench.window, "Turn off");
    let lock = opened.lock();
    let window = &mut opened.bench.window;
    press_named(window, "Turn on");
    press_named(window, "Turn off");
    drop(lock);
    window.settle();
    assert!(
        !view(window).connector.is_on,
        "программу включили вопреки «Turn off»"
    );
}
