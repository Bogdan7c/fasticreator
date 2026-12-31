//! Потоки ряда: кто падает, кто зависает, и что остаётся остальным.
use super::*;

/// Чтение зависло намертво. Отменённая работа кончается без него, следующую замену проверяет новый поток, а очнувшийся прежний в монтаже
/// ничего не трогает.
#[test]
fn a_dead_disk_does_not_hold_the_row() {
    let disk = DeadDisk::with(&["dead.wav"]);
    let bench = Bench::impatient_with(4, |tools| tools.examine = disk.examine());
    let dead = bench.relink("/found/dead.wav");
    let stuck = bench.orders(bench.owner, relink::RELINK, dead);
    disk.wait_for_reader("dead.wav");
    let next = bench.relink(fake::voice().to_str().unwrap());
    let next = bench.orders(bench.owner, relink::RELINK, next);
    let session = bench.host.session();
    session.cancel_job(bench.owner, stuck).unwrap();
    assert!(matches!(bench.ended(next), JobState::Done { .. }));
    assert_eq!(bench.job(stuck).state, JobState::Cancelled);
    let after = bench.host.revision();
    disk.wakes("dead.wav");
    // Очнувшийся поток ушёл: на его месте уже другой, а работ этого рода по-прежнему идёт по одной.
    bench.thinks.open();
    let endless = bench.orders(bench.owner, "sound.ponder", json!({}));
    bench.wait(endless, "начала", is_running);
    let last = bench.relink(fake::voice().to_str().unwrap());
    let last = bench.orders(bench.owner, relink::RELINK, last);
    std::thread::sleep(Duration::from_millis(100));
    let state = bench.job(last).state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    session.cancel_job(bench.owner, endless).unwrap();
    assert!(matches!(bench.ended(last), JobState::Done { .. }));
    let now = bench.host.revision();
    assert_eq!(now, after, "та же замена ничего не меняет");
}

/// Заменить можно лишь одного. Зависли двое разного рода, и второго заменять некем — пока первый не отзовётся и не освободит место. На выходе
/// зависших не ждут вовсе.
#[test]
fn a_freed_place_goes_to_those_who_lack_hands() {
    let disk = DeadDisk::with(&["dead.wav"]);
    let mut bench = Bench::impatient_with(1, |tools| tools.examine = disk.examine());
    let session = bench.host.session();
    let leave = |stuck: JobId| {
        session.cancel_job(bench.owner, stuck).unwrap();
        assert_eq!(bench.ended(stuck), JobState::Cancelled);
    };
    let dead = bench.relink("/found/dead.wav");
    let dead = bench.orders(bench.owner, relink::RELINK, dead);
    disk.wait_for_reader("dead.wav");
    leave(dead);
    let ignoring = bench.orders(bench.owner, "sound.ignore", json!({}));
    bench.ignores.wait_for_work();
    leave(ignoring);
    let refused = bench.refused_at_last("sound.listen", &json!({}));
    assert_eq!(reason(&refused), reasons::EXECUTORS_STUCK);
    disk.wakes("dead.wav");
    let listening = bench.taken_at_last("sound.listen", &json!({}));
    bench.wait(listening, "начала", is_running);
    let began = Instant::now();
    bench.engine.close();
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "зависшего не ждут"
    );
    bench.ignores.open();
}

