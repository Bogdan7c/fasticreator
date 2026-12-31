//! Права на ветки: свою правят по одному праву, чужую и главную — по другому, принимают по третьему. Обойти это нельзя ни
//! просьбой, ни событием, ни чтением, ни кадром, ни повтором.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, object, only, package_in},
    code,
    desk::{self, Client, Desk, MAIN, clips, command, fade, film, mark, settings, turn},
    grant,
    program::Frames,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::Arc;

fn desk() -> (Desk, Vec<String>) {
    let desk = Desk::on(film(), settings(), |ports| Ports {
        resources: Arc::new(Frames::default()),
        ..ports
    });
    let clips = clips(&desk.document());
    (desk, clips)
}

/// Право только на эти ветки.
fn within(right: Right, variants: &[VariantId]) -> Grant {
    Grant {
        scope: Scope {
            variants: variants.to_vec(),
            ..Scope::default()
        },
        ..allow(right)
    }
}

fn write(title: &str, text: &str) -> Command {
    command("title.write", json!({ "clip": title, "text": text }))
}

fn missing<T: std::fmt::Debug>(answer: Result<T, Refusal>) -> Option<Right> {
    let refusal = answer.unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden, "{refusal:?}");
    refusal.missing_right
}

fn frame(client: &Client, variant: VariantId) -> Result<Lease, Refusal> {
    let answer = client.ask(Request::Acquire {
        resource: "frame".to_owned(),
        input: json!({ "bytes": 16, "keep_for": 1_000_000 }),
        place: Place::root(variant),
    });
    match answer {
        ServerMessage::Lease { lease, .. } => Ok(lease),
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали кадра: {other:?}"),
    }
}

