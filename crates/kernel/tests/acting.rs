//! Действия вне документа и ресурсы на время: делает их программа, а права, повторы, работы и сроки ведёт сессия.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow, code,
    desk::{Client, Desk, MAIN, everything, film, moment, opened, settings},
    grant,
};
use kernel::*;
use operations::Access;
use protocol::*;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// Программа в миниатюре: сохраняет, выводит фильм, открывает другой проект.
#[derive(Default)]
struct Studio {
    host: OnceLock<Host>,
    done: Mutex<Vec<String>>,
}

impl Studio {
    fn capability(id: &str, kind: CapabilityKind, rights: Vec<Right>) -> Capability {
        Capability {
            id: id.to_owned(),
            kind,
            summary: "Проверка.".to_owned(),
            input: json!({"type": "object"}),
            output: json!({}),
            rights,
            history: HistoryEffect::None,
            can_cancel: kind == CapabilityKind::Job,
            refusals: Vec::new(),
        }
    }
}

impl Actions for Studio {
    fn list(&self) -> Vec<Capability> {
        use CapabilityKind::{Action, Job};
        vec![
            Self::capability("project.save", Action, vec![Right::SaveProject]),
            Self::capability("project.open", Action, vec![Right::SaveProject]),
            Self::capability("export.start", Job, vec![Right::Export, Right::WriteFiles]),
        ]
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        if action != "export.start" {
            return Ok(Vec::new());
        }
        let path = input["path"].as_str().map(str::to_owned);
        let path = path.ok_or_else(|| Refusal::new(RefusalCode::Malformed).in_field("path"))?;
        Ok(vec![Access {
            right: Right::WriteFiles,
            path: Some(path),
        }])
    }

    fn perform(&self, asked: &Asked, action: &str, _: &Value) -> Result<Acted, Refusal> {
        let done = format!("{action} for {}", asked.operation);
        self.done.lock().unwrap().push(done);
        match action {
            "export.start" => {
                let order = JobOrder::new("export.video", Priority::Background);
                Ok(Acted::Ordered(Box::new(order)))
            }
            "project.open" => {
                // Действие само обращается к сессии: замок в это время свободен.
                let project = self.host.get().unwrap().open(opened(film()))?;
                Ok(Acted::Done(json!({ "project": project })))
            }
            _ => Ok(Acted::Done(Value::Null)),
        }
    }
}

fn studio() -> (Desk, Arc<Studio>) {
    let studio = Arc::new(Studio::default());
    let desk = Desk::acting(studio.clone());
    assert!(studio.host.set(desk.host.clone()).is_ok());
    (desk, studio)
}