/// Новых потоков заводят не без конца. Все зависли — отказ получают и те, кто уже стоял в очереди, и новые: вечно ждать некого. Очнулся хоть
/// один — берут снова.
#[test]
fn a_row_without_hands_says_so() {
    let files = ["one.wav", "two.wav"];
    let disk = DeadDisk::with(&files);
    let bench = Bench::impatient_with(1, |tools| tools.examine = disk.examine());
    let session = bench.host.session();
    let usual = bench.relink(fake::voice().to_str().unwrap());
    let mut waiting = None;
    for file in files {
        let stuck = bench.relink(&format!("/found/{file}"));
        let stuck = bench.orders(bench.owner, relink::RELINK, stuck);
        disk.wait_for_reader(file);
        if file == "two.wav" {
            // Встал в очередь, пока руки ещё были.
            waiting = Some(bench.orders(bench.owner, relink::RELINK, usual.clone()));
        }
        session.cancel_job(bench.owner, stuck).unwrap();
        assert_eq!(bench.ended(stuck), JobState::Cancelled);
    }
    assert_eq!(
        why(&bench.ended(waiting.unwrap())),
        reasons::EXECUTORS_STUCK
    );
    let refused = bench.refused_at_last(relink::RELINK, &usual);
    assert_eq!(reason(&refused), reasons::EXECUTORS_STUCK);
    let fetching = bench.acts(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    assert!(fetching.is_ok(), "остальные роды занятости ни при чём");
    disk.wakes("two.wav");
    let taken = bench.taken_at_last(relink::RELINK, &usual);
    assert!(matches!(bench.ended(taken), JobState::Done { .. }));
    disk.wakes("one.wav");
}

/// Готовое, которое не взяли сразу, сдаёт отдельный поток: работа того же рода, которая не кончается никогда, его не задержит.
#[test]
fn a_result_handed_in_again_does_not_wait_for_its_kind() {
    let bench = Bench::new();
    bench.host.refuse_edits(NoEdits::Parting);
    let lingering = bench.orders(bench.owner, "file.linger", json!({}));
    // Следующую работу взяли — значит, прежнюю уже отложили. И держать поток она будет до конца.
    let endless = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(endless, "отложили", is_running);
    assert!(is_running(&bench.job(lingering).state));
    bench.host.accept_edits(NoEdits::Parting);
    let state = bench.ended(lingering);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    assert!(is_running(&bench.job(endless).state));
}

/// Понесли снова, а диск, на который смотрят перед сдачей, завис. Смотритель знает и о таком потоке: работу отменили — на его место встаёт новый и сдаёт
/// остальное.
#[test]
fn a_dead_disk_does_not_hold_other_results() {
    let bench = Bench::impatient(4);
    let session = bench.host.session();
    bench.host.refuse_edits(NoEdits::Parting);
    let both = [0, 1].map(|_| bench.orders(bench.owner, "file.linger", json!({})));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "отложили", is_running);
    bench.is_dead.store(true, Ordering::SeqCst);
    bench.host.accept_edits(NoEdits::Parting);
    bench.lingers.wait_for_work();
    let [stuck, other] = bench.stuck_and_other(both);
    bench.is_dead.store(false, Ordering::SeqCst);
    let before = bench.document();
    session.cancel_job(bench.owner, stuck).unwrap();
    assert_eq!(bench.ended(stuck), JobState::Cancelled);
    let state = bench.ended(other);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    let after = bench.document();
    assert_ne!(after, before);
    bench.lingers.open();
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        assert_eq!(bench.document(), after, "брошенный итог лёг");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Сдавать отложенное некому: тот, кто сдаёт, завис, а новых потоков больше не заводят. Готовое не висит вечно, а честно кончается отказом.
#[test]
fn a_result_nobody_can_hand_in_ends_honestly() {
    let bench = Bench::impatient(0);
    let session = bench.host.session();
    bench.host.refuse_edits(NoEdits::Parting);
    let both = [0, 1].map(|_| bench.orders(bench.owner, "file.linger", json!({})));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "отложили", is_running);
    bench.is_dead.store(true, Ordering::SeqCst);
    bench.host.accept_edits(NoEdits::Parting);
    bench.lingers.wait_for_work();
    let [stuck, other] = bench.stuck_and_other(both);
    session.cancel_job(bench.owner, stuck).unwrap();
    assert_eq!(bench.ended(stuck), JobState::Cancelled);
    assert_eq!(why(&bench.ended(other)), reasons::EXECUTORS_STUCK);
    bench.lingers.open();
}

