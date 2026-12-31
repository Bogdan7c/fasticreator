//! Вход для своего кода: окно и помощники правят своими типами, а права, события, отмена и повторы у них те же.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::everything_of,
    desk::{Client, Desk, clips, everything, fade, film, mark, turn},
};
use document::{
    editor::{CommandError, EditorCommand, EditorController, GestureOutcome, HistoryOutcome},
    model::{
        clip_style::StyleEdit,
        ids::ClipId,
        keyframe::StyleParameter,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{Place as Address, Project},
        time::Time,
    },
};
use kernel::*;
use protocol::*;

const HERE: Address = Address::MAIN;

fn faded(clip: ClipId, opacity: f64) -> EditorCommand {
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, opacity)];
    EditorCommand::EditClipStyle { clip, edits }
}

fn marker(seconds: f64) -> EditorCommand {
    EditorCommand::AddMarker {
        at: Time::try_from_secs_f64(seconds).unwrap(),
    }
}

fn first_clip(project: &Project) -> ClipId {
    project.tracks()[0].clips()[0].id()
}

/// Чья работа в ветке ещё не принята. Не узнай начало ветки об отмене, своя работа выглядела бы здесь удалённой в главной.
fn sides(client: &Client, made: VariantId) -> Vec<Side> {
    let found = client.compare(made).into_iter();
    found.map(|one| one.side).collect()
}

/// Один и тот же труд человека: прежним путём, прямо в редакторе документа, и через сессию. Документы, итоги, отмены и то, что
/// видно под рукой, одинаковы шаг за шагом.
#[test]
fn the_window_gets_exactly_what_it_had() {
    let desk = Desk::new();
    let (session, window) = (&desk.session, desk.window);
    // Свой такой же проект: копии одного делят и счёт номеров.
    let mut direct = EditorController::new(film());
    let clip = first_clip(&desk.document());
    let same = |direct: &EditorController, told: &str| {
        let view = session.view(window).unwrap();
        assert_eq!(&view.confirmed, direct.confirmed_document(), "{told}");
        assert_eq!(&view.shown, direct.document(), "{told}");
        assert_eq!(&view.base, direct.document_before_preview(), "{told}");
        let steps = (direct.can_undo(), direct.can_redo());
        assert_eq!((view.can_undo, view.can_redo), steps, "{told}");
        assert_eq!(view.gesture.is_some(), direct.gesture_active(), "{told}");
    };
    for (step, opacity) in [80.0, 60.0, 40.0].into_iter().enumerate() {
        let own = session.apply(window, HERE, faded(clip, opacity)).unwrap();
        let other = direct.apply(HERE, faded(clip, opacity)).unwrap();
        assert_eq!(own.change(), other.change());
        assert_eq!(own.touched(), other.touched());
        same(&direct, &format!("правка {step}"));
    }
    // Жест: пробы, команда посреди движения, правка мимо руки и конец.
    session.begin_gesture(window, HERE).unwrap();
    direct.begin_gesture(HERE).unwrap();
    for opacity in [35.0, 30.0] {
        let own = session.preview(window, |batch| batch.take(faded(clip, opacity)).map(drop));
        let other = direct.preview(HERE, faded(clip, opacity)).unwrap();
        assert_eq!(own.unwrap().outcome.touched(), other.touched());
        same(&direct, "проба");
    }
    session.apply(window, HERE, marker(0.5)).unwrap();
    direct.apply(HERE, marker(0.5)).unwrap();
    same(&direct, "команда вошла в жест");
    let beside = |batch: &mut document::editor::Batch| batch.take(marker(1.5)).map(drop);
    session.run(window, &Package::at(HERE), beside).unwrap();
    direct.apply_beside_gesture(HERE, marker(1.5)).unwrap();
    same(&direct, "правка мимо руки");
    let committed = session.commit_gesture(window).unwrap();
    assert!(matches!(committed, GestureOutcome::Committed(_)));
    direct.commit_gesture();
    same(&direct, "отпустили");
    session.begin_gesture(window, HERE).unwrap();
    direct.begin_gesture(HERE).unwrap();
    session.preview_nothing(window).unwrap();
    direct.preview_nothing();
    assert_eq!(
        session.cancel_gesture(window).unwrap(),
        direct.cancel_gesture()
    );
    assert_eq!(
        session.cancel_gesture(window).unwrap(),
        GestureOutcome::AlreadyClosed
    );
    // Файл разобрался позже: его правку дописывают к той, что его принесла.
    let since = session.apply(window, HERE, marker(2.5)).unwrap().revision();
    direct.apply(HERE, marker(2.5)).unwrap();
    let since_direct = direct.revision();
    let late = |batch: &mut document::editor::Batch| batch.take(marker(3.5)).map(drop);
    session
        .run(window, &Package::at(HERE).completing(since), late)
        .unwrap();
    direct.complete(since_direct, HERE, marker(3.5)).unwrap();
    same(&direct, "дописали");
    loop {
        let (own, other) = (session.undo(window).unwrap(), direct.undo().unwrap());
        assert_eq!(own.is_restored(), other.is_restored());
        same(&direct, "отмена");
        if !own.is_restored() {
            break;
        }
    }
    while session.redo(window).unwrap().is_restored() {
        assert!(direct.redo().unwrap().is_restored());
        same(&direct, "повтор");
    }
}