fn folder(name: &str) -> PathBuf {
    let name = format!("fasticreator-acting-{}-{name}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder.canonicalize().unwrap()
}

/// Действия программы стоят в одном списке с операциями языка, и у каждого сказано, можно ли его сейчас.
#[test]
fn actions_are_listed_next_to_the_language() {
    let (desk, _) = studio();
    let ann = desk.join("ann", vec![allow(Right::ReadProject), allow(Right::Export)]);
    let ServerMessage::Capabilities { list, .. } = ann.ask(Request::Capabilities) else {
        panic!("ждали списка");
    };
    let names: Vec<_> = list.iter().map(|own| own.id.as_str()).collect();
    for name in [
        "clip.delete",
        "clip.list",
        "job.cancel",
        "project.save",
        "export.start",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    let ask = Ask {
        place: Place::root(MAIN),
        operations: Vec::new(),
        objects: Vec::new(),
        at: None,
    };
    let ServerMessage::Availability { list, .. } = ann.ask(Request::Availability(ask)) else {
        panic!("ждали доступности");
    };
    let right = |name: &str| match &list[name] {
        Availability::Ready => None,
        Availability::Refused(refusal) => refusal.missing_right,
    };
    assert_eq!(right("project.save"), Some(Right::SaveProject));
    assert_eq!(right("export.start"), Some(Right::WriteFiles));
    assert_eq!(right("clip.delete"), Some(Right::EditDirectly));
    assert_eq!(list["job.cancel"], Availability::Ready);
    assert!(!list.contains_key("clip.list"), "чтение доступно всегда");
}

/// Долгое действие отвечает номером работы. Она держится на всех своих правах: забрали право на папку — остановлена и она,
/// хотя право на вывод осталось.
#[test]
fn a_long_action_answers_with_a_job() {
    let (desk, _) = studio();
    let folder = folder("export");
    let mut files = grant(Right::WriteFiles, Decision::Allow);
    files.scope.folders = vec![folder.display().to_string()];
    let export = || allow(Right::Export);
    let ann = desk.join("ann", vec![allow(Right::ReadProject), export(), files]);
    let film = |path: PathBuf| json!({ "path": path.display().to_string() });
    let outside = ann.act(
        "outside",
        "export.start",
        film(std::env::temp_dir().join("a.mp4")),
    );
    assert_eq!(code(outside).1, reasons::OUTSIDE_FOLDERS);
    let answer = ann
        .act("inside", "export.start", film(folder.join("a.mp4")))
        .unwrap();
    let job = JobId(answer["job"].as_u64().unwrap());
    let run = desk.host.start_next_job(&["export.video"]).unwrap();
    let known = desk.session.job(ann.link, job).unwrap();
    assert_eq!(known.operation, Some(common::operation("inside")));
    assert_eq!(
        ann.act("inside", "export.start", film(folder.join("a.mp4")))
            .unwrap(),
        answer
    );

    let left = common::rights(vec![allow(Right::ReadProject), export()]);
    desk.session
        .set_rights(desk.window, &common::connector("ann"), left)
        .unwrap();
    assert!(run.should_stop());
    let settled = desk
        .host
        .finish_job(run, Outcome::Done(None), &InputVersions::new());
    assert_eq!(settled, Settled::Stopped);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Работу отменяют действием самой сессии. Чужую — нельзя.
#[test]
fn a_job_is_cancelled_by_its_owner() {
    let (desk, _) = studio();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let folder = folder("cancel");
    let film = json!({ "path": folder.join("a.mp4").display().to_string() });
    let job = ann.act("export", "export.start", film).unwrap();
    assert_eq!(
        code(bob.act("cancel", "job.cancel", job.clone())).0,
        RefusalCode::Forbidden
    );
    ann.act("cancel", "job.cancel", job.clone()).unwrap();
    // Повтор не отменяет второй раз: ответ прежний, а не «уже отменена».
    ann.act("cancel", "job.cancel", job.clone()).unwrap();
    assert_eq!(
        code(ann.act("again", "job.cancel", job)).1,
        reasons::JOB_IS_OVER
    );
    assert_eq!(
        code(ann.act("nothing", "job.cancel", json!({}))).0,
        RefusalCode::Malformed
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// Действие открыло другой проект, а ответ потерялся. Повтор находит его уже в новом: второй раз проект не открывают.
#[test]
fn an_action_that_opens_a_project_is_not_repeated() {
    let (desk, studio) = studio();
    let ann = desk.editor("ann");
    let before = ann.situation().project;
    let first = ann.act("open", "project.open", json!({})).unwrap();
    assert_eq!(first["project"], json!(ann.situation().project));
    assert_ne!(ann.situation().project, before);
    assert_eq!(ann.act("open", "project.open", json!({})).unwrap(), first);
    assert_eq!(studio.done.lock().unwrap().len(), 1);
    // Сделанное в прежнем проекте за сделанное в этом не выдают.
    let save = ann.act("save", "project.save", json!({}));
    save.unwrap();
    desk.host.open(opened(film())).unwrap();
    let late = ann.act("save", "project.save", json!({}));
    assert_eq!(code(late).1, reasons::OPERATION_OF_FORMER_PROJECT);
}

/// Пока действие идёт, та же просьба не заводит второго такого же, а говорит, что оно ещё делается.
#[test]
fn an_action_underway_is_not_started_again() {
    let (desk, studio) = studio();
    let ann = desk.editor("ann");
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            // Второй вход — запомнить итог: само действие уже выполнено.
            clock.stop_me_before_entry(2);
            client.act("save", "project.save", json!({}))
        });
        desk.clock.wait_until_stopped();
        let same = ann.act("save", "project.save", json!({})).unwrap_err();
        assert_eq!(same.reason.as_deref(), Some(reasons::OPERATION_UNDERWAY));
        assert!(same.may_retry());
        // Клиент отключился. Дело всё равно доведено до конца, и ответ его ждёт.
        desk.session.disconnect(ann.link);
        desk.clock.let_go();
        running.join().unwrap().unwrap();
    });
    let arrival = common::arrival("ann", common::guest("ann"));
    let session = SessionId::new("run-1").unwrap();
    let back = common::comes_back(arrival, &session, ann.id());
    let link = desk.session.connect(back).unwrap().link;
    let back = Client::new(desk.session.clone(), link);
    back.act("save", "project.save", json!({})).unwrap();
    assert_eq!(studio.done.lock().unwrap().len(), 1);
}

/// Программа без действий и кадров отвечает «здесь этого нет», а неизвестное имя среди известных — «такого не бывает».
#[test]
fn what_is_not_here_is_said_so() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let refusal = ann.act("save", "project.save", json!({})).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Unavailable);
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::ACTION_NOT_AVAILABLE)
    );
    let frame = Request::Acquire {
        resource: "frame".to_owned(),
        input: Value::Null,
        place: Place::root(MAIN),
    };
    let ServerMessage::Refused { refusal, .. } = ann.ask(frame) else {
        panic!("кадров здесь нет");
    };
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::RESOURCE_NOT_AVAILABLE)
    );
    let (other, _) = studio();
    let ann = other.editor("ann");
    assert_eq!(
        code(ann.act("dance", "dance", json!({}))).0,
        RefusalCode::UnknownOperation
    );
}

