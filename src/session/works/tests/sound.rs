//! Баланс звука: что ему помеха, а что нет.
use super::*;

/// Рука ведёт ползунок: готовый баланс ждёт её, а звуковой поток тем временем делает следующее.
#[test]
fn a_result_waits_for_the_hand_and_the_row_does_not() {
    let bench = Bench::new();
    let session = bench.host.session();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::EditDirectly]);
    let place = crate::model::project::Place::MAIN;
    session.begin_gesture(bench.owner, place).unwrap();
    let first = bench.orders(bench.owner, balance::BALANCE, podcast());
    let is_counted = |state: &JobState| matches!(state, JobState::Running { progress: Some(share) } if *share > 0.2);
    bench.wait(first, "первый считают", is_counted);
    // Посчитать то же второй раз можно, только если поток не стоит у чужой руки.
    let second = bench.orders(guest, balance::BALANCE, json!({ "loudness": -20.0 }));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert!(!bench.job(first).state.is_over(), "рука ещё ведёт");
    let after = bench.master();
    session.cancel_gesture(bench.owner).unwrap();
    // Монтаж уже звучит иначе: первый итог к нему не относится.
    assert_eq!(bench.ended(first), JobState::Outdated);
    assert_eq!(bench.master(), after);
}

/// Рука отпустила: дождавшийся её баланс ложится. А файл встаёт и посреди жеста: он нашёлся сам по себе.
#[test]
fn a_waiting_result_lands_when_the_hand_lets_go() {
    let bench = Bench::new();
    let session = bench.host.session();
    let place = crate::model::project::Place::MAIN;
    session.begin_gesture(bench.owner, place).unwrap();
    let voice = fake::voice();
    let found = bench.relink(voice.to_str().unwrap());
    let relinking = bench.orders(bench.owner, relink::RELINK, found);
    assert!(matches!(bench.ended(relinking), JobState::Done { .. }));
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    let before = bench.host.revision();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bench.host.revision(), before, "под рукой не правят");
    session.cancel_gesture(bench.owner).unwrap();
    assert!(matches!(bench.ended(balancing), JobState::Done { .. }));
}

/// Метка в стороне расчёту не мешает, а громкость дорожки — уже другой вход: не применяется ничего.
#[test]
fn only_what_is_heard_makes_the_balance_outdated() {
    for is_heard in [false, true] {
        let gate = Gate::default();
        let bench = Bench::with(|tools| {
            let gate = Some(gate.clone());
            tools.workshop = Arc::new(NoCard {
                gate,
                ..NoCard::default()
            });
        });
        let before = bench.master();
        let job = bench.orders(bench.owner, balance::BALANCE, podcast());
        gate.wait_for_work();
        if is_heard {
            bench.turns_down();
        } else {
            bench.person(EditorCommand::AddMarker { at: Time::ZERO });
        }
        gate.open();
        let state = bench.ended(job);
        if is_heard {
            assert_eq!(state, JobState::Outdated);
            assert_eq!(bench.master(), before);
        } else {
            let JobState::Done { result } = state else {
                panic!("метка помешала: {state:?}");
            };
            let told = result.unwrap();
            let loudness = told[balance::LOUDNESS].as_f64().unwrap();
            assert!((loudness + 16.0).abs() < 0.3, "{loudness}");
            assert_eq!(told["revision"], bench.host.revision().0);
            assert_ne!(bench.master(), before);
            // Одна запись истории: одна отмена возвращает всё.
            bench.host.session().undo(bench.owner).unwrap();
            assert_eq!(bench.master(), before);
            assert_eq!(bench.document().markers().len(), 1);
        }
    }
}

/// Всё уже стоит как надо: работа кончается готовым, а в истории от неё ни следа.
#[test]
fn a_second_balance_has_nothing_to_change() {
    let bench = Bench::new();
    let first = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    let revision = bench.host.revision();
    let second = bench.orders(bench.owner, balance::BALANCE, podcast());
    let JobState::Done { result } = bench.ended(second) else {
        panic!("второй баланс не вышел");
    };
    assert_eq!(result.unwrap()["revision"], revision.0);
    assert_eq!(bench.host.revision(), revision);
}

/// Монтаж без звука и громкость, какой не бывает, — отказы, а не правки.
#[test]
fn a_balance_of_nothing_is_an_honest_refusal() {
    let bench = Bench::new();
    let wrong = bench.acts(bench.owner, balance::BALANCE, json!({ "loudness": 3.0 }));
    let wrong = wrong.unwrap_err();
    assert_eq!(reason(&wrong), operations::reasons::VALUE_OUT_OF_RANGE);
    assert_eq!(wrong.field.as_deref(), Some("loudness"));
    let silent = TrackState::Muted(true);
    bench.person(EditorCommand::SetTrackState {
        track: bench.track,
        state: silent,
    });
    let before = bench.host.revision();
    let job = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert_eq!(why(&bench.ended(job)), reasons::SOUND_SILENT);
    assert_eq!(bench.host.revision(), before);
}
