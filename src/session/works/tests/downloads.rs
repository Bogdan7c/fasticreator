//! Скачивание моделей: одно на всех, и на место модель встаёт, только пока её ждут.
use super::*;

/// Отменённое скачивание уходит не сразу: оно ждёт ответа сети. Второй заказ той же модели ждёт его, а не получает отказ, что папка занята.
#[test]
fn an_order_waits_until_a_cancelled_download_is_gone() {
    let bench = Bench::new();
    bench.models.leave_slowly();
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    assert_eq!(bench.ended(first), JobState::Cancelled);
    let second = bench.orders(bench.owner, models::FETCH, input);
    bench.wait(second, "второй взялся", is_running);
    std::thread::sleep(Duration::from_millis(50));
    let state = bench.job(second).state;
    assert!(is_running(&state), "{state:?}");
    bench.models.let_go(HOLDER);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
}

/// Две программы просят одну и ту же сеть, у второй — вместе с другой. Качают её один раз, долю видят обе, и готово у обеих.
#[test]
fn two_orders_of_one_model_download_it_once() {
    let bench = Bench::new();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::Network]);
    let first = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    bench.models.wait_for(HOLDER);
    let second = bench.orders(guest, models::FETCH, json!({ "models": [HOLDER, EDGE] }));
    bench.wait(second, "второй заказ взят", is_running);
    bench.models.bring(HOLDER, 20_000_000);
    let has_share = |state: &JobState| matches!(state, JobState::Running { progress: Some(share) } if *share > 0.1);
    bench.wait(first, "доля", has_share);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    bench.models.finish(EDGE, Ok(()));
    let JobState::Done { result } = bench.ended(second) else {
        panic!("второй заказ не дождался");
    };
    assert_eq!(result.unwrap()["models"], json!([HOLDER, EDGE]));
    assert_eq!(bench.models.started(), [HOLDER, EDGE]);
}

/// Первый передумал: второй не остаётся ни с чем, а продолжает с того же места.
#[test]
fn an_order_goes_on_when_the_one_it_waited_for_is_cancelled() {
    let bench = Bench::new();
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let second = bench.orders(bench.owner, models::FETCH, input);
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    assert_eq!(bench.ended(first), JobState::Cancelled);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert_eq!(bench.models.started(), [HOLDER, HOLDER]);
}

/// Каждая беда скачивания называется по-своему, а путей и слов системы заказчик не видит.
#[test]
fn a_failed_download_says_what_happened() {
    let bench = Bench::new();
    let network = StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    };
    let disk = StoreError::Disk {
        path: "/home/anna/models".into(),
        source: std::io::ErrorKind::PermissionDenied.into(),
    };
    let space = StoreError::NoSpace { needed: 7, free: 3 };
    for (error, expected) in [
        (network, reasons::MODEL_NETWORK),
        (StoreError::Damaged("model".into()), reasons::MODEL_DAMAGED),
        (space, reasons::MODEL_NO_SPACE),
        (StoreError::Busy, reasons::MODEL_BUSY),
        (disk, reasons::MODEL_NOT_STORED),
        (StoreError::Crashed, reasons::CRASHED),
    ] {
        let job = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
        bench.models.finish(HOLDER, Err(error));
        let state = bench.ended(job);
        assert_eq!(why(&state), expected);
        let JobState::Failed { refusal } = state else {
            unreachable!("причина уже названа");
        };
        assert_eq!(refusal.details["model"], HOLDER);
        assert!(!format!("{refusal:?}").contains("anna"));
        if expected == reasons::MODEL_NO_SPACE {
            assert_eq!(
                (&refusal.details["needed"], &refusal.details["free"]),
                (&json!(7), &json!(3))
            );
        }
    }
    for wrong in [
        json!({ "models": ["no-such-model"] }),
        json!({ "models": [] }),
    ] {
        let refused = bench.acts(bench.owner, models::FETCH, wrong).unwrap_err();
        assert_eq!(reason(&refused), reasons::MODEL_UNKNOWN);
    }
}

/// Скачанное есть сразу, а скачали, но на диске не оказалось — это не «готово».
#[test]
fn done_means_the_model_is_here() {
    let bench = Bench::new();
    bench.models.put(EDGE, Presence::Ready);
    let ready = bench.orders(bench.owner, models::FETCH, json!({ "models": [EDGE] }));
    assert!(matches!(bench.ended(ready), JobState::Done { .. }));
    assert!(bench.models.started().is_empty());
}
