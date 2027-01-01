//! Ответ о смене проекта называет именно свою смену, даже когда человек успел открыть третий проект раньше, чем ответ составили.
use super::*;
use protocol::{EventNumber, ProjectOpened, Situation};

/// Меняет проект, как служба, и тут же, до ответа клиенту, человек открывает свой.
struct PersonIsQuicker {
    own: ReplacesItself,
    home: ProjectHome,
    /// Что человек откроет и где.
    then: Mutex<Option<(WeakHost, PathBuf)>>,
}

impl ReplacesProject for PersonIsQuicker {
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        self.own.replace(next, leaving)?;
        let waiting = self.then.lock().unwrap().take();
        if let Some((host, path)) = waiting {
            let host = host.upgrade().unwrap();
            let third = Next::File(Box::new(self.home.read(path).unwrap()));
            self.home
                .replace(&host, third, host.parting_with_all())
                .unwrap();
        }
        Ok(())
    }
}

impl Desk {
    fn now_open(&self) -> Situation {
        let answer = self
            .session
            .handle(self.guest, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            panic!("ответ не об обстановке: {answer:?}");
        };
        *situation
    }

    fn save_having_seen(&self, seen: EventNumber) -> ServerMessage {
        let request = Request::Act(Action {
            operation: OperationId::new(format!("save-after-{}", seen.0)).unwrap(),
            seen: Some(seen),
            action: SAVE.to_owned(),
            input: Value::Null,
        });
        self.session.handle(self.guest, RequestId(1), request)
    }
}

#[test]
fn the_answer_names_its_own_switch_and_not_a_later_one() {
    let home = ProjectHome::default();
    let replaces = Arc::new(PersonIsQuicker {
        own: ReplacesItself::new(home.clone()),
        home: home.clone(),
        then: Mutex::default(),
    });
    let desk = Desk::with(home, replaces.clone());
    replaces.own.serve(&desk.host);
    let [mine, theirs] = ["mine.fcreator", "theirs.fcreator"].map(|name| {
        let path = desk.file(name);
        desk.act(SAVE_AS, json!({ "path": path })).unwrap();
        path
    });
    let before = std::fs::read(&theirs).unwrap();
    *replaces.then.lock().unwrap() = Some((desk.host.weak(), theirs.clone()));

    let opened = desk.act(OPEN, json!({ "path": mine })).unwrap();

    let opened: ProjectOpened = serde_json::from_value(opened).unwrap();
    let now = desk.now_open();
    assert!(opened.event < now.event, "{opened:?}, {}", now.event.0);
    assert_ne!(opened.project, now.project, "открыт уже третий");
    // Правка человека, которой в его файле нет: записать её мог бы только чужой `project.save`.
    desk.mark(3.0);
    let ServerMessage::Refused { refusal, .. } = desk.save_having_seen(opened.event) else {
        panic!("дело о своём проекте легло в чужой");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert_eq!(std::fs::read(&theirs).unwrap(), before, "чужой файл цел");
}

/// Обычное открытие: названное в ответе число годится сразу.
#[test]
fn the_named_event_is_good_for_the_next_action() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    for (action, input) in [(NEW, json!({})), (OPEN, json!({ "path": film }))] {
        let opened = desk.act(action, input).unwrap();
        let opened: ProjectOpened = serde_json::from_value(opened).unwrap();
        assert_eq!(opened.project, desk.now_open().project);
        let saved = desk.save_having_seen(opened.event);
        // У нового проекта файла нет: отказ об этом, а не о смене проекта.
        match saved {
            ServerMessage::Done { .. } => assert_eq!(action, OPEN),
            ServerMessage::Refused { refusal, .. } => {
                assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_NOT_NAMED));
            }
            other => panic!("ответ не о действии: {other:?}"),
        }
    }
}