/// Окно дописывает правку к прошлой, а прошлой приняли работу ветки. Отмен две: первая снимает дописанное, вторая — принятое, и ветка предлагает его снова.
#[test]
fn the_window_does_not_join_an_acceptance() {
    let desk = Desk::new();
    let owner = desk.owner();
    let (session, window) = (&owner.session, owner.link);
    let made = owner.branch("beside");
    owner.send_in(made, "work", vec![mark(1.0)]).unwrap();
    let offered = sides(&owner, made);
    assert_eq!(offered, [Side::Theirs]);
    owner.accept("one", &everything_of(made)).unwrap();
    let accepted = desk.document();
    let since = session.view(window).unwrap().revision;
    let late = |batch: &mut document::editor::Batch| batch.take(marker(3.5)).map(drop);
    session
        .run(window, &Package::at(HERE).completing(since), late)
        .unwrap();
    session.undo(window).unwrap();
    assert_eq!(desk.document(), accepted);
    session.undo(window).unwrap();
    assert_eq!(sides(&owner, made), offered);
}

/// Отказ команды окно получает тем же словом, что и раньше, а не чужим кодом.
#[test]
fn the_window_keeps_its_own_refusals() {
    let desk = Desk::new();
    let gone = ClipId::from_value(99_999);
    let direct = EditorController::new(desk.document()).apply(HERE, faded(gone, 1.0));
    let own = desk.session.apply(desk.window, HERE, faded(gone, 1.0));
    let Err(Refused::ByDocument(own)) = own else {
        panic!("{own:?}");
    };
    assert_eq!(Some(own), direct.err());
    let no_gesture = desk
        .session
        .preview(desk.window, |batch| batch.take(marker(1.0)).map(drop));
    assert!(matches!(
        no_gesture,
        Err(Refused::ByDocument(CommandError::NoGesture))
    ));
}

/// Правку окна чужие узнают так же, как любую другую: с подписью и списком изменённого. Отменить её они не могут, а в журнале
/// и в отмене у неё есть имя.
#[test]
fn an_edit_of_the_window_is_told_to_guests() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    ann.listen(&[Topic::Document]);
    let clip = first_clip(&desk.document());
    desk.session
        .apply(desk.window, HERE, faded(clip, 40.0))
        .unwrap();
    let heard = ann.hear();
    let EventBody::Edited { label, touched, .. } = &heard.events[0].body else {
        panic!("{heard:?}");
    };
    assert_eq!(label, "clip.set_look");
    assert_eq!(touched[0].object, ObjectId::Clip(clip.value()));
    let name = heard.events[0]
        .operation
        .clone()
        .expect("имя есть и у правки окна");
    desk.session.undo(desk.window).unwrap();
    let news = ann.news();
    let undone = news.iter().find_map(|body| match body {
        EventBody::Undone { undone, .. } => Some(undone),
        _ => None,
    });
    assert_eq!(undone, Some(&name));
}

/// Окно правит по той версии, которую показывало, а клиент успел раньше. Молча его работу не затирают: окно получает спор со
/// снимками. Не назвало версию — правит то, что есть.
#[test]
fn the_window_may_ask_not_to_overwrite() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = first_clip(&desk.document());
    let seen = desk.session.view(desk.window).unwrap().revision;
    let name = format!("clip:{}", clip.value());
    ann.send("ann", vec![fade(&name, 40.0)]).unwrap();
    let own = |package: &Package| {
        desk.session.run(desk.window, package, |batch| {
            batch.take(faded(clip, 70.0)).map(drop)
        })
    };
    let Err(Refused::Conflict(conflict)) = own(&Package::at(HERE).seen_at(seen)) else {
        panic!("ждали спора");
    };
    let opacity = |project: &Project| project.clip(clip).unwrap().style().opacity;
    assert_eq!(opacity(&conflict.current), 40.0);
    assert_eq!(opacity(&conflict.proposed), 70.0);
    own(&Package::at(HERE)).unwrap();
    assert_eq!(ann.opacity(&name), 70.0);
}

