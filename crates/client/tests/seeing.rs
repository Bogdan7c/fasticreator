//! Что библиотека вправе считать увиденным программой. Каждая проверка останавливает разговор ровно в опасном месте.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{
    Client, Dial, Error, Line, News, Return, Web,
    line::{Incoming, NotSent, Outgoing},
    protocol::*,
};
use common::*;
use document::{
    editor::SaveTarget,
    model::{
        fixtures::{Fixture, FixtureId},
        project::Project,
    },
};
use kernel::{Acted, Actions, Asked, Cause, Host, Opened};
use serde_json::json;
use std::{
    io,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::SystemTime,
};

const SAVE: &str = "project.save";

/// Программа с одним действием: считает, сколько раз проект «записали».
struct Saves(Arc<AtomicUsize>);

impl Actions for Saves {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: SAVE.to_owned(),
            kind: CapabilityKind::Action,
            summary: "Записывает проект.".to_owned(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "null" }),
            rights: vec![Right::SaveProject],
            rights_by_input: Vec::new(),
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            can_cancel: false,
            refusals: Vec::new(),
        }]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Acted::Done(Value::Null))
    }
}

/// Стол, за которым коннектору `helper` можно смотреть и записывать.
fn table() -> (Bench, Arc<AtomicUsize>) {
    let saved = Arc::new(AtomicUsize::new(0));
    let mut bench = Bench::with(Setting {
        actions: Arc::new(Saves(Arc::clone(&saved))),
        ..Setting::default()
    });
    bench.connector("helper", allow(&[Right::ReadProject, Right::SaveProject]));
    (bench, saved)
}

/// Записывает проект в свой файл, потом копией в другой: у открытого проекта с этого мига другая личность.
fn save_as_a_copy(host: &Host) {
    // Копией он становится только у проекта, у которого уже есть файл.
    for target in [SaveTarget::OwnFile, SaveTarget::OtherFile] {
        let begin = host.begin_save(target, Cause::kernel()).unwrap();
        assert!(host.complete_save(begin.ticket, SystemTime::UNIX_EPOCH));
    }
}

fn open_another(host: &Host) {
    let film: Project = Fixture::load(FixtureId::ManyClips).into_project();
    host.open(Opened::new(film)).unwrap();
}

/// Связь, перед первой подпиской которой случается `then`.
struct BeforeSubscribing {
    outgoing: Box<dyn Outgoing>,
    then: Arc<dyn Fn() + Send + Sync>,
    is_due: Arc<AtomicBool>,
}

impl Outgoing for BeforeSubscribing {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        let is_subscription = matches!(
            message,
            ClientMessage::Request { request, .. } if matches!(**request, Request::Subscribe(_))
        );
        if is_subscription && self.is_due.swap(false, Ordering::SeqCst) {
            (self.then)();
        }
        self.outgoing.send(message)
    }

    fn set_largest_message(&mut self, bytes: u64) {
        self.outgoing.set_largest_message(bytes);
    }
}

