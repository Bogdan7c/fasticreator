//! Под одним ключом — один ответ, что бы ни случилось между просьбами: оборвалась связь, сменились пределы, пропал файл,
//! прошёл двойник или ответ давно забыт.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    cut::desk_with_cuts,
    desk::{
        Client, Desk, capability, clips, command, fade, film, mark, package, session_limits,
        settings,
    },
    folder::Folder,
};
use kernel::*;
use operations::Access;
use protocol::*;
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Barrier, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

/// Связь оборвалась раньше, чем просьба дошла. Это не ответ на неё: вернувшийся клиент присылает ту же самую, и она проходит.
#[test]
fn a_request_through_a_closed_link_is_not_answered_for_good() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let paint = package("paint", desk.revision(), vec![fade(&clips[0], 5.0)]);
    let closed = |answer| {
        let (code, reason) = code(answer);
        assert_eq!(code, RefusalCode::Forbidden);
        assert_eq!(reason, reasons::CONNECTION_CLOSED);
    };
    desk.session.disconnect(ann.link);
    closed(ann.edit(paint.clone()));
    let ann = ann.returns("ann");
    let painted = ann.edit(paint).unwrap();
    assert!(!painted.repeated);

    desk.session.disconnect(ann.link);
    closed(ann.undo("undo", painted.revision));
    let ann = ann.returns("ann");
    ann.undo("undo", painted.revision).unwrap();
    // Обрыв — не проступок клиента: в списке его отказов пусто.
    assert_eq!(ann.situation().refusals, []);
}

/// Повтор сделанного получает прежнюю квитанцию, даже если сейчас такую просьбу не приняли бы: владелец уменьшил предел команд,
/// а файл, который она называла, пропал.
#[test]
fn a_repeat_does_not_meet_new_obstacles() {
    let folder = Folder::new("obstacles");
    let desk = Desk::new();
    let ann = desk.editor("ann");
    folder.file("real.mp4", "x");
    let path = folder.link("link.mp4", "real.mp4");
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    let commands = vec![
        command("media.add", json!({ "file": file })),
        mark(0.5),
        mark(0.75),
    ];
    let edit = package("three", desk.revision(), commands);
    let first = ann.edit(edit.clone()).unwrap();
    let mut few = session_limits();
    few.commands_in_edit = 2;
    desk.host.set_limits(settings().hub, few);
    folder.remove("real.mp4");
    for _ in 0..2 {
        let again = ann.edit(edit.clone()).unwrap();
        assert!(again.repeated);
        assert_eq!(again.revision, first.revision);
    }
}

/// Действие, которое второй раз и начать нельзя: после первого программа отказывает уже на вопрос о правах.
struct Moves {
    done: AtomicU64,
    is_gone: AtomicBool,
}

impl Actions for Moves {
    fn list(&self) -> Vec<Capability> {
        vec![
            capability("file.move", CapabilityKind::Action, vec![Right::Export]),
            capability("free.tick", CapabilityKind::Action, Vec::new()),
        ]
    }

    fn access(&self, _: &str, _: &Value) -> Result<Vec<Access>, Refusal> {
        if self.is_gone.load(Ordering::SeqCst) {
            return Err(Refusal::new(RefusalCode::NotFound).because("file.gone"));
        }
        Ok(Vec::new())
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.is_gone.store(true, Ordering::SeqCst);
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Acted::Done(json!(done)))
    }
}

#[test]
fn a_repeated_action_is_not_asked_about_again() {
    let moves = Arc::new(Moves {
        done: AtomicU64::new(0),
        is_gone: AtomicBool::new(false),
    });
    let desk = Desk::acting(moves.clone());
    let ann = desk.editor("ann");
    let first = ann.act("move", "file.move", json!({})).unwrap();
    assert_eq!(ann.act("move", "file.move", json!({})), Ok(first));
    // Забрали право — забрали и ответ: он тоже выдача.
    let rights = common::rights(vec![common::allow(Right::ReadProject)]);
    let connector = common::connector("ann");
    desk.session
        .set_rights(desk.window, &connector, rights)
        .unwrap();
    let (code, _) = code(ann.act("move", "file.move", json!({})));
    assert_eq!(code, RefusalCode::Forbidden);
    assert_eq!(moves.done.load(Ordering::SeqCst), 1);
}

