//! Просьбы, вход которых известен только по итогу первой: составляют их без окна, и ничего после себя они не оставляют.
use super::*;
use kernel::Session;

/// Клиент, который просит и больше не смотрит: кадров у него нет.
pub(super) struct Customer<'a> {
    bench: &'a Bench,
    pub(super) session: Session,
    pub(super) clerk: Clerk,
}

pub(super) const DRAW: &str = "frame.prepare";
const PONDER: &str = "sound.ponder";

impl<'a> Customer<'a> {
    pub(super) fn of(bench: &'a Bench) -> Self {
        let session = bench.host.session();
        let waker = session.ear(bench.owner).unwrap().waker();
        Self {
            clerk: Clerk::new(session.clone(), bench.owner, waker),
            session,
            bench,
        }
    }

    pub(super) fn action(&self, action: &str, key: impl std::fmt::Display, input: Value) -> Action {
        Action {
            operation: OperationId::new(format!("window-{key}")).unwrap(),
            seen: Some(self.session.view(self.bench.owner).unwrap().event),
            action: action.to_owned(),
            input,
        }
    }

    fn asks(&self, action: &str, key: impl std::fmt::Display) -> Ticket {
        self.clerk.ask(self.action(action, key, json!({})))
    }

    /// Вторая просьба — ещё один кадр, и просят о нём, когда первая кончится.
    fn draws_after(&self, first: &Ticket, key: impl std::fmt::Display) -> Ticket {
        let second = self.action(DRAW, key, json!({}));
        self.clerk.ask_with_result_of(first, move |_| Some(second))
    }

    pub(super) fn state(&self, ticket: &Ticket) -> JobState {
        ticket.state(&self.session, self.bench.owner)
    }

    pub(super) fn recalls(&self, ticket: &Ticket) {
        ticket.give_up(&self.session, self.bench.owner);
    }

    /// Чем кончилась. Ждут только здесь: сам заказчик мог давно уйти.
    pub(super) fn end(&self, ticket: &Ticket) -> JobState {
        until("конца", || self.state(ticket).is_over());
        self.state(ticket)
    }

    /// Занимает все места, где составляют просьбы.
    fn fills_the_desk(&self) -> Vec<Ticket> {
        let mut taken = Vec::new();
        loop {
            let ticket = self.asks(PONDER, format!("ponder-{}", taken.len()));
            if self.state(&ticket).is_over() {
                assert_eq!(why(&self.state(&ticket)), reasons::TOO_MANY_ORDERS);
                return taken;
            }
            taken.push(ticket);
        }
    }
}

pub(super) fn until(what: &str, is_so: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Вторую составляют по итогу первой, и она делает своё дело, хотя за ними никто не смотрит. Потом ждать некого, и потока нет.
#[test]
fn the_second_is_made_of_what_the_first_told() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let before = bench.host.revision().0;
    let first = customer.action(balance::BALANCE, "first", podcast());
    let first = customer.clerk.ask(first);
    let heard = Arc::<Mutex<Option<Value>>>::default();
    let (own, mut second) = (
        Arc::clone(&heard),
        customer.action(balance::BALANCE, "second", Value::Null),
    );
    let second = customer.clerk.ask_with_result_of(&first, move |told| {
        *own.lock().unwrap() = Some(told.clone());
        second.input = json!({ "loudness": -20.0 });
        Some(second)
    });
    assert!(matches!(customer.end(&second), JobState::Done { .. }));
    let JobState::Done { result } = customer.end(&first) else {
        panic!("первая не вышла");
    };
    assert_eq!(*heard.lock().unwrap(), result, "составляли не по её итогу");
    assert_eq!(bench.host.revision().0, before + 2, "вышли обе правки");
    until("ухода", || !customer.clerk.waiting_threads().1);
}

/// Бросили десять титров подряд. Ждёт за все просьбы один поток, а кончились они все.
#[test]
fn ten_of_them_are_waited_for_by_one_thread() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let first = customer.asks(DRAW, "first");
    bench.draws.wait_for_work();
    let all: Vec<_> = (0..10)
        .map(|number| customer.draws_after(&first, number))
        .collect();
    for ticket in &all {
        assert_eq!(customer.state(ticket), JobState::Queued { ahead: None });
        assert!(!ticket.is_placed(), "первая ещё идёт");
    }
    assert_eq!(customer.clerk.waiting_threads(), (1, true));
    bench.draws.open();
    for ticket in &all {
        assert!(matches!(customer.end(ticket), JobState::Done { .. }));
    }
    assert_eq!(customer.clerk.waiting_threads().0, 1);
}