/// Другой проект открывают ровно между приветствием и первой подпиской: программа слышала только о прежнем.
#[test]
fn a_switch_between_the_greeting_and_the_subscription_is_not_counted_as_seen() {
    let (bench, saved) = table();
    let web = bench.open_web();
    let host = bench.host.clone();
    let then: Arc<dyn Fn() + Send + Sync> = Arc::new(move || open_another(&host));
    let is_due = Arc::new(AtomicBool::new(true));
    let due = Arc::clone(&is_due);
    let dial = through(Web::at(web.address()), move |line| Line {
        outgoing: Box::new(BeforeSubscribing {
            outgoing: line.outgoing,
            then: Arc::clone(&then),
            is_due: Arc::clone(&due),
        }),
        ..line
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    assert!(!is_due.load(Ordering::SeqCst), "проект открыт до подписки");
    let greeted = helper.welcome().project;

    let refused = helper.act(SAVE, json!({})).unwrap_err();

    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(saved.load(Ordering::SeqCst), 0, "чужой проект не записан");
    // Прочитав, что открыто, программа действует.
    assert_ne!(helper.situation().unwrap().project, greeted);
    helper.act(SAVE, json!({})).unwrap();
    assert_eq!(saved.load(Ordering::SeqCst), 1);
}

/// Связь, которая замечает разрыв о смене проекта.
struct NoticesAGap {
    incoming: Box<dyn Incoming>,
    passed: Arc<AtomicUsize>,
}

impl Incoming for NoticesAGap {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        if matches!(message, Some(ServerMessage::Gap(_))) {
            self.passed.fetch_add(1, Ordering::SeqCst);
        }
        Ok(message)
    }
}

/// Программа не дочитала разрыв с большим номером, а ядро сменилось на новое, где счёт только начат. Старый номер в новом
/// ядре ничего не значит: ни принять чужое за увиденное, ни отказывать, пока новый счёт не дорастёт до старого.
#[test]
fn unread_news_of_a_former_kernel_never_reach_the_new_one() {
    let ((former, _), (next, saved)) = (table(), table());
    let (former_web, next_web) = (former.open_web(), next.open_web());
    let address: Arc<Mutex<SocketAddr>> = Arc::new(Mutex::new(former_web.address()));
    let gaps = Arc::new(AtomicUsize::new(0));
    let (dialled, passed) = (Arc::clone(&address), Arc::clone(&gaps));
    let dial = move || {
        let line = Web::at(*dialled.lock().unwrap()).dial()?;
        Ok(Line {
            incoming: Box::new(NoticesAGap {
                incoming: line.incoming,
                passed: Arc::clone(&passed),
            }),
            ..line
        })
    };
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    for second in 0..20 {
        former.owner_marks(f64::from(second));
    }
    open_another(&former.host);
    wait("разрыв дошёл", || {
        gaps.load(Ordering::SeqCst) > 0
    });
    // Ответ идёт позже разрыва, поэтому к нему тот уже лежит в очереди. Проекту этот ответ никого не учит.
    helper.capabilities().unwrap();
    let former_run = helper.welcome().session;

    *address.lock().unwrap() = next_web.address();
    former.door.end_all();
    wait("связь с новым ядром", || {
        helper.welcome().session != former_run
    });

    let now = helper.welcome();
    let mut news = Vec::new();
    while let Some(one) = helper.next_news(Default::default()).unwrap() {
        news.push(one);
    }
    let [News::Back(Return::Anew), News::Gap(gap)] = news.as_slice() else {
        panic!("ждали новое место и честный разрыв: {news:?}");
    };
    assert_eq!(gap.resume_after, now.event);
    assert_eq!(gap.project.as_ref(), Some(&now.project));
    assert_eq!(gap.lost, None);
    helper.act(SAVE, json!({})).unwrap();
    assert_eq!(saved.load(Ordering::SeqCst), 1);
}

/// Пока связи не было, проект записали копией и открыли другой: о копии программа узнаёт только из разрыва и его не читает.
/// Редактор потом запустили с исходным файлом: программе он чужой — последним она знала копию.
#[test]
fn a_copy_saved_just_before_a_switch_is_the_project_the_program_knows() {
    let former = editing_table(Arc::new(Saves(Arc::default())));
    let saved = Arc::new(AtomicUsize::new(0));
    let next = editing_table(Arc::new(Saves(Arc::clone(&saved))));
    let (former_web, next_web) = (former.open_web(), next.open_web());
    let address = Arc::new(Mutex::new(former_web.address()));
    let (is_cut, gaps) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (dialled, cut) = (Arc::clone(&address), Arc::clone(&is_cut));
    let passed = Arc::clone(&gaps);
    let dial = move || {
        if cut.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::ConnectionRefused));
        }
        let line = Web::at(*dialled.lock().unwrap()).dial()?;
        Ok(Line {
            incoming: Box::new(NoticesAGap {
                incoming: line.incoming,
                passed: Arc::clone(&passed),
            }),
            ..line
        })
    };
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let greeted = helper.welcome();
    helper.subscribe(&[Topic::Document]).unwrap();

    is_cut.store(true, Ordering::SeqCst);
    former.door.end_all();
    save_as_a_copy(&former.host);
    open_another(&former.host);
    is_cut.store(false, Ordering::SeqCst);
    wait("разрыв дошёл", || {
        gaps.load(Ordering::SeqCst) > 0
    });
    // Ответ идёт позже разрыва: к нему библиотека уже знает о смене, а программа разрыва не читала.
    helper.capabilities().unwrap();

    *address.lock().unwrap() = next_web.address();
    former.door.end_all();
    wait("связь с новым ядром", || {
        helper.welcome().session != greeted.session
    });
    assert_eq!(helper.welcome().project, greeted.project, "исходный файл");

    let refused = helper.act(SAVE, json!({})).unwrap_err();
    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(saved.load(Ordering::SeqCst), 0);
}