/// Клиенту отказали: нет права. Это не о самой просьбе: право дали, и она проходит под тем же ключом.
#[test]
fn a_denied_request_passes_when_the_right_is_given() {
    let desk = Desk::new();
    let ann = desk.join("ann", vec![common::allow(Right::ReadProject)]);
    let edit = package("mark", desk.revision(), vec![mark(0.5)]);
    for _ in 0..2 {
        let refusal = ann.edit(edit.clone()).unwrap_err();
        assert_eq!(refusal.missing_right, Some(Right::EditDirectly));
    }
    let rights = common::rights(common::desk::everything());
    let connector = common::connector("ann");
    desk.session
        .set_rights(desk.window, &connector, rights)
        .unwrap();
    assert!(!ann.edit(edit).unwrap().repeated);
}

/// Правка стояла на двух правах: править и читать файлы. Забрали второе — прежнего ответа больше нет, хотя править всё ещё
/// можно. Вернули — снова есть.
#[test]
fn a_repeat_needs_every_right_the_answer_stood_on() {
    let folder = Folder::new("both-rights");
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let path = folder.file("film.mp4", "film");
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    let add = vec![command("media.add", json!({ "file": file }))];
    let edit = package("add", desk.revision(), add);
    let first = ann.edit(edit.clone()).unwrap();
    let give = |rights: Vec<Grant>| {
        let connector = common::connector("ann");
        let rights = common::rights(rights);
        desk.session.set_rights(desk.window, &connector, rights)
    };
    let all = common::desk::everything();
    let without = |right| all.iter().filter(move |one| one.right != right).cloned();
    give(without(Right::ReadFiles).collect()).unwrap();
    let refusal = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    give(all.clone()).unwrap();
    assert_eq!(ann.edit(edit).unwrap().revision, first.revision);
}

/// Действие, которое не требует никаких прав, открыто каждому подключённому, и ответ на него — тоже.
#[test]
fn an_action_without_rights_is_repeated_without_them() {
    let moves = Arc::new(Moves {
        done: AtomicU64::new(0),
        is_gone: AtomicBool::new(false),
    });
    let desk = Desk::acting(moves);
    let nobody = desk.join("nobody", Vec::new());
    let first = nobody.act("tick", "free.tick", json!({})).unwrap();
    assert_eq!(nobody.act("tick", "free.tick", json!({})), Ok(first));
}

/// Под ключом сделанной правки пришла другая просьба. Ей отказано, а ответ на первую остался: её повтор по-прежнему повтор, и
/// второй раз она не исполнится, сколько бы ответов с тех пор ни вытеснили.
#[test]
fn a_foreign_request_does_not_erase_the_receipt() {
    let mut few = settings();
    few.hub.operations.answers = 4;
    few.hub.operations.forgotten = 1;
    let desk = Desk::with(film(), few, Arc::new(NothingHere));
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let start = desk.revision();
    let paint = package("key", start, vec![fade(&clips[0], 5.0)]);
    let painted = ann.edit(paint.clone()).unwrap();
    let other = package("key", start, vec![fade(&clips[0], 6.0)]);
    for _ in 0..3 {
        let (code, reason) = code(ann.edit(other.clone()));
        assert_eq!(code, RefusalCode::OperationMismatch);
        assert_eq!(reason, reasons::OPERATION_CHANGED);
    }
    let again = ann.edit(paint.clone()).unwrap();
    assert_eq!((again.repeated, again.revision), (true, painted.revision));
    for step in 0..6 {
        ann.send(
            &format!("mark-{step}"),
            vec![mark(0.1 * f64::from(step + 1))],
        )
        .unwrap();
    }
    let late = ann.edit(paint).unwrap_err();
    assert_eq!(late.code, RefusalCode::OutcomeUnknown);
}

