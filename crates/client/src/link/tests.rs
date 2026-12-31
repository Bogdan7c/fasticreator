//! Связь против собеседника, который записывает, что ему прислали: так видно порядок подписок, которого настоящее ядро не
//! покажет.
#![allow(clippy::unwrap_used)]
use super::{Link, state::State};
use crate::{
    Entrance, News, Settings,
    line::{Dial, Hangup, Incoming, Line, NotSent, Outgoing},
};
use protocol::{
    ClientId, ClientMessage, EventNumber, Gap, JobId, Limits, ProjectId, Request, ServerMessage,
    SessionId, Topic, VERSION, Welcome,
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут.
const PATIENCE: Duration = Duration::from_secs(20);
/// Столько ждут просьбу, которая по правилу не должна успеть: она стоит в очереди за первой.
const FOR_A_REQUEST_THAT_MUST_WAIT: Duration = Duration::from_millis(500);

/// Что подписано за всё время, и чем оборвать нынешнюю связь.
#[derive(Default)]
struct Heard {
    subscriptions: Mutex<Vec<Vec<Topic>>>,
    line: Mutex<Option<Sender<Option<ServerMessage>>>>,
}

impl Heard {
    fn subscriptions(&self) -> Vec<Vec<Topic>> {
        self.subscriptions.lock().unwrap().clone()
    }

    fn cut(&self) {
        if let Some(line) = self.line.lock().unwrap().take() {
            line.send(None).unwrap();
        }
    }

    /// Ждёт, пока подписок наберётся `count`, но не дольше `within`.
    fn wait_for(&self, count: usize, within: Duration) -> bool {
        let until = Instant::now() + within;
        while self.subscriptions().len() < count {
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

/// Отвечает на приветствие и подписки прямо при отправке.
struct Answering {
    heard: Arc<Heard>,
    answers: Sender<Option<ServerMessage>>,
}

impl Outgoing for Answering {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        let answer = match message {
            ClientMessage::Hello(_) => welcome(),
            ClientMessage::Request { id, request } => {
                let Request::Subscribe(subscribe) = &**request else {
                    return Ok(());
                };
                let mut subscriptions = self.heard.subscriptions.lock().unwrap();
                subscriptions.push(subscribe.topics.clone());
                ServerMessage::Subscribed {
                    id: *id,
                    event: EventNumber(0),
                    closed: Vec::new(),
                }
            }
            _ => return Ok(()),
        };
        self.answers.send(Some(answer)).map_err(|_| NotSent::Lost)
    }
}

struct Answers(Receiver<Option<ServerMessage>>);

impl Incoming for Answers {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        Ok(self.0.recv().unwrap_or(None))
    }
}

struct NoHangup;

impl Hangup for NoHangup {
    fn hang_up(&self) {}
}

fn welcome() -> ServerMessage {
    ServerMessage::Welcome(Welcome {
        version: VERSION,
        session: SessionId::new("one").unwrap(),
        client: ClientId(1),
        project: ProjectId::new("film").unwrap(),
        event: EventNumber(0),
        grants: Vec::new(),
        deliveries: Vec::new(),
        limits: Limits {
            largest_message_bytes: 1 << 20,
            largest_piece_bytes: 1 << 20,
            commands_in_edit: 1,
            requests_at_once: 8,
            events_waiting: 8,
            operations_kept_s: 60,
        },
        capabilities: String::new(),
    })
}

fn answering(heard: &Arc<Heard>) -> Box<dyn Dial> {
    let heard = Arc::clone(heard);
    Box::new(move || {
        let (answers, coming) = mpsc::channel();
        *heard.line.lock().unwrap() = Some(answers.clone());
        Ok(Line {
            outgoing: Box::new(Answering {
                heard: Arc::clone(&heard),
                answers,
            }),
            incoming: Box::new(Answers(coming)),
            hangup: Box::new(NoHangup),
        })
    })
}

/// Связь вернулась, и темы для новой подписки уже собраны, а тут программа начинает следить за работой. Последней всё равно
/// уходит подписка с её темой: иначе вести о работе больше не приходили бы.
#[test]
fn the_last_subscription_to_leave_is_the_fullest() {
    let heard = Arc::new(Heard::default());
    let settings = Settings::named("helper").unwrap();
    let link = Link::establish(answering(&heard), Entrance::Vouched, settings).unwrap();
    let (watches, watching) = mpsc::channel();
    let (meanwhile, seen) = (link.clone(), Arc::clone(&heard));
    *link.shared.before_subscribing.lock().unwrap() = Some(Box::new(move || {
        thread::spawn(move || watches.send(meanwhile.watch_job(JobId(1)).map(drop)));
        // Просьба соседнего потока уйти раньше этой не должна.
        seen.wait_for(2, FOR_A_REQUEST_THAT_MUST_WAIT);
    }));

    heard.cut();
    watching.recv_timeout(PATIENCE).unwrap().unwrap();
    assert!(heard.wait_for(3, PATIENCE), "{:?}", heard.subscriptions());

    let subscriptions = heard.subscriptions();
    let last = subscriptions.last().unwrap();
    assert!(last.contains(&Topic::Jobs), "{subscriptions:?}");
}

/// Очередь ядра переполнилась, и в разрыве остались темы, которых программа не просила, и новая личность проекта. О ней
/// молчать нельзя: она касается любой подписки.
#[test]
fn a_gap_that_carries_only_a_new_name_is_still_told() {
    let mut state = State::new(8);
    state.listening.set_wanted(&[Topic::Document], None);
    let renamed = ProjectId::new("copy").unwrap();
    state.take(ServerMessage::Gap(Gap {
        lost: None,
        topics: vec![Topic::Jobs],
        resume_after: EventNumber(5),
        project: None,
        renamed: Some(renamed.clone()),
        renamings: Vec::new(),
    }));
    let Some(News::Gap(gap)) = state.news.pop() else {
        panic!("о новой личности не рассказали");
    };
    assert_eq!(gap.renamed, Some(renamed));
}