/// Весть о прежней смене программа читает позже: после неё проект записали копией и открыли ещё один. Старое имя из этой вести
/// копию не заменяет: последней программа знала копию, и проект под прежним именем ей чужой.
#[test]
fn a_late_notice_does_not_rename_the_project_the_program_knows() {
    let former = editing_table(Arc::new(Saves(Arc::default())));
    let saved = Arc::new(AtomicUsize::new(0));
    let next = editing_table(Arc::new(Saves(Arc::clone(&saved))));
    // У нового ядра открыт тот проект, что у прежнего стоял до записи копией.
    open_another(&next.host);
    let (former_web, next_web) = (former.open_web(), next.open_web());
    let address = Arc::new(Mutex::new(former_web.address()));
    let gaps = Arc::new(AtomicUsize::new(0));
    let (dialled, passed) = (Arc::clone(&address), Arc::clone(&gaps));
    let dial = move || {
        let line = Web::at(*dialled.lock().unwrap()).dial()?;
        Ok(Line {
            incoming: Box::new(NoticesAGap {
                incoming: line.incoming,
                passed: Arc::clone(&passed),
            }),
            ..line
        })
    };
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    helper.subscribe(&[Topic::Document]).unwrap();

    open_another(&former.host);
    wait("разрыв дошёл", || {
        gaps.load(Ordering::SeqCst) == 1
    });
    let before_the_copy = helper.situation().unwrap().project;
    save_as_a_copy(&former.host);
    // Ответ идёт позже вестей о записи: библиотека уже знает копию.
    helper.capabilities().unwrap();
    open_another(&former.host);
    wait("второй разрыв дошёл", || {
        gaps.load(Ordering::SeqCst) == 2
    });
    let late = helper.next_news(PATIENCE).unwrap();
    let Some(News::Gap(late)) = late else {
        panic!("ждали разрыв о первой смене: {late:?}");
    };
    assert_eq!(late.project.as_ref(), Some(&before_the_copy));

    let former_run = helper.welcome().session;
    *address.lock().unwrap() = next_web.address();
    former.door.end_all();
    wait("связь с новым ядром", || {
        helper.welcome().session != former_run
    });
    assert_eq!(helper.welcome().project, before_the_copy);

    let refused = helper.act(SAVE, json!({})).unwrap_err();
    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(saved.load(Ordering::SeqCst), 0);
}

/// Личность проекта поменялась: об этом слышит и тот, кто слушает только документ.
#[test]
fn a_listener_of_the_document_hears_that_the_project_was_saved_as_a_copy() {
    let bench = editing_table(Arc::new(Saves(Arc::default())));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    helper.subscribe(&[Topic::Document]).unwrap();

    save_as_a_copy(&bench.host);

    // Кроме неё придут вести о записи самого документа.
    let project = loop {
        if let EventBody::ProjectRenamed { project } = next_event(&helper).body {
            break project;
        }
    };
    assert_eq!(project, helper.situation().unwrap().project);
}

/// Действие не о проекте: личная заметка программы. Что она видела, ядро тут не спрашивает.
const NOTE: &str = "note.keep";

/// Запись проекта и заметка: сколько раз исполнили каждое.
struct SavesAndNotes {
    saves: Saves,
    noted: Arc<AtomicUsize>,
}

impl Actions for SavesAndNotes {
    fn list(&self) -> Vec<Capability> {
        let mut list = self.saves.list();
        list.push(Capability {
            id: NOTE.to_owned(),
            summary: "Запоминает заметку.".to_owned(),
            ..list[0].clone()
        });
        list
    }

    fn is_about_project(&self, action: &str, _: &Value) -> bool {
        action != NOTE
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        if action != NOTE {
            return self.saves.perform(asked, action, input);
        }
        self.noted.fetch_add(1, Ordering::SeqCst);
        Ok(Acted::Done(Value::Null))
    }
}

/// Редактор запустили с другим проектом, и программа его ещё не читала. Дела с проектом она не делает, а то, что не о нём,
/// идёт как шло: что о проекте, а что нет, решает ядро, а не библиотека.
#[test]
fn after_a_restart_what_is_not_about_the_project_still_goes_through() {
    let former = editing_table(Arc::new(Saves(Arc::default())));
    open_another(&former.host);
    let (saved, noted) = (Arc::new(AtomicUsize::new(0)), Arc::default());
    let actions = SavesAndNotes {
        saves: Saves(Arc::clone(&saved)),
        noted: Arc::clone(&noted),
    };
    let next = editing_table(Arc::new(actions));
    let (former_web, next_web) = (former.open_web(), next.open_web());
    let address = Arc::new(Mutex::new(former_web.address()));
    let dialled = Arc::clone(&address);
    let dial = move || Web::at(*dialled.lock().unwrap()).dial();
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let former_run = helper.welcome().session;
    *address.lock().unwrap() = next_web.address();
    former.door.end_all();
    wait("связь с новым ядром", || {
        helper.welcome().session != former_run
    });

    helper.act(NOTE, json!({})).unwrap();
    let refused = helper.act(SAVE, json!({})).unwrap_err();

    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(noted.load(Ordering::SeqCst), 1);
    assert_eq!(saved.load(Ordering::SeqCst), 0);
}

/// Действие, на которое ядро пока отвечает «занято»: считает, сколько раз его просили.
struct AlwaysBusy(Arc<AtomicUsize>);

impl Actions for AlwaysBusy {
    fn list(&self) -> Vec<Capability> {
        Saves(Arc::default()).list()
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(Refusal::new(RefusalCode::Busy))
    }
}