/// Действие сделано, ответ и сама отметка о нём вытеснены. Поздний повтор узнают по событию, которое клиент видел, и второй раз
/// его не делают. Новой просьбе это не мешает.
#[test]
fn a_forgotten_action_is_not_done_again() {
    let moves = Arc::new(Moves {
        done: AtomicU64::new(0),
        is_gone: AtomicBool::new(false),
    });
    let mut few = settings();
    few.hub.operations.answers = 1;
    few.hub.operations.forgotten = 1;
    let desk = Desk::with(film(), few, moves.clone());
    let ann = desk.editor("ann");
    let seen = ann.situation().event;
    ann.act_seeing(seen, "move", "file.move", json!({}))
        .unwrap();
    for step in 0..4 {
        ann.send(
            &format!("mark-{step}"),
            vec![mark(0.1 * f64::from(step + 1))],
        )
        .unwrap();
    }
    moves.is_gone.store(false, Ordering::SeqCst);
    let late = ann.act_seeing(seen, "move", "file.move", json!({}));
    assert_eq!(code(late).0, RefusalCode::OutcomeUnknown);
    assert_eq!(moves.done.load(Ordering::SeqCst), 1);
    let seen = ann.situation().event;
    ann.act_seeing(seen, "next", "file.move", json!({}))
        .unwrap();
    // События, которого ещё не было, клиент видеть не мог.
    let ahead = ann.act_seeing(EventNumber(seen.0 + 100), "ahead", "file.move", json!({}));
    let unknown = reasons::EVENT_UNKNOWN.to_owned();
    assert_eq!(code(ahead), (RefusalCode::Malformed, unknown));
}

/// Действие упало на полпути, и что оно успело, не знает никто. Отметка о нём вытеснена, событий с тех пор не было, но второй раз
/// его всё равно не делают.
#[test]
fn a_forgotten_crash_is_not_repeated() {
    struct Falls(AtomicU64);
    impl Actions for Falls {
        fn list(&self) -> Vec<Capability> {
            let falls = |id| capability(id, CapabilityKind::Action, Vec::new());
            vec![falls("fall"), falls("fall.too"), falls("fall.again")]
        }

        fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("упали на полпути");
        }
    }
    let falls = Arc::new(Falls(AtomicU64::new(0)));
    let mut few = settings();
    few.hub.operations.answers = 1;
    few.hub.operations.forgotten = 1;
    let desk = Desk::with(film(), few, falls.clone());
    let ann = desk.editor("ann");
    let seen = ann.situation().event;
    for (key, action) in [("a", "fall"), ("b", "fall.too"), ("c", "fall.again")] {
        let (code, _) = code(ann.act_seeing(seen, key, action, json!({})));
        assert_eq!(code, RefusalCode::OutcomeUnknown);
    }
    let last = ann.situation().event;
    let late = ann.act_seeing(last, "a", "fall", json!({}));
    assert_eq!(code(late).0, RefusalCode::OutcomeUnknown);
    assert_eq!(falls.0.load(Ordering::SeqCst), 3);
}

