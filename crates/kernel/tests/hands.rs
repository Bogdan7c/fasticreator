//! Жест под рукой, когда рядом работают другие: опоздавшее подтверждение не трогает нового жеста, чужое окно — своего, соседняя
//! правка не заставляет переспрашивать, а о снятом жесте хозяин узнаёт сразу.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    arrival, code,
    cut::desk_with_cuts,
    desk::{
        Client, Desk, clips, command, fade, film, mark, opened, session_limits, settings, turn,
    },
};
use document::{
    editor::{Batch, CommandError, EditorCommand, GestureOutcome},
    model::{project::Place as Spot, time::Time},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{Arc, OnceLock};

fn delete(clip: &str) -> Vec<Command> {
    vec![command("clip.delete", json!({ "clips": [clip] }))]
}

/// Подтверждение снятого жеста застряло, а клиент за это время вернулся и повёл новый. Опоздавшее нового не закрывает, на каком
/// бы шаге оно ни застряло.
#[test]
fn a_late_commit_does_not_close_the_next_gesture() {
    let mut cuts = 0;
    for entry in 1..12 {
        let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
        let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
        let clips = clips(&desk.document());
        ann.begin(1).unwrap();
        ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
        bob.send("delete", delete(&clips[0])).unwrap();
        let next: Arc<OnceLock<Client>> = Arc::default();
        let (slot, old, clip) = (next.clone(), ann.clone(), clips[1].clone());
        cut.before_entry(entry, move || {
            let back = old.comes_back("ann");
            back.begin(2).unwrap();
            back.show(2, 1, vec![fade(&clip, 77.0)]).unwrap();
            assert!(slot.set(back).is_ok());
        });
        ann.commit(1, 1, "late").unwrap_err();
        if !cut.has_happened() {
            break;
        }
        cuts += 1;
        let back = next.get().unwrap();
        let open = back.situation().gesture.map(|open| open.gesture);
        assert_eq!(open, Some(GestureId(2)), "вход {entry}");
        back.commit(2, 1, "next").unwrap();
        assert_eq!(back.opacity(&clips[1]), 77.0);
    }
    assert!(cuts > 0, "сосед ни разу не успел вмешаться");
}

/// Жест вернули на место и отпустили, а пока ответ шёл, повели дальше. Пустое подтверждение новой пробы не выбрасывает.
#[test]
fn an_empty_commit_keeps_a_newer_preview() {
    let mut cuts = 0;
    for entry in 1..8 {
        let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
        let ann = desk.editor("ann");
        let clips = clips(&desk.document());
        let was = ann.opacity(&clips[0]);
        ann.begin(1).unwrap();
        ann.show(1, 1, vec![fade(&clips[0], 1.0)]).unwrap();
        ann.show(1, 2, vec![fade(&clips[0], was)]).unwrap();
        let (hand, clip) = (ann.clone(), clips[0].clone());
        cut.before_entry(entry, move || {
            hand.show(1, 3, vec![fade(&clip, 33.0)]).unwrap();
        });
        let late = ann.commit(1, 2, "nothing");
        if !cut.has_happened() {
            break;
        }
        cuts += 1;
        let (_, reason) = code(late);
        assert_eq!(reason, reasons::GESTURE_OTHER_NUMBER, "вход {entry}");
        ann.commit(1, 3, "real").unwrap();
        assert_eq!(ann.opacity(&clips[0]), 33.0);
    }
    assert!(cuts > 0, "сосед ни разу не успел вмешаться");
}

fn add_marker(at: i64) -> impl Fn(&mut Batch) -> Result<(), CommandError> {
    move |batch| {
        let at = Time::from_ticks(at);
        batch.take(EditorCommand::AddMarker { at }).map(drop)
    }
}

const SECOND: i64 = 705_600_000;

/// Окон у человека несколько, а имя автора на всех одно. Escape, отпущенная мышь и новый кадр в одном окне жеста другого не
/// касаются, а команда из него — обычная правка рядом.
#[test]
fn a_gesture_belongs_to_the_window_that_began_it() {
    let desk = Desk::new();
    let (first, session) = (desk.window, &desk.session);
    let second = arrival("Second", Standing::Owner);
    let second = session.connect(second).unwrap().link;
    for turn in 1..=4 {
        let markers = desk.document().markers().len();
        session.begin_gesture(first, Spot::MAIN).unwrap();
        session.preview(first, add_marker(turn * SECOND)).unwrap();
        let closed = GestureOutcome::AlreadyClosed;
        assert_eq!(session.cancel_gesture(second).unwrap(), closed);
        assert_eq!(session.commit_gesture(second).unwrap(), closed);
        let foreign = session.preview(second, add_marker(turn * SECOND + SECOND / 2));
        let no_gesture =
            |refused: &Refused| matches!(refused, Refused::ByDocument(CommandError::NoGesture));
        assert!(foreign.is_err_and(|refused| no_gesture(&refused)));
        let at = Time::from_ticks(turn * SECOND + SECOND / 4);
        let command = EditorCommand::AddMarker { at };
        session.apply(second, Spot::MAIN, command).unwrap();
        assert_eq!(desk.document().markers().len(), markers + 1);

        assert!(session.view(second).unwrap().gesture.is_none());
        let own = session.view(first).unwrap();
        assert!(own.gesture.is_some());
        assert_eq!(own.shown.markers().len(), markers + 2);
        let done = session.commit_gesture(first).unwrap();
        assert!(matches!(done, GestureOutcome::Committed(_)), "{done:?}");
        assert_eq!(desk.document().markers().len(), markers + 2);
    }
}

/// Проба пересчитана. Саму её видит только хозяин жеста: владельцу уходит отказ без неё, а в списке отказов её нет ни у кого.
#[test]
fn a_recounted_preview_is_shown_to_its_owner_only() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let owner = desk.owner();
    owner.listen(&[Topic::Clients]);
    ann.listen(&[Topic::Clients]);
    let clips = clips(&desk.document());
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0), mark(0.4)])
        .unwrap();
    bob.send("turn", vec![turn(&clips[0], 30.0)]).unwrap();
    let refusal = ann.commit(1, 1, "blind").unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_RECOUNTED));
    let preview = &refusal.details["preview"];
    assert_eq!(preview["touched"].as_array().unwrap().len(), 2);
    // Повтор — тоже его.
    let again = ann.commit(1, 1, "blind").unwrap_err();
    assert_eq!(again.details["preview"], *preview);

    let mut told = 0;
    for listener in [&owner, &ann] {
        for body in listener.news() {
            if let EventBody::Refused { refusal } = body {
                assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_RECOUNTED));
                assert!(!refusal.details.contains_key("preview"), "{refusal:?}");
                told += 1;
            }
        }
    }
    assert_eq!(told, 2, "об отказе услышали оба, по разу");
    let situation = owner.situation();
    let of_ann = situation.participants.iter().find(|one| one.id == ann.id());
    let noted = &of_ann.unwrap().refusals;
    assert_eq!(noted.len(), 1);
    assert!(!noted[0].refusal.details.contains_key("preview"));
}

