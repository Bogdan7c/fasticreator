//! Просьбы: чьи они, о чём и когда их ещё можно взять назад.
use super::*;
use crate::model::time::TICKS_PER_SECOND;
use protocol::VariantId;

/// Просьбу окна составляют в стороне: пока её служба думает, окно свободно, а просьба уже видна. Передумали раньше, чем работа получила
/// номер, — она такой и родится: отменённой, и служба её не увидит.
#[test]
fn the_window_does_not_wait_for_its_order() {
    let bench = Bench::new();
    let session = bench.host.session();
    let mut ear = session.ear(bench.owner).unwrap();
    let clerk = Clerk::new(session.clone(), bench.owner, ear.waker());
    let ask = |action: &str| {
        clerk.ask(Action {
            operation: OperationId::new(format!("window-{action}")).unwrap(),
            seen: Some(session.view(bench.owner).unwrap().event),
            action: action.to_owned(),
            input: json!({}),
        })
    };
    let ticket = ask("sound.ponder");
    bench.thinks.wait_for_work();
    let revision = bench.host.revision();
    let state = |ticket: &Ticket| ticket.state(&session, bench.owner);
    assert_eq!(state(&ticket), JobState::Queued { ahead: None });
    assert_eq!(ticket.job(), None);
    ticket.give_up(&session, bench.owner);
    assert_eq!(state(&ticket), JobState::Cancelled);
    bench.thinks.open();
    let deadline = Instant::now() + PATIENCE;
    let first = loop {
        if let Some(job) = ticket.job() {
            break job;
        }
        assert!(Instant::now() < deadline, "заказ так и не дошёл");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(
        session.job(bench.owner, first).unwrap().state,
        JobState::Cancelled
    );
    assert_eq!(state(&ticket), JobState::Cancelled);
    assert_eq!(bench.host.revision(), revision);

    // Отказ приходит той же дорогой, и окно о нём будят.
    while ear.has_news() {}
    let refused = ask("sound.no_such_service");
    while !state(&refused).is_over() {
        assert!(ear.wait_for_news(PATIENCE), "об отказе не сказали");
    }
    assert_eq!(why(&state(&refused)), reasons::ACTION_UNKNOWN);
}

/// Просьба вслед за другой ждёт её и тогда, когда ту ещё составляют, а окно в это время свободно. Сняли первую — кончается и вторая, и следить за этим некому и не надо. Первую не
/// взяли вовсе — причина у обеих одна.
#[test]
fn an_order_follows_another_without_the_window() {
    let bench = Bench::new();
    let session = bench.host.session();
    let waker = session.ear(bench.owner).unwrap().waker();
    let clerk = Clerk::new(session.clone(), bench.owner, waker);
    let action = |action: &str, key: &str| Action {
        operation: OperationId::new(format!("window-{key}")).unwrap(),
        seen: Some(session.view(bench.owner).unwrap().event),
        action: action.to_owned(),
        input: json!({}),
    };
    let state = |ticket: &Ticket| ticket.state(&session, bench.owner);
    let wait_for = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = clerk.ask(action("sound.ponder", "first"));
    bench.thinks.wait_for_work();
    let second = clerk.ask_after(&first, action("speech.stop", "second"));
    assert_eq!(state(&second), JobState::Queued { ahead: None });
    assert_eq!(second.job(), None, "первой ещё нет, и стоять не за кем");
    bench.thinks.open();
    wait_for("места в очереди", &|| second.job().is_some());
    wait_for("первой", &|| is_running(&state(&first)));
    assert!(!state(&second).is_over());
    first.give_up(&session, bench.owner);
    wait_for("второй", &|| state(&second).is_over());
    assert_eq!(why(&state(&second)), reasons::JOB_DEPENDENCY_FAILED);

    let refused = clerk.ask(action("sound.no_such_service", "refused"));
    let after = clerk.ask_after(&refused, action("speech.stop", "after"));
    wait_for("отказа", &|| state(&after).is_over());
    assert_eq!(why(&state(&after)), reasons::ACTION_UNKNOWN);
    assert_eq!(after.job(), None);
}

/// Просьбы, которые зависли, копятся не без конца.
#[test]
fn stuck_orders_do_not_pile_up() {
    let bench = Bench::new();
    let session = bench.host.session();
    let waker = session.ear(bench.owner).unwrap().waker();
    let clerk = Clerk::new(session.clone(), bench.owner, waker);
    let ask = |number: usize| {
        clerk.ask(Action {
            operation: OperationId::new(format!("window-{number}")).unwrap(),
            seen: Some(session.view(bench.owner).unwrap().event),
            action: "sound.ponder".to_owned(),
            input: json!({}),
        })
    };
    let tickets: Vec<_> = (0..64).map(ask).collect();
    let state = |ticket: &Ticket| ticket.state(&session, bench.owner);
    let is_refused = |ticket: &&Ticket| state(ticket).is_over();
    let refused = tickets.iter().filter(is_refused).count();
    assert!((1..64).contains(&refused), "{refused}");
    assert_eq!(why(&state(&tickets[63])), reasons::TOO_MANY_ORDERS);
    bench.thinks.open();
    let deadline = Instant::now() + PATIENCE;
    while tickets[0].job().is_none() {
        assert!(Instant::now() < deadline, "заказ так и не дошёл");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// В своей ветке программа балансирует и без права на сам проект. Проект остаётся каким был.
#[test]
fn a_program_balances_its_own_variant() {
    let bench = Bench::new();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::EditOwnVariant]);
    let refused = bench.acts(guest, balance::BALANCE, podcast()).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::EditDirectly));
    let made = bench.acts(guest, "variant.make", json!({ "name": "Loud" }));
    let variant = made.unwrap()["id"].as_u64().unwrap();
    let before = bench.master();
    let input = json!({ "loudness": -16.0, "variant": variant });
    let job = bench.orders(guest, balance::BALANCE, input);
    let state = bench.ended(job);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    assert_eq!(bench.master(), before);
    let host = &bench.host;
    let own = host
        .frozen(host.project_turn(), VariantId(variant))
        .unwrap();
    assert_ne!(own.document.settings().audio().master().db(), before);
}

