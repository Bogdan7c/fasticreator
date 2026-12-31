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

/// Модель скачана и как раз встаёт на место. Передумали в этот миг — она всё равно встанет, а второй заказ той же ждёт и второй раз за ней не ходит. Узнают о ней раньше, чем
/// работа скажет «готово».
#[test]
fn a_model_on_its_way_is_not_fetched_again() {
    let bench = Bench::new();
    let gate = Gate::default();
    bench.models.before_publishing({
        let gate = gate.clone();
        move || gate.pass()
    });
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.finish(HOLDER, Ok(()));
    gate.wait_for_work();
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    let second = bench.orders(bench.owner, models::FETCH, input);
    bench.wait(second, "второй взялся", is_running);
    let known = bench.engine.known_models().clone();
    let model = known.catalogue().tracking[0].clone();
    assert_eq!(model.id, HOLDER);
    assert_ne!(known.presence(&model), Presence::Ready);
    gate.open();
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    assert_eq!(known.presence(&model), Presence::Ready);
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert_eq!(bench.models.started(), [HOLDER]);
}

/// Работа сказала «готово» — и память о моделях уже знает. Поток, который смотрит на диск по просьбе, здесь не помощник: он мог и зависнуть.
#[test]
fn a_model_is_known_before_its_work_is_done() {
    let mut bench = Bench::new();
    bench.engine.works.lookout = None;
    let known = bench.engine.known_models().clone();
    let model = known.catalogue().tracking[0].clone();
    let input = json!({ "models": [HOLDER] });
    let job = bench.orders(bench.owner, models::FETCH, input);
    bench.models.wait_for(HOLDER);
    assert_ne!(known.presence(&model), Presence::Ready);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    assert_eq!(known.presence(&model), Presence::Ready);
}

/// Скачали всё, но передумали раньше, чем модель встала на место: её как не было, а в другой раз её только сверят.
#[test]
fn a_model_nobody_waits_for_stays_unnamed() {
    let bench = Bench::new();
    let published = Arc::<AtomicBool>::default();
    bench.models.before_publishing({
        let published = Arc::clone(&published);
        move || published.store(true, Ordering::SeqCst)
    });
    let input = json!({ "models": [HOLDER] });
    let job = bench.orders(bench.owner, models::FETCH, input);
    bench.models.wait_for(HOLDER);
    let session = bench.host.session();
    session.cancel_job(bench.owner, job).unwrap();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    bench.quiet(models::FETCH);
    assert!(!published.load(Ordering::SeqCst));
    assert!(!bench.models.is_fetched(HOLDER));
}

/// О том, что узнали на диске, окно будят, а о том, что и так знало, — нет.
#[test]
fn the_window_hears_only_news_about_models() {
    let bench = Bench::new();
    let mut ear = bench.host.ear_for_tick();
    let known = bench.engine.known_models();
    known.tells(ear.waker());
    while ear.has_news() {}
    let version = known.version();
    bench.engine.look_at_models();
    assert_eq!(known.version(), version);
    assert!(!ear.has_news());
    bench.models.put(EDGE, Presence::Ready);
    known.ask_to_look();
    assert!(ear.wait_for_news(PATIENCE), "о модели не сказали");
    assert_ne!(known.version(), version);
}

/// Просили две модели, а передумали, пока первая вставала на место. Она остаётся, а за второй уже не идут.
#[test]
fn the_rest_is_not_fetched_after_a_stop_on_the_way() {
    let bench = Bench::new();
    let gate = Gate::default();
    bench.models.before_publishing({
        let gate = gate.clone();
        move || gate.pass()
    });
    let job = bench.orders(
        bench.owner,
        models::FETCH,
        json!({ "models": [HOLDER, EDGE] }),
    );
    bench.models.finish(HOLDER, Ok(()));
    gate.wait_for_work();
    let session = bench.host.session();
    session.cancel_job(bench.owner, job).unwrap();
    gate.open();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    bench.quiet(models::FETCH);
    assert_eq!(bench.models.started(), [HOLDER]);
    let shelf = &bench.engine.works.tools().models;
    let model = shelf.known().catalogue().tracking[0].clone();
    assert_eq!(
        (model.id.as_str(), shelf.look_at(&model)),
        (HOLDER, Presence::Ready)
    );
}

/// Модели одни на все проекты: просят о них, не называя, что видели, и смена проекта посреди просьбы ей не помеха.
#[test]
fn models_are_not_about_the_project() {
    let bench = Bench::new();
    let session = bench.host.session();
    let action = |name: &str| Action {
        operation: OperationId::new(name).unwrap(),
        seen: None,
        action: models::FETCH.to_owned(),
        input: json!({ "models": [HOLDER] }),
    };
    let placing = session.begin_order(bench.owner, action("before"), Default::default());
    let placing = placing.unwrap();
    bench.host.open(Opened::new(spoken_film().0)).unwrap();
    let job = placing.place().unwrap();
    bench.models.finish(HOLDER, Ok(()));
    let state = bench.ended(job.job().unwrap());
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
}