/// Кадры, которые помнят, сколько их ещё держат.
struct Frames(Arc<AtomicU64>);

struct Held(Arc<AtomicU64>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Resources for Frames {
    fn supply(&self, _: ClientId, _: &str, input: &Value, _: &Place) -> Result<Supply, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Supply {
            offer: common::picture(input["bytes"].as_u64().unwrap(), moment(5)),
            resource: Arc::new(Held(self.0.clone())),
        })
    }
}

/// Кадр живёт, пока жива аренда, чем бы та ни кончилась: возвратом, сроком, обрывом, отказом в самой аренде или другим
/// проектом.
#[test]
fn a_frame_lives_exactly_as_long_as_its_lease() {
    let held = Arc::new(AtomicU64::new(0));
    let frames = Arc::new(Frames(held.clone()));
    let desk = Desk::on(film(), settings(), |ports| Ports {
        resources: frames,
        ..ports
    });
    let ann = desk.join("ann", everything());
    let take = |client: &Client, bytes: u64| {
        client.ask(Request::Acquire {
            resource: "frame".to_owned(),
            input: json!({ "bytes": bytes }),
            place: Place::root(MAIN),
        })
    };
    let lease = |client: &Client| match take(client, 16) {
        ServerMessage::Lease { lease, .. } => lease.id,
        other => panic!("{other:?}"),
    };
    let count = || held.load(Ordering::SeqCst);

    let first = lease(&ann);
    assert!(desk.session.resource(ann.link, first).unwrap().is::<Held>());
    assert_eq!(count(), 1);
    ann.ask(Request::Release { resource: first });
    assert_eq!(count(), 0);
    assert_eq!(
        code(desk.session.resource(ann.link, first)).1,
        reasons::LEASE_OVER
    );

    lease(&ann);
    desk.clock.pass(6);
    desk.host.tick();
    assert_eq!(count(), 0, "срок вышел");

    assert!(matches!(take(&ann, 1 << 30), ServerMessage::Refused { .. }));
    assert_eq!(count(), 0, "не поместился — не держим");

    lease(&ann);
    desk.host.open(opened(film())).unwrap();
    assert_eq!(count(), 0, "другой проект");

    lease(&ann);
    desk.session.disconnect(ann.link);
    assert_eq!(count(), 0, "клиент ушёл");
}

/// Сторож спит до ближайшего срока. Появился срок ближе — его будят, а не оставляют проспать.
#[test]
fn the_keeper_is_woken_for_a_nearer_deadline() {
    let frames = Arc::new(Frames(Arc::default()));
    let desk = Desk::on(film(), settings(), |ports| Ports {
        resources: frames,
        ..ports
    });
    let ann = desk.editor("ann");
    let mut ear = desk.host.ear_for_tick();
    desk.host.tick();
    ear.has_news();
    let take = Request::Acquire {
        resource: "frame".to_owned(),
        input: json!({ "bytes": 16 }),
        place: Place::root(MAIN),
    };
    ann.ask(take);
    assert!(ear.has_news(), "у аренды срок пять секунд");
    assert!(desk.host.tick().unwrap() <= moment(5));
}