/// Первая кончилась, а составить вторую некому: все места заняты. Она не отказывает, а ждёт места. Остановили её в этот миг — работы из неё не выйдет.
#[test]
fn without_a_seat_it_waits_and_may_still_be_recalled() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let first = customer.asks(DRAW, "first");
    bench.draws.wait_for_work();
    let (kept, recalled) = (
        customer.draws_after(&first, "kept"),
        customer.draws_after(&first, "recalled"),
    );
    let taken = customer.fills_the_desk();
    bench.draws.open();
    assert!(matches!(customer.end(&first), JobState::Done { .. }));
    std::thread::sleep(Duration::from_millis(50));
    for ticket in [&kept, &recalled] {
        assert_eq!(customer.state(ticket), JobState::Queued { ahead: None });
    }
    customer.recalls(&recalled);
    assert_eq!(customer.state(&recalled), JobState::Cancelled);
    bench.thinks.open();
    assert!(matches!(customer.end(&kept), JobState::Done { .. }));
    until("ухода", || !customer.clerk.waiting_threads().1);
    assert_eq!(customer.state(&recalled), JobState::Cancelled);
    assert!(!recalled.is_placed(), "из снятой вышла работа");
    // Первая и та, которую не снимали.
    assert_eq!(bench.drawn.load(Ordering::SeqCst), 2);
    for ticket in &taken {
        customer.recalls(ticket);
    }
}

/// Остановили вторую, пока идёт первая, — первой это не касается. Остановили первую или её не взяли вовсе — второй не будет.
#[test]
fn a_stop_on_either_side_leaves_no_second() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let first = customer.asks(DRAW, "first");
    bench.draws.wait_for_work();
    let (own, left) = (
        customer.draws_after(&first, "own"),
        customer.draws_after(&first, "left"),
    );
    customer.recalls(&own);
    assert_eq!(customer.state(&own), JobState::Cancelled);
    assert!(!customer.state(&first).is_over(), "первую не просили");
    customer.recalls(&first);
    bench.draws.open();
    assert_eq!(
        why(&customer.end(&left)),
        reasons::JOB_DEPENDENCY_FAILED,
        "первую остановили"
    );
    let refused = customer.asks("sound.no_such_service", "refused");
    let after = customer.draws_after(&refused, "after");
    assert_eq!(why(&customer.end(&after)), reasons::ACTION_UNKNOWN);
    // По итогу видно, что просить не о чем: это не отказ.
    let balanced = customer.action(balance::BALANCE, "balanced", podcast());
    let balanced = customer.clerk.ask(balanced);
    let nothing = customer.clerk.ask_with_result_of(&balanced, |_| None);
    assert_eq!(customer.end(&nothing), JobState::Cancelled);
    assert_eq!(
        bench.drawn.load(Ordering::SeqCst),
        1,
        "рисовала одна первая"
    );
    for ticket in [own, left, after, nothing] {
        assert!(!ticket.is_placed());
    }
}

/// Первая зависла раньше, чем стала работой, и конца у неё не будет. Открыли другой проект или окна не стало — ждущего отпускают сразу.
#[test]
fn another_project_or_the_end_of_the_window_lets_it_go_at_once() {
    for closes in [false, true] {
        let bench = Bench::new();
        let customer = Customer::of(&bench);
        let first = customer.asks(PONDER, "first");
        bench.thinks.wait_for_work();
        let second = customer.draws_after(&first, "second");
        assert!(!customer.state(&second).is_over());
        let (session, owner) = (customer.session.clone(), bench.owner);
        let state = || second.state(&session, owner);
        let reason = if closes {
            drop(customer);
            reasons::SESSION_CLOSING
        } else {
            let film = spoken_film().0;
            bench.host.open(Opened::new(film)).unwrap();
            reasons::PROJECT_REPLACED
        };
        until("свободы", || state().is_over());
        assert_eq!(why(&state()), reason);
        assert!(!first.is_placed(), "первая всё ещё висит");
        bench.thinks.open();
    }
}

/// Поток, который ждал, упал. Просьбы, которые он держал, кончились отказом, а следующую есть кому ждать.
#[test]
fn a_crash_among_them_leaves_nobody_waiting_for_ever() {
    let bench = Bench::new();
    let customer = Customer::of(&bench);
    let first = customer.asks(DRAW, "first");
    bench.draws.wait_for_work();
    let falls = customer
        .clerk
        .ask_with_result_of(&first, |_| panic!("так падает чужой код"));
    let beside = customer.asks(PONDER, "beside");
    bench.thinks.wait_for_work();
    let waits = customer.draws_after(&beside, "waits");
    bench.draws.open();
    for ticket in [&falls, &waits] {
        assert_eq!(why(&customer.end(ticket)), reasons::CRASHED);
    }
    let next = customer.draws_after(&first, "next");
    assert!(matches!(customer.end(&next), JobState::Done { .. }));
    assert_eq!(customer.clerk.waiting_threads().0, 2);
    bench.thinks.open();
    customer.recalls(&beside);
}