/// Помощник с правом на свою ветку: в ней он дома, а дальше неё не выходит никаким путём.
#[test]
fn a_helper_is_at_home_only_in_its_own_branch() {
    let (desk, clips) = desk();
    let window = desk.owner();
    let rights = || vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
    let helper = desk.join("helper", rights());
    let other = desk.join("other", rights());
    let own = helper.branch("own");
    let foreign = other.branch("foreign");
    helper
        .send_in(own, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    helper.undo_in(own, "undo").unwrap();
    helper.redo_in(own, "redo").unwrap();
    // Второе подключение того же коннектора — тот же хозяин, а вернувшийся после обрыва — и подавно.
    let again = desk.come("helper").comes_back("helper");
    again
        .send_in(own, "turn", vec![turn(&clips[0], 5.0)])
        .unwrap();

    for (at, variant) in [MAIN, foreign].into_iter().enumerate() {
        let name = |what: &str| format!("{what} {at}");
        let commands = vec![fade(&clips[0], 1.0)];
        let edit = helper.send_in(variant, &name("edit"), commands.clone());
        assert_eq!(missing(edit), Some(Right::EditDirectly));
        let trial = Edit {
            mode: EditMode::DryRun,
            ..package_in(
                variant,
                &name("trial"),
                helper.revision_of(variant),
                commands,
            )
        };
        assert_eq!(missing(helper.edit(trial)), Some(Right::EditDirectly));
        let undo = helper.undo_in(variant, &name("undo"));
        assert_eq!(missing(undo), Some(Right::EditDirectly));
        let begin = helper.gesture(GestureStep::Begin {
            gesture: GestureId(1),
            expected: helper.revision_of(variant),
            place: Place::root(variant),
        });
        assert_eq!(missing(begin), Some(Right::EditDirectly));
    }
    let at = helper.revision_of(foreign);
    let input = json!({ "variant": foreign, "name": "Mine now", "at": at });
    let rename = helper.act("rename", "variant.rename", input);
    assert_eq!(missing(rename), Some(Right::EditDirectly));
    let accept = helper.accept("accept", &everything_of(own));
    assert_eq!(missing(accept), Some(Right::Merge));
    // Свежее в свою ветку он берёт сам: это правка своего.
    window.send("mine", vec![fade(&clips[1], 70.0)]).unwrap();
    let fresh = AcceptWork {
        into: Some(own),
        ..everything_of(MAIN)
    };
    helper.accept("fresh", &fresh).unwrap();
    assert_eq!(helper.opacity_in(own, &clips[1]), 70.0);
    let theirs = AcceptWork {
        into: Some(foreign),
        ..everything_of(MAIN)
    };
    let refused = helper.accept("not mine", &theirs);
    assert_eq!(missing(refused), Some(Right::Merge));
    assert_eq!(window.revision_of(MAIN), helper.revision_of(MAIN));
}

/// Право править всё годится и для своей ветки. А убрать чужую не даёт и оно: вернуть её было бы нечем.
#[test]
fn direct_rights_cover_the_own_branch_but_never_remove_a_foreign_one() {
    let (desk, clips) = desk();
    let direct = vec![allow(Right::ReadProject), allow(Right::EditDirectly)];
    let editor = desk.join("editor", direct);
    let own = editor.branch("own");
    editor
        .send_in(own, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let foreign = desk.owner().branch("human");
    editor
        .send_in(foreign, "help", vec![fade(&clips[0], 30.0)])
        .unwrap();
    let refused = code(editor.drop_branch("drop", foreign));
    assert_eq!(
        refused,
        (
            RefusalCode::Forbidden,
            reasons::VARIANT_NOT_YOURS.to_owned()
        )
    );
    editor.drop_branch("drop own", own).unwrap();
    assert_eq!(desk.owner().list().len(), 2);
}

/// Кому открыта одна главная, тот не узнаёт о ветке ничего: ни из списка, ни из новостей, ни по виду отказа.
#[test]
fn a_hidden_branch_leaves_no_trace() {
    let (desk, clips) = desk();
    let ann = desk.editor("ann");
    let rights = [Right::ReadProject, Right::ReadContent, Right::ReadFrames];
    let rights = rights.map(|right| within(right, &[MAIN]));
    let outsider = desk.join("outsider", rights.to_vec());
    outsider.listen(&common::EVERY_TOPIC);
    outsider.news();
    let made = ann.branch("secret plan");
    let done = ann
        .send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    ann.undo_in(made, "undo").unwrap();
    ann.redo_in(made, "redo").unwrap();
    let last = ann.past(made)[0].revision;
    assert!(last > done.revision);
    desk.owner()
        .revert("revert", (made, last), Reach::ThisEdit)
        .unwrap();
    assert_eq!(outsider.news(), []);
    assert_eq!(outsider.list().len(), 1);
    assert_eq!(outsider.past(MAIN), []);

    let hidden = [made, VariantId(77)].map(|variant| {
        let with = json!({ "with": variant });
        let refusals = [
            outsider
                .read_in(variant, "project.get", json!({}))
                .unwrap_err(),
            outsider
                .read_in(variant, "variant.compare", Value::Null)
                .unwrap_err(),
            outsider.read_in(MAIN, "variant.compare", with).unwrap_err(),
            outsider
                .read_in(variant, "history.list", Value::Null)
                .unwrap_err(),
            outsider
                .choose(&format!("choose {variant}"), variant)
                .unwrap_err(),
            frame(&outsider, variant).unwrap_err(),
            outsider
                .edit(package_in(variant, "sneak", Revision(1), vec![mark(1.0)]))
                .unwrap_err(),
        ];
        refusals.map(|refusal| (refusal.code, refusal.reason, refusal.missing_right))
    });
    // Есть такая ветка или нет — ответ один и тот же.
    assert_eq!(hidden[0], hidden[1]);
    assert!(hidden[0].iter().all(|own| own.0 == RefusalCode::Forbidden));
    // Принятое в главную он видит, а откуда оно взялось — нет.
    ann.send_in(made, "again", vec![turn(&clips[0], 5.0)])
        .unwrap();
    ann.accept("accept", &everything_of(made)).unwrap();
    let news = outsider.news();
    let news = news
        .iter()
        .filter(|body| !matches!(body, EventBody::Refused { .. }));
    let news: Vec<_> = news.collect();
    let EventBody::Edited {
        variant,
        from_variant,
        ..
    } = news[0]
    else {
        panic!("{news:?}");
    };
    assert_eq!((*variant, *from_variant), (MAIN, None));
    assert_eq!(outsider.past(MAIN)[0].from_variant, None);
    assert_eq!(ann.past(MAIN)[0].from_variant, Some(made));
    assert!(
        !news
            .iter()
            .any(|body| matches!(body, EventBody::VariantsChanged { .. }))
    );
}

/// Тексты и названия закрыты: сравнение говорит, что поменялось, но не что написано. И перенести закрытое туда, где видно,
/// нельзя.
#[test]
fn closed_content_does_not_leak_through_branches() {
    let (desk, clips) = desk();
    let window = desk.owner();
    let secret = window.branch("Secret name");
    window
        .send_in(secret, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let mut rights = vec![
        allow(Right::ReadProject),
        allow(Right::Merge),
        within(Right::ReadContent, &[MAIN]),
    ];
    let half = desk.join("half", rights.clone());
    assert_eq!(half.list()[1].name, None);
    let found = &half.compare(secret)[0];
    assert_eq!(found.title, None);
    let past = &half.past(secret)[0];
    assert_eq!(past.label, None);
    let refused = half.accept("take", &everything_of(secret));
    assert_eq!(missing(refused), Some(Right::ReadContent));
    rights[2] = allow(Right::ReadContent);
    desk.host
        .set_rights(&common::connector("half"), common::rights(rights));
    assert_eq!(half.list()[1].name.as_deref(), Some("Secret name"));
    half.accept("take", &everything_of(secret)).unwrap();
}

/// Своя ветка от закрытой — тоже дорога к закрытому: заводят её с теми же правами на чтение, с какими её потом прочтут.
#[test]
fn a_child_branch_does_not_open_what_its_parent_hides() {
    let (desk, _) = desk();
    let title = desk::title(&desk);
    let window = desk.owner();
    let secret = window.branch("Secret name");
    window
        .send_in(secret, "name", vec![write(&title, "Hidden words")])
        .unwrap();
    let reading = [Right::ReadContent, Right::ReadFrames, Right::ReadSound];
    for closed in reading {
        let mut rights = vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
        let denied = Grant {
            decision: Decision::Deny,
            ..within(closed, &[secret])
        };
        rights.push(denied);
        rights.extend(reading.map(allow));
        let guest = desk.join(&format!("guest {closed:?}"), rights);
        let input = json!({ "name": "copy", "parent": secret });
        let refused = guest.make_as("copy", input);
        assert_eq!(missing(refused), Some(closed), "{closed:?}");
        assert_eq!(guest.list().len(), 2);
        guest.branch("own");
        guest.drop_branch("drop", guest.list()[2].id).unwrap();
    }
    // Кому содержимое закрыто везде, тот и в своей ветке его не увидит: ветку ему завести можно.
    let rights = vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
    let blind = desk.join("blind", rights);
    let input = json!({ "name": "copy", "parent": secret });
    let own = blind.make_as("copy", input).unwrap().id;
    let clip = blind.read_in(own, "object.get", json!({ "object": title }));
    assert!(!clip.unwrap().items.to_string().contains("Hidden words"));
}

/// Принимают вместе с правом читать: кадр закрытой ветки не увидеть и через ту, где кадры открыты.
#[test]
fn frames_closed_in_one_branch_stay_closed_after_acceptance() {
    let (desk, clips) = desk();
    let secret = desk.owner().branch("Secret name");
    desk.owner()
        .send_in(secret, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let rights = vec![
        allow(Right::ReadProject),
        allow(Right::ReadContent),
        allow(Right::Merge),
        within(Right::ReadFrames, &[MAIN]),
    ];
    let guest = desk.join("guest", rights);
    let refused = guest.accept("take", &everything_of(secret));
    assert_eq!(missing(refused), Some(Right::ReadFrames));
}

/// Спор двух веток показывает содержимое обеих. Закрыли любую — ни повтор просьбы, ни событие, ни список отказов его больше не
/// покажут.
#[test]
fn a_dispute_of_two_branches_is_closed_with_either_of_them() {
    let (desk, _) = desk();
    let window = desk.owner();
    let title = desk::title(&desk);
    let say = |text: &str| vec![write(&title, text)];
    let open = |right| allow(right);
    let secret = window.branch("Secret name");
    window
        .send_in(secret, "theirs", say("Hidden words"))
        .unwrap();
    window.send("ours", say("Main words")).unwrap();
    for closed in [secret, MAIN] {
        let name = format!("guest {closed}");
        let rights = vec![
            open(Right::ReadProject),
            open(Right::ReadContent),
            open(Right::Merge),
        ];
        let guest = desk.join(&name, rights);
        guest.listen(&common::EVERY_TOPIC);
        let work = everything_of(secret);
        let refused = guest.accept("take", &work).unwrap_err();
        assert_eq!(refused.code, RefusalCode::Conflict);
        let shown = |refusal: &Refusal| {
            let text = serde_json::to_string(refusal).unwrap();
            ["Hidden words", "Main words"].map(|words| text.contains(words))
        };
        assert_eq!(shown(&refused), [true, true]);
        let denied = Grant {
            decision: Decision::Deny,
            ..within(Right::ReadContent, &[closed])
        };
        let rights = vec![
            open(Right::ReadProject),
            denied,
            open(Right::ReadContent),
            open(Right::Merge),
        ];
        desk.host
            .set_rights(&common::connector(&name), common::rights(rights));
        for refusal in guest.situation().refusals {
            assert_eq!(shown(&refusal.refusal), [false, false], "{closed}: список");
        }
        for body in guest.news() {
            if let EventBody::Refused { refusal, .. } = body {
                assert_eq!(shown(&refusal), [false, false], "{closed}: событие");
            }
        }
        if let Err(repeated) = guest.accept("take", &work) {
            assert_eq!(shown(&repeated), [false, false], "{closed}: повтор");
        } else {
            panic!("повтор отказа — отказ");
        }
    }
}

/// Свежее в свою ветку берут сами, а работу из ветки, которая выросла из неё, — по праву принимать.
#[test]
fn work_of_a_grandchild_is_accepted_only_with_the_right_to_merge() {
    let (desk, clips) = desk();
    let rights = || vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
    let helper = desk.join("helper", rights());
    let other = desk.join("other", rights());
    let own = helper.branch("own");
    let input = json!({ "name": "grandchild", "parent": own });
    let grown = other.make_as("grow", input).unwrap().id;
    other
        .send_in(grown, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let refused = helper.accept("take", &everything_of(grown));
    assert_eq!(missing(refused), Some(Right::Merge));
    // И своё из своей: решают о принятии не тому, кто сделал.
    let input = json!({ "name": "own grandchild", "parent": own });
    let mine = helper.make_as("grow own", input).unwrap().id;
    helper
        .send_in(mine, "turn", vec![turn(&clips[0], 5.0)])
        .unwrap();
    let refused = helper.accept("take own", &everything_of(mine));
    assert_eq!(missing(refused), Some(Right::Merge));
}

/// Ветку видно, а ту, откуда она выросла, и ту, что выросла из неё, — нет. Их номеров не называет ни список, ни отказ.
#[test]
fn neither_the_list_nor_a_refusal_names_a_closed_branch() {
    let (desk, _) = desk();
    let window = desk.owner();
    let secret = window.branch("Secret name");
    let input = json!({ "name": "seen", "parent": secret });
    let seen = window.make_as("seen", input).unwrap().id;
    let input = json!({ "name": "deep", "parent": seen });
    let deep = window.make_as("deep", input).unwrap().id;
    let rights = vec![
        within(Right::ReadProject, &[MAIN, seen]),
        allow(Right::EditDirectly),
        allow(Right::EditOwnVariant),
    ];
    let guest = desk.join("guest", rights);
    let list = guest.list();
    let told: Vec<_> = list.iter().map(|own| (own.id, own.parent)).collect();
    assert_eq!(told, [(MAIN, None), (seen, None)]);
    let mine = json!({ "name": "mine", "parent": seen });
    // Своей ветки гость в списке не видит: версию ему называет ответ на «завести».
    let mine = guest.make_as("mine", mine).unwrap();
    let (mine, seen_mine) = (mine.id, mine.revision);
    let below = json!({ "name": "below", "parent": mine });
    let below = window.make_as("below", below).unwrap().id;
    let refusal = guest.drop_branch_at("drop", mine, seen_mine).unwrap_err();
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::VARIANT_HAS_CHILDREN)
    );
    assert_eq!(refusal.details.get("variant"), None, "{refusal:?}");
    // Владелец видит всё.
    let refusal = window.drop_branch("drop", mine).unwrap_err();
    assert_eq!(refusal.details["variant"], json!(below));
    assert!(window.list().iter().any(|own| own.parent == Some(seen)));
    let _ = deep;
}

/// Отказ назвал выросшую ветку, пока её было видно. Закрыли её — и в повторе той же просьбы, в списке отказов и в событии,
/// которое ещё не прочли, номера больше нет.
#[test]
fn a_kept_refusal_forgets_the_branch_that_was_closed() {
    let (desk, _) = desk();
    let window = desk.owner();
    let rights = |seen: &[VariantId]| {
        vec![
            within(Right::ReadProject, seen),
            allow(Right::EditOwnVariant),
        ]
    };
    let guest = desk.join("guest", rights(&[MAIN, VariantId(2), VariantId(3)]));
    guest.listen(&common::EVERY_TOPIC);
    let made = guest.make("mine", "mine").unwrap();
    let (mine, seen_mine) = (made.id, made.revision);
    let below = json!({ "name": "below", "parent": mine });
    let below = window.make_as("below", below).unwrap().id;
    assert_eq!((mine, below), (VariantId(2), VariantId(3)));
    let refusal = guest.drop_branch_at("drop", mine, seen_mine).unwrap_err();
    assert_eq!(refusal.details["variant"], json!(below));
    desk.host.set_rights(
        &common::connector("guest"),
        common::rights(rights(&[MAIN, mine])),
    );
    let again = guest.drop_branch_at("drop", mine, seen_mine);
    let mut told = vec![again.unwrap_err()];
    let listed = guest.situation().refusals.into_iter();
    told.extend(listed.map(|own| (*own.refusal).clone()));
    told.extend(guest.news().into_iter().filter_map(|body| match body {
        EventBody::Refused { refusal, .. } => Some((*refusal).clone()),
        _ => None,
    }));
    assert_eq!(told.len(), 3);
    for refusal in told {
        let reason = refusal.reason.as_deref();
        assert_eq!(reason, Some(reasons::VARIANT_HAS_CHILDREN));
        assert_eq!(refusal.details.get("variant"), None, "{refusal:?}");
    }
}

/// Владелец велел спрашивать. Согласие «один раз» тратит само принятие, а не просьба, которая всё равно не прошла бы.
#[test]
fn one_consent_is_one_acceptance() {
    let (desk, clips) = desk();
    let rights = vec![
        allow(Right::ReadProject),
        allow(Right::EditOwnVariant),
        grant(Right::Merge, Decision::Ask),
    ];
    let helper = desk.join("helper", rights);
    let own = helper.branch("own");
    helper
        .send_in(own, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let work = everything_of(own);
    let asked = helper.accept("accept", &work).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    let question = desk.session.questions(desk.window).unwrap()[0].clone();
    assert_eq!(
        (question.right, question.variant),
        (Right::Merge, Some(MAIN))
    );
    desk.session
        .answer(desk.window, question.id, Answer::Once)
        .unwrap();
    // Отказ из-за самой просьбы согласия не съел.
    let nothing = only(own, vec![object(&clips[1])]);
    let trial = AcceptWork {
        mode: EditMode::DryRun,
        ..nothing
    };
    // Другой отбор — другое дело: согласие ему не достаётся, и само оно от этого не тратится.
    assert_eq!(code(helper.accept("trial", &trial)).1, reasons::OWNER_ASKED);
    let tried = AcceptWork {
        mode: EditMode::DryRun,
        ..everything_of(own)
    };
    helper.accept("tried", &tried).unwrap();
    helper.accept("accept", &work).unwrap();
    assert_eq!(helper.opacity(&clips[0]), 40.0);
    helper
        .send_in(own, "more", vec![turn(&clips[0], 5.0)])
        .unwrap();
    let again = helper.accept("once more", &work).unwrap_err();
    assert_eq!(again.code, RefusalCode::NeedsConfirmation);
}

/// Право отобрали, пока работу готовили, или уже после: ни нового, ни прежнего ответа без него нет.
#[test]
fn a_withdrawn_right_stops_the_acceptance_and_its_repeat() {
    let (desk, clips) = desk();
    let rights = |merge| {
        let mut all = vec![allow(Right::ReadProject), allow(Right::EditOwnVariant)];
        all.extend(merge);
        all
    };
    let helper = desk.join("helper", rights(Some(allow(Right::Merge))));
    let own = helper.branch("own");
    helper
        .send_in(own, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let was = desk.owner().revision_of(MAIN);
    let refused = std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), helper.clone());
        let running = threads.spawn(move || {
            let work = client.looked(everything_of(own));
            clock.stop_me_before_entry(3);
            client.accept("accept", &work)
        });
        let stopped = desk.clock.wait_until_stopped();
        desk.host
            .set_rights(&common::connector("helper"), common::rights(rights(None)));
        drop(stopped);
        running.join().unwrap()
    });
    assert_eq!(missing(refused), Some(Right::Merge));
    assert_eq!(desk.owner().revision_of(MAIN), was);
    let back = rights(Some(allow(Right::Merge)));
    desk.host
        .set_rights(&common::connector("helper"), common::rights(back));
    helper.accept("accept", &everything_of(own)).unwrap();
    desk.host
        .set_rights(&common::connector("helper"), common::rights(rights(None)));
    let repeat = helper.accept("accept", &everything_of(own));
    assert_eq!(missing(repeat), Some(Right::Merge));
}

/// Кадр ветки держится на праве на неё: отобрали — аренда кончилась, а кадр главной остался.
#[test]
fn a_frame_of_a_branch_needs_the_right_to_it() {
    let (desk, _) = desk();
    let made = desk.owner().branch("own");
    let both = [allow(Right::ReadProject), allow(Right::ReadFrames)];
    let viewer = desk.join("viewer", both.to_vec());
    let (branch, main) = (frame(&viewer, made).unwrap(), frame(&viewer, MAIN).unwrap());
    assert_eq!((branch.variant, main.variant), (made, MAIN));
    let narrow = [
        allow(Right::ReadProject),
        within(Right::ReadFrames, &[MAIN]),
    ];
    desk.host.set_rights(
        &common::connector("viewer"),
        common::rights(narrow.to_vec()),
    );
    assert!(desk.session.resource(viewer.link, branch.id).is_err());
    assert!(desk.session.resource(viewer.link, main.id).is_ok());
    assert!(frame(&viewer, made).is_err());
}