/// Вход стал другим — расчёт бросают сразу, а не досчитывают ненужное. Правка в стороне его не трогает.
#[test]
fn a_work_whose_input_has_changed_is_dropped_at_once() {
    let bench = Bench::new();
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "начала", is_running);
    bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    std::thread::sleep(Duration::from_millis(200));
    assert!(is_running(&bench.job(listening).state), "метка помешала");
    bench.turns_down();
    assert_eq!(bench.ended(listening), JobState::Outdated);
}

/// Отмена поднимает флаг расчёта, и кончается работа отменой, что бы служба ни вернула.
#[test]
fn a_cancelled_work_ends_as_cancelled() {
    let bench = Bench::new();
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "начала", is_running);
    let session = bench.host.session();
    session.cancel_job(bench.owner, listening).unwrap();
    assert_eq!(bench.ended(listening), JobState::Cancelled);
}

/// Скачивание, чтение файла и звук стоят в разных очередях: гигабайт из сети не держит находку файла.
#[test]
fn kinds_of_work_do_not_wait_for_each_other() {
    let bench = Bench::new();
    let fetching = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    bench.models.wait_for(HOLDER);
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert!(matches!(bench.ended(balancing), JobState::Done { .. }));
    let relinking = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink(fake::voice().to_str().unwrap()),
    );
    assert!(matches!(bench.ended(relinking), JobState::Done { .. }));
    assert!(!bench.job(fetching).state.is_over());
}

/// Права называет сама служба, и сверяют их при заказе: ждать расчёта ради отказа незачем.
#[test]
fn an_order_without_its_right_is_refused_at_once() {
    let bench = Bench::new();
    let watcher = bench.guest("watcher", &[Right::ReadProject, Right::ReadFiles]);
    let found = bench.relink(fake::voice().to_str().unwrap());
    let fetch = json!({ "models": [HOLDER] });
    for (action, input, right) in [
        (balance::BALANCE, podcast(), Right::EditDirectly),
        (relink::RELINK, found.clone(), Right::EditDirectly),
        (models::FETCH, fetch, Right::Network),
    ] {
        let refused = bench.acts(watcher, action, input).unwrap_err();
        assert_eq!(refused.missing_right, Some(right), "{action}");
    }
    let editor = bench.guest("editor", &[Right::ReadProject, Right::EditDirectly]);
    let refused = bench.acts(editor, relink::RELINK, found).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::ReadFiles));
}