/// Двойник прошёл между любыми двумя шагами. Ответ у обоих один — тот, что запомнен первым.
#[test]
fn a_twin_between_any_two_steps_changes_nothing() {
    type Ask = Box<dyn Fn(&Client) -> Result<Receipt, Refusal> + Send + Sync>;
    let requests: Vec<(&str, Ask)> = vec![
        (
            "правка",
            Box::new(|ann| {
                let clip = clips(&film())[0].clone();
                ann.edit(package("twin", Revision(1), vec![fade(&clip, 5.0)]))
            }),
        ),
        ("отмена", Box::new(|ann| ann.undo("twin", Revision(2)))),
        ("пустой жест", Box::new(|ann| ann.commit(1, 2, "twin"))),
        (
            "отказ",
            Box::new(|ann| {
                let wrong = vec![fade("clip:999", 5.0)];
                ann.edit(package("twin", Revision(1), wrong))
            }),
        ),
    ];
    for (name, ask) in requests {
        let ask: Arc<Ask> = Arc::new(ask);
        let mut cuts = 0;
        for entry in 1..12 {
            let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
            let ann = desk.editor("ann");
            let clips = clips(&desk.document());
            assert_eq!(desk.revision(), Revision(1));
            if name == "отмена" {
                ann.send("before", vec![fade(&clips[0], 40.0)]).unwrap();
            }
            if name == "пустой жест" {
                let was = ann.opacity(&clips[0]);
                ann.begin(1).unwrap();
                ann.show(1, 1, vec![fade(&clips[0], 1.0)]).unwrap();
                ann.show(1, 2, vec![fade(&clips[0], was)]).unwrap();
            }
            let first = Arc::new(Mutex::new(None));
            let (slot, twin, same) = (first.clone(), ann.clone(), ask.clone());
            cut.before_entry(entry, move || *slot.lock().unwrap() = Some(same(&twin)));
            let second = ask(&ann);
            if !cut.has_happened() {
                break;
            }
            cuts += 1;
            let revision = desk.revision();
            let later = ask(&ann);
            let told = |answer: &Result<Receipt, Refusal>| match answer {
                Ok(receipt) => Ok(receipt.revision),
                Err(refusal) => Err((refusal.code, refusal.reason.clone())),
            };
            let first = told(first.lock().unwrap().as_ref().unwrap());
            assert_eq!(told(&second), first, "{name}, вход {entry}");
            assert_eq!(told(&later), first, "{name}, вход {entry}");
            assert_eq!(desk.revision(), revision, "{name}, вход {entry}");
        }
        assert!(cuts > 0, "{name}: сосед ни разу не успел вмешаться");
    }
}

/// То же настоящими потоками: каждую просьбу шлют двумя путями сразу, а рядом правит другой.
#[test]
fn twins_in_two_threads_agree() {
    const STEPS: u32 = 12;
    for round in 0..15 {
        let desk = Desk::new();
        let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
        let clips = clips(&desk.document());
        let answers: Mutex<BTreeMap<String, Vec<_>>> = Mutex::default();
        let gate = Barrier::new(2);
        let seen = Mutex::new(desk.revision());
        let ask_both_ways = || {
            for step in 0..STEPS {
                if gate.wait().is_leader() {
                    *seen.lock().unwrap() = desk.revision();
                }
                gate.wait();
                let seen = *seen.lock().unwrap();
                let key = format!("ann-{step}");
                let answer = if step % 3 == 2 {
                    ann.undo(&key, seen)
                } else {
                    let clip = &clips[(step % 3) as usize];
                    let value = f64::from(step + round);
                    ann.edit(package(&key, seen, vec![fade(clip, value)]))
                };
                let told = match answer {
                    Ok(receipt) => Some(Ok(receipt.revision)),
                    Err(refusal) if refusal.may_retry() => None,
                    Err(refusal) => Some(Err(refusal.reason)),
                };
                let mut answers = answers.lock().unwrap();
                answers.entry(key).or_default().extend(told);
                drop(answers);
                gate.wait();
            }
        };
        std::thread::scope(|threads| {
            threads.spawn(ask_both_ways);
            threads.spawn(ask_both_ways);
            for step in 0..40_u32 {
                let clip = &clips[(step % 3) as usize];
                let _ = bob.send(&format!("bob-{step}"), vec![fade(clip, f64::from(step))]);
            }
        });
        for (key, told) in answers.into_inner().unwrap() {
            assert!(
                told.windows(2).all(|pair| pair[0] == pair[1]),
                "{key}: {told:?}"
            );
        }
    }
}