/// Рядом с человеком, который правит без остановки, жест всё равно подтверждается с первого раза: под рукой то же самое.
#[test]
fn a_neighbour_does_not_make_the_hand_ask_again() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    for round in 0..5_u64 {
        let value = 10.0 + round as f64;
        ann.begin(round).unwrap();
        ann.show(round, 1, vec![fade(&clips[0], value)]).unwrap();
        let of_bob = vec![fade(&clips[1], value), mark(0.1 * value)];
        bob.send(&format!("bob-{round}"), of_bob).unwrap();
        ann.commit(round, 1, &format!("ann-{round}")).unwrap();
        assert_eq!(ann.opacity(&clips[0]), value);
        assert_eq!(ann.opacity(&clips[1]), value);
    }
}

/// То, что жест правил, убрали. Хозяин узнаёт об этом сразу и сам: жеста у него больше нет, новый начать можно, а на просьбы о
/// старом отвечают причиной.
#[test]
fn the_owner_of_a_lost_gesture_is_told_at_once() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    ann.listen(&[Topic::Document]);
    bob.listen(&common::EVERY_TOPIC);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    bob.send("delete", delete(&clips[0])).unwrap();

    let news = ann.news();
    let lost = news.iter().find_map(|body| match body {
        EventBody::GestureLost {
            to,
            gesture,
            refusal,
        } => Some((*to, *gesture, refusal)),
        _ => None,
    });
    let (to, gesture, refusal) = lost.expect("хозяину сказали");
    assert_eq!((to, gesture), (ann.id(), GestureId(1)));
    assert_eq!(refusal.code, RefusalCode::Conflict);
    assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_LOST));
    let foreign = bob.news();
    let is_private = |body: &EventBody| matches!(body, EventBody::GestureLost { .. });
    assert!(
        !foreign.iter().any(is_private),
        "чужие жесты никого не касаются"
    );

    assert_eq!(ann.situation().gesture, None);
    let page = ann.read_as("clip.list", json!({}), DocumentState::WithMyPreview, None);
    assert_eq!(page.unwrap().preview, None);
    let lost = reasons::GESTURE_LOST.to_owned();
    let show = ann.show(1, 2, vec![fade(&clips[0], 41.0)]);
    assert_eq!(code(show).1, lost);
    assert_eq!(code(ann.commit(1, 1, "commit")).1, lost);
    ann.begin(2).unwrap();
    ann.show(2, 1, vec![fade(&clips[1], 41.0)]).unwrap();
    ann.commit(2, 1, "again").unwrap();
    // О старом жесте после нового больше не помнят.
    assert_eq!(code(ann.show(1, 3, vec![])).1, reasons::GESTURE_OVER);
}