/// Другой проект: расчёт для прежнего кончается, а модель качается дальше — она годится любому.
#[test]
fn another_project_stops_what_was_about_the_former_one() {
    let gate = Gate::default();
    let bench = Bench::with(|tools| {
        let gate = Some(gate.clone());
        tools.workshop = Arc::new(NoCard {
            gate,
            ..NoCard::default()
        });
    });
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    let fetching = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    gate.wait_for_work();
    bench.models.wait_for(HOLDER);
    let (next, _, _) = spoken_film();
    let before = next.settings().audio().master();
    bench.host.open(Opened::new(next)).unwrap();
    gate.open();
    assert_eq!(bench.ended(balancing), JobState::Outdated);
    assert_eq!(bench.document().settings().audio().master(), before);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(fetching), JobState::Done { .. }));
}

/// Вход — тот, что был, когда окно попросило. Пока просьбу составляли, источнику нашли другой файл: поздняя замена его не затирает.
#[test]
fn a_late_order_does_not_replace_what_came_meanwhile() {
    let bench = Bench::new();
    let session = bench.host.session();
    let action = |name: &str, action: &str, input| Action {
        operation: OperationId::new(name).unwrap(),
        seen: Some(session.view(bench.owner).unwrap().event),
        action: action.to_owned(),
        input,
    };
    let found = bench.relink(fake::voice().to_str().unwrap());
    let stop = kernel::StopFlag::default();
    let first = action("late", relink::RELINK, found);
    let late = session.begin_order(bench.owner, first, stop).unwrap();
    let folder = TempDir::new("newer");
    let file = folder.file("newer.wav");
    std::fs::copy(fake::voice(), &file).unwrap();
    let newer = bench.relink(file.to_str().unwrap());
    let newer = bench.orders(bench.owner, relink::RELINK, newer);
    assert!(matches!(bench.ended(newer), JobState::Done { .. }));
    let late = late.place().unwrap();
    assert_eq!(bench.ended(late.job().unwrap()), JobState::Outdated);
    let document = bench.document();
    let path = document.media_source(bench.media).unwrap().asset_path();
    let real = std::fs::canonicalize(&file).unwrap();
    assert_eq!(path, real.to_str());
}

/// Итог, который ядро успело забыть, не выдают за отмену: чем кончилось, неизвестно.
#[test]
fn a_forgotten_result_is_not_called_cancelled() {
    let limits = ClientSettings {
        jobs_kept: 1,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |_| ());
    let session = bench.host.session();
    let waker = session.ear(bench.owner).unwrap().waker();
    let clerk = Clerk::new(session.clone(), bench.owner, waker);
    let ticket = clerk.ask(Action {
        operation: OperationId::new("first").unwrap(),
        seen: Some(session.view(bench.owner).unwrap().event),
        action: balance::BALANCE.to_owned(),
        input: podcast(),
    });
    let deadline = Instant::now() + PATIENCE;
    while !ticket.state(&session, bench.owner).is_over() {
        assert!(Instant::now() < deadline, "баланс не кончился");
        std::thread::sleep(Duration::from_millis(1));
    }
    for _ in 0..8 {
        let job = bench.orders(bench.owner, balance::BALANCE, podcast());
        let _ = bench.host.session().cancel_job(bench.owner, job);
        while bench
            .host
            .session()
            .job(bench.owner, job)
            .is_ok_and(|job| !job.state.is_over())
        {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let state = ticket.state(&session, bench.owner);
    assert_eq!(why(&state), reasons::JOB_FORGOTTEN);
}

/// Служба обо всём проекте получает все ветки такими, какими они были в миг просьбы, а правит одну.
#[test]
fn a_service_about_the_whole_project_sees_every_variant() {
    let bench = Bench::new();
    let marks = |second: i64| {
        let at = Time::from_ticks(TICKS_PER_SECOND * second);
        bench.person(EditorCommand::AddMarker { at });
    };
    marks(1);
    let made = bench.acts(bench.owner, "variant.make", json!({ "name": "Aside" }));
    let aside = VariantId(made.unwrap()["id"].as_u64().unwrap());
    marks(2);
    let job = bench.orders(bench.owner, "project.survey", json!({}));
    let state = bench.ended(job);
    let JobState::Done { result } = state else {
        panic!("{state:?}");
    };
    assert_eq!(result.unwrap()["markers"], json!([2, 1]));
    let session = bench.host.session();
    let markers = |variant| {
        let view = session.view_in(bench.owner, variant).unwrap();
        view.confirmed.markers().len()
    };
    assert_eq!([VariantId::MAIN, aside].map(markers), [3, 1]);

    // Права на одну ветку для такой просьбы мало, а права на весь проект хватает и на правку одной.
    let scoped = |name: &str, scope: Scope| {
        let connector = ConnectorId::new(name).unwrap();
        let guest = bench.guest(name, &[]);
        let grants = [Right::EditDirectly, Right::ReadProject, Right::ReadContent];
        let grants = grants.map(|right| Grant {
            right,
            decision: Decision::Allow,
            scope: scope.clone(),
        });
        let rights = Rights::read(&DiskFiles, grants.to_vec());
        session.set_rights(bench.owner, &connector, rights).unwrap();
        bench.acts(guest, "project.survey", json!({}))
    };
    let only_main = Scope {
        variants: vec![VariantId::MAIN],
        ..Scope::default()
    };
    let refused = scoped("narrow", only_main).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::EditDirectly));
    let ordered = scoped("wide", Scope::default()).unwrap();
    let state = bench.ended(JobId(ordered["job"].as_u64().unwrap()));
    // До документа правка дошла: отказал уже он, на этом кадре метка есть.
    assert_eq!(why(&state), "marker.frame_taken");
}