/// Терпение к переезду вышло, а он кончился ровно между взглядом смотрителя и ядром. Работа идёт дальше, и поток остаётся при ней и под присмотром: брошенный
/// зависал бы потом сколько угодно. Завис на следующем файле — тогда его не ждут.
#[test]
fn a_move_that_ended_just_in_time_is_not_abandoned() {
    let bench = Bench::new();
    let order = kernel::JobOrder::new("test.nobody", Priority::Interactive);
    let job = bench.host.order_job(order).unwrap();
    let run = bench.host.start_job(job).unwrap();
    let staff = ClientSettings::default().staff();
    let files = craft::Occupation::Files;
    let crew = Crew::new(&staff, [files]);
    let hand = crew.join(Post::Does(files));
    crew.begin(hand, &run);
    let nothing = |_: &Project, _: &Knowledge| Default::default();
    let stuck_after = |since: Instant| {
        bench.host.begin_publishing(&run, &nothing).unwrap();
        assert!(crew.look(since).stuck.is_empty());
        let late = since + staff.patience.wait;
        let stuck = crew.look(late).stuck;
        assert_eq!(stuck.len(), 1);
        (stuck[0], late)
    };
    let (stuck, late) = stuck_after(Instant::now());
    bench.host.end_publishing(&run);
    assert!(!crew.give_up_on(&bench.host, stuck));
    assert_eq!(crew.awaited(), [hand], "поток бросили, а работа идёт");
    let state = bench.job(job).state;
    assert!(is_running(&state), "{state:?}");
    // Посреди переезда встал один файл: на следующий терпение своё.
    bench.host.begin_publishing(&run, &nothing).unwrap();
    assert!(crew.look(late).stuck.is_empty());
    run.placed_one();
    assert!(crew.look(late + staff.patience.wait).stuck.is_empty());
    bench.host.end_publishing(&run);

    // Встал один файл из многих, пока решение смотрителя шло к ядру: едет уже другой, и прежнее решение не о нём.
    let (stuck, late) = stuck_after(late + staff.patience.wait * 2);
    run.placed_one();
    assert!(!crew.give_up_on(&bench.host, stuck));
    assert_eq!(crew.awaited(), [hand]);
    assert!(!run.should_stop(), "работу остановили за чужой переезд");
    bench.host.end_publishing(&run);

    let (stuck, _) = stuck_after(late + staff.patience.wait * 2);
    assert!(crew.give_up_on(&bench.host, stuck));
    assert!(!crew.end(hand), "его место уже чужое");
    assert!(bench.job(job).state.is_over());
}

/// Потоки зависают и отзываются один за другим. Помнят только тех, кто есть: за долгую жизнь программы их сменилось бы без счёта.
#[test]
fn threads_that_left_are_forgotten() {
    let files = ["one.wav", "two.wav", "three.wav"];
    let disk = DeadDisk::with(&files);
    let bench = Bench::impatient_with(1, |tools| tools.examine = disk.examine());
    let session = bench.host.session();
    for file in files {
        let stuck = bench.relink(&format!("/found/{file}"));
        let stuck = JobId(bench.taken_at_last(relink::RELINK, &stuck).0);
        disk.wait_for_reader(file);
        session.cancel_job(bench.owner, stuck).unwrap();
        assert_eq!(bench.ended(stuck), JobState::Cancelled);
        disk.wakes(file);
    }
    let row = bench.engine.works.row.as_ref().unwrap();
    let deadline = Instant::now() + PATIENCE;
    while row.heard() != row.crew().awaited().len() {
        let (heard, here) = (row.heard(), row.crew().awaited().len());
        assert!(Instant::now() < deadline, "помнят {heard}, а есть {here}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Одну работу делают два потока, и оба ждут новостей. «Стоп» слышат оба.
#[test]
fn both_threads_of_a_work_hear_the_stop() {
    let bench = Bench::new();
    let row = bench.engine.works.row.as_ref().unwrap();
    let before = row.crew().awaited();
    for _ in 0..20 {
        let double = bench.orders(bench.owner, "sound.double", json!({}));
        bench.wait(double, "начала", is_running);
        // Пусть оба заснут.
        std::thread::sleep(Duration::from_millis(5));
        let session = bench.host.session();
        session.cancel_job(bench.owner, double).unwrap();
        assert_eq!(bench.ended(double), JobState::Cancelled);
        // Проспавшего через десять секунд заменил бы новый поток.
        assert_eq!(row.crew().awaited(), before, "«Стоп» проспали");
    }
}

/// Служба упала — её работа кончилась отказом, а следующую сделает тот же поток.
#[test]
fn a_crashed_service_ends_only_its_own_work() {
    let bench = Bench::with(|tools| {
        let usual = examine_by_name();
        tools.examine = Arc::new(move |path, stop| {
            assert!(!path.as_str().contains("cursed"), "так падает служба");
            usual(path, stop)
        });
    });
    let cursed = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink("/found/cursed.wav"),
    );
    assert_eq!(why(&bench.ended(cursed)), reasons::CRASHED);
    let usual = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink(fake::voice().to_str().unwrap()),
    );
    assert!(matches!(bench.ended(usual), JobState::Done { .. }));
}

/// Упала уже после расчёта: работа не висит вечно, а следующую делает тот же поток.
#[test]
fn a_service_that_stumbles_later_does_not_take_the_thread_with_it() {
    let bench = Bench::new();
    let stumbling = bench.orders(bench.owner, "sound.stumble", json!({}));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "следующей", is_running);
    let state = bench.ended(stumbling);
    assert!(matches!(state, JobState::Failed { .. }), "{state:?}");
}