/// Чтение говорит, чья проба в нём учтена.
#[test]
fn a_reading_names_the_preview_it_shows() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    let read = |client: &Client, state| {
        let page = client.read_as("clip.list", json!({}), state, None);
        page.unwrap().preview
    };
    ann.begin(7).unwrap();
    ann.show(7, 3, vec![fade(&clips[0], 40.0)]).unwrap();
    let own = OpenGesture {
        gesture: GestureId(7),
        number: 3,
    };
    assert_eq!(read(&ann, DocumentState::WithMyPreview), Some(own));
    assert_eq!(read(&ann, DocumentState::Confirmed), None);
    assert_eq!(read(&bob, DocumentState::WithMyPreview), None);
}

/// Клиент нажал, глядя на прежний проект. В новом под рукой оказалось бы не то.
#[test]
fn a_gesture_does_not_begin_in_a_project_never_seen() {
    let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
    let ann = desk.editor("ann");
    let seen = ann.revision();
    desk.host.open(opened(film())).unwrap();
    let replaced = reasons::PROJECT_REPLACED.to_owned();
    assert_eq!(code(ann.begin_from(1, seen)).1, replaced);
    // Проект сменили уже после того, как место в прежнем нашлось.
    let (host, seen) = (desk.host.clone(), ann.revision());
    cut.before_entry(2, move || {
        host.open(opened(film())).unwrap();
    });
    assert_eq!(code(ann.begin_from(1, seen)).1, replaced);
    assert!(cut.has_happened());
    let ahead = Revision(ann.revision().0 + 1);
    assert_eq!(code(ann.begin_from(1, ahead)).1, reasons::REVISION_UNKNOWN);
    assert_eq!(ann.situation().gesture, None);
    ann.begin(1).unwrap();
}

/// Предел команд один и для правки, и для пробы: её повторяют при каждом пересчёте.
#[test]
fn a_preview_is_no_larger_than_an_edit() {
    let desk = Desk::new();
    let mut few = session_limits();
    few.commands_in_edit = 3;
    desk.host.set_limits(settings().hub, few);
    let ann = desk.editor("ann");
    let marks = |count: u32| -> Vec<Command> {
        let marks = 0..count;
        marks.map(|at| mark(0.1 * f64::from(at + 1))).collect()
    };
    ann.begin(1).unwrap();
    let refusal = ann.show(1, 1, marks(4)).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::OutOfRange);
    assert_eq!(refusal.reason.as_deref(), Some(reasons::TOO_MANY_COMMANDS));
    assert_eq!(refusal.details["most"], json!(3));
    ann.show(1, 1, marks(3)).unwrap();
}