/// Чужая работа под рукой окна: жест ложится поверх неё, а не вместо, и человеку не надо отпускать мышь второй раз.
#[test]
fn the_hand_of_the_window_lies_over_foreign_work() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = first_clip(&desk.document());
    let name = format!("clip:{}", clip.value());
    desk.session.begin_gesture(desk.window, HERE).unwrap();
    let drag = |opacity| {
        let done = desk.session.preview(desk.window, |batch| {
            batch.take(faded(clip, opacity)).map(drop)
        });
        done.unwrap()
    };
    drag(50.0);
    ann.send("turn", vec![turn(&name, 30.0)]).unwrap();
    let view = desk.session.view(desk.window).unwrap();
    let style = view.shown.clip(clip).unwrap().style().clone();
    assert_eq!((style.opacity, style.rotation), (50.0, 30.0));
    assert!(matches!(
        desk.session.commit_gesture(desk.window).unwrap(),
        GestureOutcome::Committed(_)
    ));
    assert_eq!(ann.opacity(&name), 50.0);
}

/// Помощник внутри программы правит теми же типами, но прав у него столько, сколько дал владелец: прав требуют сами команды,
/// и обойти их своими типами нельзя.
#[test]
fn a_helper_inside_has_only_its_own_rights() {
    let desk = Desk::new();
    let reader = desk.join(
        "reader",
        vec![allow(Right::ReadProject), allow(Right::ReadContent)],
    );
    assert!(desk.session.view(reader.link).is_ok());
    let clip = first_clip(&desk.document());
    let before = desk.document();
    let Err(Refused::ByKernel(refusal)) = desk.session.apply(reader.link, HERE, faded(clip, 1.0))
    else {
        panic!("права на правку нет");
    };
    assert_eq!(refusal.missing_right, Some(Right::EditDirectly));
    let mut grants = everything();
    grants.retain(|grant| grant.right != Right::ReadFiles);
    let editor = desk.join("editor", grants);
    let second = Time::try_from_secs_f64(1.0).unwrap();
    let file = MediaSourceSpec::new("a.mp4", MediaStreams::only(MediaKind::Video), second);
    let add = EditorCommand::AddMediaSource {
        spec: file.with_path("/a.mp4"),
    };
    let Err(Refused::ByKernel(refusal)) = desk.session.apply(editor.link, HERE, add) else {
        panic!("права на файл нет");
    };
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    let blind = desk.join("blind", vec![allow(Right::ReadProject)]);
    assert!(
        desk.session.view(blind.link).is_err(),
        "в снимке видны тексты"
    );
    assert_eq!(desk.document(), before);
}

/// Помощник назвал операцию, и сеть здесь ни при чём: упал и начал сначала. Второй раз правка не применяется.
#[test]
fn a_named_edit_of_own_code_is_applied_once() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let seen = desk.session.view(ann.link).unwrap().revision;
    let once = |seconds: f64| {
        let key = OnceKey {
            operation: common::operation("mark"),
            fingerprint: Fingerprint::of_typed(&format!("{seconds}")),
            seen,
        };
        let package = Package::at(HERE);
        desk.session.run_once(ann.link, &key, &package, |batch| {
            batch.take(marker(seconds)).map(drop)
        })
    };
    let Ok(Once::Done(outcome, ())) = once(1.0) else {
        panic!("первый раз");
    };
    let Ok(Once::Before(receipt)) = once(1.0) else {
        panic!("повтор");
    };
    assert_eq!(receipt.revision.0, outcome.revision().value());
    assert!(receipt.repeated);
    assert_eq!(receipt.created.len(), 1);
    let Err(Refused::ByKernel(refusal)) = once(2.0) else {
        panic!("под тем же ключом другое");
    };
    assert_eq!(refusal.code, RefusalCode::OperationMismatch);
    assert_eq!(desk.document().markers().len(), 1);
}

/// Код решил править, глядя на прежний проект, а споров искать не просил. В новом его правки всё равно нет.
#[test]
fn a_named_edit_does_not_land_in_the_next_project() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let key = OnceKey {
        operation: common::operation("mark"),
        fingerprint: Fingerprint::of_typed(&"mark"),
        seen: desk.session.view(ann.link).unwrap().revision,
    };
    desk.host
        .open(common::desk::opened(common::desk::film()))
        .unwrap();
    let package = Package::at(HERE);
    let late = desk.session.run_once(ann.link, &key, &package, |batch| {
        batch.take(marker(1.0)).map(drop)
    });
    let Err(Refused::ByKernel(refusal)) = late else {
        panic!("правка легла в чужой проект");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert!(desk.document().markers().is_empty());
}

/// Отмена окна не трогает чужого, как и у всех.
#[test]
fn the_window_disputes_like_everyone() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document())[0].clone();
    desk.session
        .apply(desk.window, HERE, faded(first_clip(&desk.document()), 40.0))
        .unwrap();
    ann.send("mark", vec![mark(0.5)]).unwrap();
    assert!(desk.session.undo(desk.window).unwrap().is_restored());
    assert_eq!(desk.document().markers().len(), 1);
    desk.session.redo(desk.window).unwrap();
    ann.send("fade", vec![fade(&clip, 70.0)]).unwrap();
    let disputed = desk.session.undo(desk.window).unwrap();
    assert!(
        matches!(disputed, HistoryOutcome::Disputed(_)),
        "{disputed:?}"
    );
}