/// Служба, которая рассказывает, при каких настройках её просили.
struct Choosing(Gate);

impl craft::Craft for Choosing {
    type Input = serde_json::Map<String, Value>;
    type Errand = Duration;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "settings.tell",
            summary: "Рассказывает о настройках.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<Duration>, Refusal> {
        Ok(craft::Ordered::about(
            asking.frozen()?,
            asking.settings.calm,
        ))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &tools::Memory, _: &Refusal) {}

    fn inputs(&self, _: &Duration, _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(
        &self,
        asked: &Duration,
        underway: &underway::Underway<'_>,
    ) -> Result<craft::Made, Refusal> {
        self.0.pass();
        let own = [asked.as_secs(), underway.settings().calm.as_secs()];
        let told = [("calm".to_owned(), json!(own))];
        Ok(craft::Made::told(serde_json::Map::from_iter(told)))
    }

    fn trial(&self) -> proof::Trial {
        // Подстава: её саму не проверяют.
        proof::Trial::StandIn
    }
}

/// Настройку сменили, пока просьбу ещё не начали составлять, пока работа ждала или уже шла. Считает она по той, что была, когда просили, а следующая — уже по новой.
#[test]
fn a_work_keeps_the_settings_it_was_ordered_with() {
    let gate = Gate::default();
    let service = Arc::new(Of(Choosing(gate.clone())));
    let bench = Bench::serving(service, |_| ());
    let choose = |seconds| bench.chosen.lock().unwrap().calm = Duration::from_secs(seconds);
    let told = |job| match bench.ended(job) {
        JobState::Done { result } => result.unwrap()["calm"].clone(),
        other => panic!("ждали рассказа: {other:?}"),
    };
    let session = bench.host.session();
    // Нажали кнопку, а поток, который составит просьбу, ещё не начал.
    let press = |name: &str| {
        let action = Action {
            operation: OperationId::new(name).unwrap(),
            seen: Some(session.view(bench.owner).unwrap().event),
            action: "settings.tell".to_owned(),
            input: json!({}),
        };
        session.begin_order(bench.owner, action, kernel::StopFlag::default())
    };
    choose(1);
    let first = press("first").unwrap();
    choose(2);
    let first = first.place().unwrap();
    gate.wait_for_work();
    choose(3);
    let second = press("second").unwrap().place().unwrap();
    choose(4);
    gate.open();
    assert_eq!(told(first.job().unwrap()), json!([1, 1]));
    assert_eq!(told(second.job().unwrap()), json!([3, 3]));
}