/// Стол, за которым `helper` может ещё и править. Счёт событий начат не с нуля, как у настоящей программы.
fn editing_table(actions: Arc<dyn Actions>) -> Bench {
    let mut bench = Bench::with(Setting {
        actions,
        events_from: EventNumber(1_000),
        ..Setting::default()
    });
    let rights = [Right::ReadProject, Right::EditDirectly, Right::SaveProject];
    bench.connector("helper", allow(&rights));
    bench
}

/// Один поток программы приготовил пакет и жест и ждёт, пока занятое ядро запишет проект. Редактор тем временем запустили
/// с другим проектом, и другой поток той же программы прочитал, что открыто. Приготовленное до этого не становится от этого
/// делом о новом проекте, хотя само ядро его приняло бы: и версии, и событий в нём уже больше названных.
#[test]
fn work_prepared_before_a_restart_stays_about_the_project_it_was_prepared_for() {
    let asked = Arc::new(AtomicUsize::new(0));
    let former = editing_table(Arc::new(AlwaysBusy(Arc::clone(&asked))));
    open_another(&former.host);
    let saved = Arc::new(AtomicUsize::new(0));
    let next = editing_table(Arc::new(Saves(Arc::clone(&saved))));
    // Оба редактора стоят на одной и той же версии: открытие другого проекта и восемь меток против девяти меток.
    for second in 0..8 {
        former.owner_marks(f64::from(second));
    }
    for second in 0..9 {
        next.owner_marks(f64::from(second));
    }
    let (former_web, next_web) = (former.open_web(), next.open_web());
    // А событий в новом заведомо больше: приходы и уходы версий не меняют.
    for _ in 0..8 {
        come_by_web(&next_web, "helper").unwrap().close();
    }
    let address = Arc::new(Mutex::new(former_web.address()));
    let dialled = Arc::clone(&address);
    let dial = move || Web::at(*dialled.lock().unwrap()).dial();
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let read = helper.situation().unwrap();
    let of_next = next.session.view(next.window).unwrap().revision;
    assert_eq!(
        of_next.value(),
        read.revision.0,
        "иначе отказало бы и само ядро"
    );
    let edit = helper.edit(place(), read.revision);
    let edit = edit.command("marker.add", json!({ "at": "90s" }));
    let mut gesture = helper.gesture(place(), read.revision).unwrap();
    let marks = next.markers();

    std::thread::scope(|scope| {
        let saving = scope.spawn(|| helper.act(SAVE, json!({})));
        // Перерывы между повторами уже самые долгие, и ответ на последнюю просьбу дошёл: связь рвётся между просьбами.
        wait("занято не раз", || {
            asked.load(Ordering::SeqCst) >= 6
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let former_run = helper.welcome().session;
        *address.lock().unwrap() = next_web.address();
        former.door.end_all();
        wait("связь с новым ядром", || {
            helper.welcome().session != former_run
        });
        assert_ne!(helper.situation().unwrap().project, read.project);
        let refused = saving.join().unwrap().unwrap_err();
        assert_eq!(refused.reason(), Some("project.replaced"));
    });

    assert_eq!(saved.load(Ordering::SeqCst), 0, "чужой проект не записан");
    let refused = edit.send().unwrap_err();
    assert_eq!(refused.reason(), Some("project.replaced"));
    // Отказала сама библиотека: что прочитать, чтобы решать заново, она говорит.
    let Error::Refused(local) = refused else {
        panic!("ждали отказ: {refused}");
    };
    assert_eq!(local.details.get("read"), Some(&json!("situation")));
    let refused = gesture.commit().unwrap_err();
    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(next.markers(), marks, "документ нового проекта цел");
    // Решённое заново, по прочитанному теперь, проходит.
    mark(&helper, "91s").unwrap();
    helper.act(SAVE, json!({})).unwrap();
    assert_eq!(saved.load(Ordering::SeqCst), 1);
}

/// Номер из прошлого запуска может оказаться больше всех нынешних. Молча ждать, пока счёт до него дорастёт, нельзя: всё
/// новое было бы выброшено.
#[test]
fn listening_from_an_event_that_never_happened_is_answered_with_a_gap() {
    let bench = editing_table(Arc::new(Saves(Arc::default())));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let never = EventNumber(u64::MAX / 2);

    let begun = helper.subscribe_after(&[Topic::Document], never).unwrap();

    let news = helper.next_news(PATIENCE).unwrap();
    let Some(News::Gap(gap)) = news else {
        panic!("ждали разрыв: {news:?}");
    };
    assert_eq!(gap.resume_after, begun.from);
    assert_eq!(gap.topics, [Topic::Document]);
    bench.owner_marks(1.0);
    assert!(matches!(next_event(&helper).body, EventBody::Edited { .. }));
}