/// Сколько скачиваний идёт разом, решает настройка.
#[test]
fn the_settings_say_how_much_goes_at_once() {
    for at_once in [1, 3] {
        let limits = ClientSettings {
            downloads_at_once: at_once,
            ..ClientSettings::default()
        };
        let bench = Bench::within(limits, |_| ());
        let order = |model| bench.orders(bench.owner, models::FETCH, json!({ "models": [model] }));
        order(HOLDER);
        bench.models.wait_for(HOLDER);
        let second = order(EDGE);
        if at_once > 1 {
            bench.models.wait_for(EDGE);
            continue;
        }
        std::thread::sleep(Duration::from_millis(100));
        let state = bench.job(second).state;
        assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
        bench.models.finish(HOLDER, Ok(()));
        bench.models.wait_for(EDGE);
    }
}

/// Программа заканчивает: начатое бросают, ждущее в очереди не начинают, новое не берут.
#[test]
fn at_the_end_nothing_is_finished_and_nothing_new_is_taken() {
    let mut bench = Bench::new();
    let input = |model: &str| json!({ "models": [model] });
    let fetching = bench.orders(bench.owner, models::FETCH, input(HOLDER));
    bench.models.wait_for(HOLDER);
    let began = Instant::now();
    bench.engine.close();
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "ждать было некого"
    );
    bench.models.wait_for_quiet();
    assert_eq!(bench.job(fetching).state, JobState::Cancelled);
    let refused = bench.acts(bench.owner, models::FETCH, input(EDGE));
    assert_eq!(reason(&refused.unwrap_err()), reasons::SESSION_CLOSING);
}

/// Заевшая служба выход не держит.
#[test]
fn a_stuck_service_does_not_hold_the_exit() {
    let gate = Gate::default();
    let mut bench = Bench::with(|tools| {
        let (usual, gate) = (examine_by_name(), gate.clone());
        tools.examine = Arc::new(move |path, stop| {
            gate.pass();
            usual(path, stop)
        });
    });
    let stuck = bench.orders(bench.owner, relink::RELINK, bench.relink("/found/slow.wav"));
    gate.wait_for_work();
    let began = Instant::now();
    bench.engine.close();
    assert!(began.elapsed() < PATIENCE / 4);
    assert_eq!(bench.job(stuck).state, JobState::Stopping);
    gate.open();
}

/// Программа без ряда служб — список коннекторов — заказов не берёт: делать их некому.
#[test]
fn without_a_row_an_order_is_refused_at_once() {
    let host = crate::session::open(
        spoken_film().0,
        &ClientSettings::default(),
        Default::default(),
    );
    let host = host.unwrap();
    let link = connect_window(&host.session()).unwrap().link;
    let request = Request::Act(Action {
        operation: OperationId::new("ask").unwrap(),
        seen: Some(host.session().view(link).unwrap().event),
        action: balance::BALANCE.to_owned(),
        input: podcast(),
    });
    let answer = host.session().handle(link, RequestId(1), request);
    let ServerMessage::Refused { refusal, .. } = answer else {
        panic!("ждали отказа: {answer:?}");
    };
    assert_eq!(reason(&refusal), reasons::ENGINE_NOT_HERE);
}
