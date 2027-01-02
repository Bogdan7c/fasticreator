//! Итог работы, который становится правкой: выходит он от имени заказчика, под одним замком с самой работой и только тогда, когда
//! его ещё ждут.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, only, property},
    cut::{Cut, desk_with_cuts},
    desk::{
        Client, Desk, MAIN, capability, clips, everything, fade, film, mark, opened, package,
        settings, turn,
    },
};
use document::{
    editor::{Batch, EditorCommand},
    model::{
        clip_style::StyleEdit,
        ids::{ClipId, MediaId},
        keyframe::StyleParameter,
        knowledge::Knowledge,
        project::{Place as Address, Project},
        time::Time,
    },
};
use kernel::*;
use protocol::*;
use serde_json::{Map, Value, json};
use std::sync::{Arc, OnceLock, atomic::Ordering};

const DIM: &str = "clip.dim";
/// Насколько служба приглушает клип.
const DIMMED: f64 = 40.0;

fn first_clip(project: &Project) -> ClipId {
    project.tracks()[0].clips()[0].id()
}

/// От чего зависит результат: от прозрачности этого клипа, какой её застали. Клипа нет — нет и входа.
fn opacity_of(project: &Project, clip: ClipId) -> InputVersions {
    let clip = project.clip(clip).map(|clip| clip.style().opacity);
    let clip = clip.map(|opacity| ("clip".to_owned(), u64::from(opacity.to_bits())));
    clip.into_iter().collect()
}

/// Вход той же службы, которой важны и ответы других: по ним она и считала.
fn opacity_and_answers(project: &Project, known: &Knowledge, clip: ClipId) -> InputVersions {
    let mut all = opacity_of(project, clip);
    all.insert("answers".to_owned(), known.revision().value());
    all
}

/// Служба, которая приглушает первый клип.
struct Dimmer(OnceLock<WeakHost>);

impl Actions for Dimmer {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::EditDirectly];
        vec![capability(DIM, CapabilityKind::Job, rights)]
    }

    fn variant_of(&self, _: &str, input: &Value) -> Option<VariantId> {
        serde_json::from_value(input["variant"].clone()).ok()
    }

    fn perform(&self, asked: &Asked, _: &str, input: &Value) -> Result<Acted, Refusal> {
        let host = self.0.get().and_then(WeakHost::upgrade).unwrap();
        let frozen = host.frozen(asked.project, asked.variant)?;
        let clip = first_clip(&frozen.document);
        Ok(Acted::Ordered(Box::new(JobOrder {
            input: Some(JobInput {
                variant: frozen.variant,
                revision: frozen.revision,
            }),
            versions: if input["listens"] == json!(true) {
                opacity_and_answers(&frozen.document, &frozen.knowledge, clip)
            } else {
                opacity_of(&frozen.document, clip)
            },
            when_client_leaves: if input["stays"] == json!(true) {
                WhenClientLeaves::Finish
            } else {
                WhenClientLeaves::Stop
            },
            limits: JobLimits {
                silent_ms: input["silent_ms"].as_u64(),
                ..JobLimits::default()
            },
            answer: Map::from_iter([("license".to_owned(), json!("MIT"))]),
            ..JobOrder::new(DIM, Priority::Interactive)
        })))
    }
}

fn desk() -> (Desk, Arc<Cut>) {
    let dimmer = Arc::new(Dimmer(Default::default()));
    let port = dimmer.clone();
    let (desk, cut) = desk_with_cuts(film(), settings(), |own| Ports {
        actions: port,
        ..own
    });
    assert!(dimmer.0.set(desk.host.weak()).is_ok());
    (desk, cut)
}

fn order(client: &Client, key: &str, input: Value) -> JobId {
    let answer = client.act(key, DIM, input).unwrap();
    assert_eq!(
        answer["license"], "MIT",
        "ответ называет то, что надо знать сразу"
    );
    JobId(answer["job"].as_u64().unwrap())
}

fn dimmed(clip: ClipId) -> EditorCommand {
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, DIMMED)];
    EditorCommand::EditClipStyle { clip, edits }
}

/// Сдаёт работу с такими командами.
fn finish_with(
    desk: &Desk,
    run: JobRun,
    while_in_hand: WhileInHand,
    commands: &dyn Fn(&mut Batch) -> Result<(), NotMade>,
) -> Finished {
    let clip = first_clip(&desk.document());
    desk.host.finish_job_editing(
        run,
        &JobEdit {
            last_look: &|| Ok(()),
            kept: KeptInHistory::Step,
            place: Address::MAIN,
            while_in_hand,
            completes: None,
            told: &|_| Map::from_iter([("share".to_owned(), json!(0.4))]),
            inputs: &|document: &Project, _: &Knowledge| opacity_of(document, clip),
            commands,
        },
    )
}

fn finish(desk: &Desk, run: JobRun) -> Finished {
    let clip = first_clip(&desk.document());
    let dim = |batch: &mut Batch| Ok(batch.take(dimmed(clip)).map(drop)?);
    finish_with(desk, run, WhileInHand::Waits, &dim)
}

fn settled(finished: Finished) -> Settled {
    match finished {
        Finished::Settled(settled) => settled,
        Finished::NotNow(run) => panic!("работу велели принести снова: {run:?}"),
    }
}

fn waiting(finished: Finished) -> JobRun {
    match finished {
        Finished::NotNow(run) => *run,
        Finished::Settled(settled) => panic!("работа уже кончилась: {settled:?}"),
    }
}

fn start(desk: &Desk) -> JobRun {
    desk.host.start_next_job(&[DIM]).unwrap()
}

fn state(client: &Client, job: JobId) -> JobState {
    client.session.job(client.link, job).unwrap().state
}

fn reason_of(state: JobState) -> String {
    match state {
        JobState::Failed { refusal } => refusal.reason.map(String::from).unwrap_or_default(),
        other => panic!("ждали отказа: {other:?}"),
    }
}

fn opacity(desk: &Desk) -> f32 {
    let document = desk.document();
    let clip = document.clip(first_clip(&document)).unwrap();
    clip.style().opacity
}

/// Правка выходит одной записью истории от имени заказчика и с номером его просьбы, новость о ней приходит раньше конца работы, а
/// отменяет её сам заказчик одним шагом.
#[test]
fn the_result_is_one_edit_of_the_customer() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    ann.listen(&[Topic::Document, Topic::Jobs]);
    let before = desk.document();
    let job = order(&ann, "dim", json!({}));
    let run = start(&desk);
    ann.hear();
    assert_eq!(settled(finish(&desk, run)), Settled::Accepted);

    let revision = desk.revision();
    assert_eq!(opacity(&desk), DIMMED as f32);
    let events = ann.hear().events;
    let place = |wanted: &dyn Fn(&EventBody) -> bool| {
        let at = events.iter().position(|event| wanted(&event.body));
        at.unwrap_or_else(|| panic!("нет события: {events:#?}"))
    };
    let edited =
        place(&|body| matches!(body, EventBody::Edited { label, .. } if label == "clip.set_look"));
    let done = place(
        &|body| matches!(body, EventBody::Job { job } if matches!(job.state, JobState::Done { .. })),
    );
    assert!(edited < done, "сначала правка, потом «готово»");
    assert_eq!(events[edited].operation, Some(common::operation("dim")));
    assert_eq!(events[edited].client, Some(ann.id()));
    let result = json!({ "share": 0.4, "revision": revision });
    assert_eq!(
        state(&ann, job),
        JobState::Done {
            result: Some(result)
        }
    );

    let past = ann.past(MAIN);
    assert_eq!((past.len(), past[0].client), (1, Some(ann.id())));
    ann.undo("back", revision).unwrap();
    assert_eq!(desk.document(), before);
    // Отмена возвращает документ, а не заказывает работу заново.
    assert!(desk.host.start_next_job(&[DIM]).is_none());
}

/// Повтор просьбы — та же работа, а не вторая: и пока она идёт, и когда её правка уже вышла.
#[test]
fn a_repeated_order_does_not_edit_twice() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "dim", json!({}));
    assert_eq!(order(&ann, "dim", json!({})), job);
    let run = start(&desk);
    assert_eq!(settled(finish(&desk, run)), Settled::Accepted);
    let revision = desk.revision();
    assert_eq!(order(&ann, "dim", json!({})), job);
    assert!(desk.host.start_next_job(&[DIM]).is_none());
    assert_eq!(desk.revision(), revision);
    // Новая просьба о том же не меняет ничего и записи в истории не оставляет.
    let again = order(&ann, "dim again", json!({}));
    assert_eq!(settled(finish(&desk, start(&desk))), Settled::Accepted);
    assert_eq!(desk.revision(), revision);
    assert!(matches!(state(&ann, again), JobState::Done { .. }));
    assert_eq!(ann.past(MAIN).len(), 1);
}

/// Вход стал другим — не применяется ничего. Чужая правка в стороне работу не губит.
#[test]
fn a_changed_input_applies_nothing() {
    let (desk, _) = desk();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clip = clips(&desk.document())[0].clone();
    let first = order(&ann, "first", json!({}));
    let run = start(&desk);
    bob.send("fade", vec![fade(&clip, 70.0)]).unwrap();
    assert_eq!(settled(finish(&desk, run)), Settled::Outdated);
    assert_eq!(state(&ann, first), JobState::Outdated);
    assert_eq!(opacity(&desk), 70.0);

    order(&ann, "second", json!({}));
    let run = start(&desk);
    bob.send("beside", vec![mark(1.0), turn(&clip, 10.0)])
        .unwrap();
    assert_eq!(settled(finish(&desk, run)), Settled::Accepted);
    assert_eq!(opacity(&desk), DIMMED as f32);
    assert_eq!(desk.document().markers().len(), film().markers().len() + 1);
}

/// Права у заказчика отобрали, он ушёл, отменил, открыли другой проект, убрали ветку — у каждого случая свой исход, а документ не
/// тронут ни в одном.
#[test]
fn nobody_waits_for_the_result_any_more() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let before = opacity(&desk);

    let revoked = order(&ann, "revoked", json!({}));
    let run = start(&desk);
    let name = common::connector("ann");
    desk.host
        .set_rights(&name, common::rights(vec![allow(Right::ReadProject)]));
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
    assert_eq!(reason_of(state(&ann, revoked)), reasons::NOT_GRANTED);
    desk.host.set_rights(&name, common::rights(everything()));

    let cancelled = order(&ann, "cancelled", json!({}));
    let run = start(&desk);
    ann.act("cancel", "job.cancel", json!({ "job": cancelled }))
        .unwrap();
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
    assert_eq!(state(&ann, cancelled), JobState::Cancelled);

    let branch = ann.branch("bright");
    let removed = order(&ann, "removed", json!({ "variant": branch }));
    let run = start(&desk);
    ann.drop_branch("drop", branch).unwrap();
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
    assert_eq!(reason_of(state(&ann, removed)), reasons::VARIANT_NOT_FOUND);

    let left = order(&ann, "left", json!({}));
    let run = start(&desk);
    desk.session.disconnect(ann.link);
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
    assert_eq!(state(&desk.owner(), left), JobState::Cancelled);

    let bob = desk.editor("bob");
    order(&bob, "replaced", json!({}));
    let run = start(&desk);
    desk.host.open(opened(film())).unwrap();
    assert!(
        run.should_stop(),
        "досчитывать для прежнего проекта незачем"
    );
    assert_eq!(settled(finish(&desk, run)), Settled::Outdated);
    assert_eq!(opacity(&desk), before);
    assert!(!desk.session.view(desk.window).unwrap().can_undo);
}

/// Заказчик велел доделать и без него: правка выходит от его имени, и вернувшись, он её отменяет.
#[test]
fn a_result_outlives_its_customer_when_told_so() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    order(&ann, "dim", json!({ "stays": true }));
    let run = start(&desk);
    desk.session.disconnect(ann.link);
    assert_eq!(settled(finish(&desk, run)), Settled::Accepted);
    assert_eq!(opacity(&desk), DIMMED as f32);
    let ann = ann.returns("ann");
    ann.undo("back", desk.revision()).unwrap();
    assert_ne!(opacity(&desk), DIMMED as f32);
}

/// Пока заказчик ведёт что-то рукой, правка ждёт, и ждёт она только его руки. Отпустил — исполнителя будят.
#[test]
fn the_result_waits_for_the_hand_of_its_customer() {
    let (desk, _) = desk();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clip = clips(&desk.document())[0].clone();
    order(&ann, "dim", json!({}));
    let run = start(&desk);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![turn(&clip, 5.0)]).unwrap();
    let mut ear = desk.host.ear_for_overseers();
    let run = waiting(finish(&desk, run));
    assert_ne!(opacity(&desk), DIMMED as f32);
    assert!(!ear.has_news(), "звать пока рано");
    ann.commit(1, 1, "turned").unwrap();
    assert!(ear.has_news(), "исполнителя разбудили");
    bob.begin(7).unwrap();
    assert_eq!(settled(finish(&desk, run)), Settled::Accepted);

    // Отменённую в это время ждать уже незачем.
    let job = order(&bob, "other", json!({}));
    let run = waiting(finish(&desk, start(&desk)));
    bob.act("cancel", "job.cancel", json!({ "job": job }))
        .unwrap();
    assert!(ear.has_news());
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
}

/// Правка о другом ложится рядом с жестом, и отмена жеста её не уносит.
#[test]
fn a_result_beside_the_gesture_survives_escape() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document())[0].clone();
    order(&ann, "dim", json!({}));
    let run = start(&desk);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![turn(&clip, 5.0)]).unwrap();
    let own = first_clip(&desk.document());
    let dim = |batch: &mut Batch| Ok(batch.take(dimmed(own)).map(drop)?);
    let finished = finish_with(&desk, run, WhileInHand::GoesBeside, &dim);
    assert_eq!(settled(finished), Settled::Accepted);
    let gesture = GestureId(1);
    let cancel = Request::Gesture(GestureStep::Cancel { gesture });
    assert!(matches!(ann.ask(cancel), ServerMessage::Done { .. }));
    assert_eq!(opacity(&desk), DIMMED as f32);
}

/// Клип положили, а приглушили его потом: заказчик назвал версию, которой кончилась его правка, и одна отмена снимает обе. Но дописывают только свою и только
/// последнюю в этой ветке. Поправил кто-то ещё, прежнюю уже отменили, версия оказалась чужой правкой или заказчик снова ведёт рукой — итог всё равно выходит,
/// просто отмена у него своя.
#[test]
fn a_result_may_complete_the_edit_it_belongs_to() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Between {
        Nothing,
        ElsewhereInAnotherBranch,
        SomebodyEdited,
        EditedByTheCustomer,
        TakenBack,
        InHand,
        NamedAnEditOfAnother,
    }
    use Between::*;
    for between in [
        Nothing,
        ElsewhereInAnotherBranch,
        SomebodyEdited,
        EditedByTheCustomer,
        TakenBack,
        InHand,
        NamedAnEditOfAnother,
    ] {
        let (desk, _) = desk();
        let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
        let clip = clips(&desk.document())[0].clone();
        let branch = (between == ElsewhereInAnotherBranch).then(|| ann.branch("beside"));
        let (before, branched) = (desk.document(), desk.revision());
        ann.send("drop", vec![mark(1.0)]).unwrap();
        let own = desk.revision();
        order(&ann, "dim", json!({}));
        let run = start(&desk);
        match between {
            Nothing => {}
            ElsewhereInAnotherBranch => {
                let edit = package("beside", branched, vec![mark(2.0)]);
                let place = protocol::Place::root(branch.unwrap());
                bob.edit(Edit { place, ..edit }).unwrap();
            }
            SomebodyEdited | NamedAnEditOfAnother => {
                bob.send("beside", vec![mark(2.0)]).unwrap();
            }
            EditedByTheCustomer => {
                ann.send("next", vec![mark(2.0)]).unwrap();
            }
            TakenBack => {
                ann.undo("back", own).unwrap();
            }
            InHand => {
                ann.begin(1).unwrap();
                ann.show(1, 1, vec![turn(&clip, 5.0)]).unwrap();
            }
        }
        let named = if between == NamedAnEditOfAnother {
            desk.revision()
        } else {
            own
        };
        let last = desk.document();
        let dim = first_clip(&last);
        let finished = desk.host.finish_job_editing(
            run,
            &JobEdit {
                last_look: &|| Ok(()),
                kept: KeptInHistory::Step,
                place: Address::MAIN,
                while_in_hand: WhileInHand::GoesBeside,
                completes: Some(named),
                told: &|_| Map::new(),
                inputs: &|document: &Project, _: &Knowledge| opacity_of(document, dim),
                commands: &|batch: &mut Batch| Ok(batch.take(dimmed(dim)).map(drop)?),
            },
        );
        assert_eq!(settled(finished), Settled::Accepted, "{between:?}");
        assert_eq!(opacity(&desk), DIMMED as f32, "{between:?}");
        if between == InHand {
            let gesture = GestureId(1);
            ann.ask(Request::Gesture(GestureStep::Cancel { gesture }));
        }
        ann.undo("undo", desk.revision()).unwrap();
        let is_joined = matches!(between, Nothing | ElsewhereInAnotherBranch);
        let expected = if is_joined { &before } else { &last };
        assert_eq!(desk.document(), *expected, "{between:?}");
    }
}

/// Файл переписала чужая программа, а служба рассказала об этом документу. Версия у него новая, и о ней узнают все, хотя сам проект с виду прежний. Отменяется же по-прежнему последнее, что
/// сделал человек: прежнего файла его отмена не вернёт.
#[test]
fn a_fact_about_the_world_leaves_no_step_to_undo() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let before = desk.document();
    ann.send("mark", vec![mark(1.0)]).unwrap();
    order(&ann, "dim", json!({}));
    let run = start(&desk);
    let (marked, known) = (desk.document(), desk.revision());
    let media = marked.media_sources()[0].id();
    let content = || desk.document().media_source(media).unwrap().content_key();
    let former = content();
    let clip = first_clip(&marked);
    ann.listen(&[Topic::Document]);
    let renewed = EditorCommand::RenewMediaSource { media, found: None };
    let finished = desk.host.finish_job_editing(
        run,
        &JobEdit {
            last_look: &|| Ok(()),
            kept: KeptInHistory::Nothing,
            place: Address::MAIN,
            while_in_hand: WhileInHand::GoesBeside,
            completes: None,
            told: &|_| Map::new(),
            inputs: &|document: &Project, _: &Knowledge| opacity_of(document, clip),
            commands: &|batch: &mut Batch| Ok(batch.take(renewed.clone()).map(drop)?),
        },
    );
    assert_eq!(settled(finished), Settled::Accepted);
    assert_ne!(desk.revision(), known);
    let now = content();
    assert_ne!(now, former);
    assert_eq!(desk.document(), marked);
    let touched = ann.news().into_iter().find_map(|news| match news {
        EventBody::Edited { touched, .. } => Some(touched),
        _ => None,
    });
    let touched = touched.expect("о новом файле не рассказали");
    assert_eq!(touched[0].object, ObjectId::Media(media.value()));
    assert_eq!(touched[0].properties, ["path"]);
    ann.undo("undo", desk.revision()).unwrap();
    assert_eq!(desk.document(), before);
    assert_eq!(content(), now, "отмена вернула прежний файл");
}

/// Чья работа в ветке ещё не принята. Не узнай начало ветки об отмене, своя работа выглядела бы здесь удалённой в главной.
fn sides(client: &Client, made: VariantId) -> Vec<Side> {
    let found = client.compare(made).into_iter();
    found.map(|one| one.side).collect()
}

/// Приняли ветку, а итог просит дописать его к этой же правке. У принятия своя отмена, и у итога своя: сними отмена обоих разом, начало ветки не узнало бы свою
/// правку, и принятое больше никто бы не предложил. Так при любом принятии и что бы ни случилось с самой веткой потом.
#[test]
fn a_result_does_not_join_an_acceptance() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum How {
        AtOnce,
        /// Отменили и вернули: версия у правки теперь другая.
        Redone,
        /// Ветки больше нет, и спросить о правке, кроме истории, некого.
        BranchRemoved,
        /// Приняли одну вещь из двух.
        InPart,
        /// Приняли, ветка сделала ещё, и приняли снова.
        Again,
        /// Последняя правка — отмена чужими словами: сняли само принятие.
        Reverted,
    }
    use How::*;
    for how in [AtOnce, Redone, BranchRemoved, InPart, Again, Reverted] {
        let (desk, _) = desk();
        let ann = desk.editor("ann");
        let clip = clips(&desk.document())[0].clone();
        let made = ann.branch("beside");
        let work = vec![mark(1.0), turn(&clip, 15.0)];
        ann.send_in(made, "work", work).unwrap();
        let work = match how {
            InPart => only(made, vec![property(made, &clip, "look.rotation")]),
            _ => everything_of(made),
        };
        let first = ann.accept("one", &work).unwrap();
        match how {
            AtOnce | InPart => {}
            Redone => {
                ann.undo("back", desk.revision()).unwrap();
                ann.redo("again", desk.revision()).unwrap();
            }
            BranchRemoved => {
                ann.drop_branch("gone", made).unwrap();
            }
            Again => {
                ann.send_in(made, "more", vec![mark(2.0)]).unwrap();
                ann.accept("two", &everything_of(made)).unwrap();
            }
            Reverted => {
                let edit = (MAIN, first.receipt.revision);
                ann.revert("no", edit, Reach::ThisEdit).unwrap();
            }
        }
        let after = desk.document();
        let is_here = how != BranchRemoved;
        let offered = is_here.then(|| sides(&ann, made));
        order(&ann, "dim", json!({}));
        let dim = first_clip(&desk.document());
        let finished = desk.host.finish_job_editing(
            start(&desk),
            &JobEdit {
                last_look: &|| Ok(()),
                kept: KeptInHistory::Step,
                place: Address::MAIN,
                while_in_hand: WhileInHand::GoesBeside,
                completes: Some(desk.revision()),
                told: &|_| Map::new(),
                inputs: &|document: &Project, _: &Knowledge| opacity_of(document, dim),
                commands: &|batch: &mut Batch| Ok(batch.take(dimmed(dim)).map(drop)?),
            },
        );
        assert_eq!(settled(finished), Settled::Accepted, "{how:?}");
        assert_eq!(opacity(&desk), DIMMED as f32, "{how:?}");
        ann.undo("the result", desk.revision()).unwrap();
        assert_eq!(desk.document(), after, "{how:?}: снято и принятое");
        ann.undo("the acceptance", desk.revision()).unwrap();
        assert_ne!(
            desk.document(),
            after,
            "{how:?}: вторая отмена ничего не сняла"
        );
        // Начало ветки пошло за отменой: в ветке снова видно то же, что и до последнего шага.
        ann.redo("returned", desk.revision()).unwrap();
        assert_eq!(desk.document(), after, "{how:?}");
        assert_eq!(is_here.then(|| sides(&ann, made)), offered, "{how:?}");
    }
}

/// Программа заканчивает или человек расстаётся с проектом: готовое не выходит, но и не пропадает. Остались — выйдет.
#[test]
fn nothing_comes_out_behind_the_last_save() {
    for why in [NoEdits::Ending, NoEdits::Parting] {
        let (desk, _) = desk();
        let owner = desk.owner();
        order(&owner, "dim", json!({}));
        desk.host.refuse_edits(why);
        let run = waiting(finish(&desk, start(&desk)));
        let before = desk.revision();
        let mut ear = desk.host.ear_for_overseers();
        desk.host.accept_edits(why);
        assert!(ear.has_news(), "{why:?}");
        // Окно зовёт это каждый кадр. Ничего не изменилось — никого и не будят.
        desk.host.accept_edits(why);
        assert!(!ear.has_news(), "{why:?}");
        assert_eq!(desk.revision(), before);
        assert_eq!(settled(finish(&desk, run)), Settled::Accepted);
    }
}

/// Документ отказал команде, служба сама отказалась от результата, упала или принесла то, на что у работы нет права: работа кончается
/// этой причиной, а в документе нет и половины пакета.
#[test]
fn a_refused_package_leaves_nothing_behind() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let own = first_clip(&desk.document());
    let before = desk.document();
    let lost_file = MediaId::from_value(987);
    type Commands<'a> = &'a dyn Fn(&mut Batch) -> Result<(), NotMade>;
    let by_document: Commands<'_> = &|batch| {
        batch.take(dimmed(own))?;
        batch.take(EditorCommand::RelinkMediaSource {
            media: lost_file,
            path: "/films/found.mp4".to_owned(),
        })?;
        Ok(())
    };
    let by_service: Commands<'_> = &|batch| {
        batch.take(dimmed(own))?;
        let refusal = Refusal::new(RefusalCode::NotAllowedHere);
        Err(refusal.because("sound.silent").into())
    };
    let by_crash: Commands<'_> = &|batch| {
        batch.take(dimmed(own))?;
        panic!("служба упала")
    };
    let source = before.media_sources()[0].id();
    let without_right: Commands<'_> = &|batch| {
        batch.take(EditorCommand::RelinkMediaSource {
            media: source,
            path: "/films/found.mp4".to_owned(),
        })?;
        Ok(())
    };
    let cases = [
        (by_document, operations::reasons::MEDIA_NOT_FOUND),
        (by_service, "sound.silent"),
        (by_crash, reasons::CRASHED),
        (without_right, reasons::NOT_GRANTED),
    ];
    for (key, (commands, reason)) in cases.into_iter().enumerate() {
        let job = order(&ann, &format!("dim {key}"), json!({}));
        let run = start(&desk);
        let finished = finish_with(&desk, run, WhileInHand::Waits, commands);
        assert_eq!(settled(finished), Settled::Failed);
        assert_eq!(reason_of(state(&ann, job)), reason);
        assert_eq!(desk.document(), before);
        assert!(!desk.host.is_damaged());
    }
    let missing = match state(&ann, JobId(4)) {
        JobState::Failed { refusal } => refusal.missing_right,
        other => panic!("{other:?}"),
    };
    assert_eq!(missing, Some(Right::ReadFiles));
}

/// Сосед вмешивается ровно между подготовкой пакета и выпуском. Правка в стороне — готовят заново; задела вход, пропало право, началась
/// рука, открыли другой проект — исход тот же, что и до подготовки.
#[test]
fn a_neighbour_between_the_two_locks_is_noticed() {
    type Deed = fn(&Desk, &Client);
    let beside: Deed = |desk, _| {
        desk.owner().send("beside", vec![mark(1.0)]).unwrap();
    };
    let same: Deed = |desk, _| {
        let clip = clips(&film())[0].clone();
        desk.owner().send("same", vec![fade(&clip, 70.0)]).unwrap();
    };
    let revoked: Deed = |desk, _| {
        let left = common::rights(vec![allow(Right::ReadProject)]);
        desk.host.set_rights(&common::connector("ann"), left);
    };
    let in_hand: Deed = |_, ann| drop(ann.begin(1).unwrap());
    let replaced: Deed = |desk, _| drop(desk.host.open(opened(film())).unwrap());
    let cases: [(&str, Deed, Option<Settled>); 5] = [
        ("рядом", beside, Some(Settled::Accepted)),
        ("тот же вход", same, Some(Settled::Outdated)),
        ("право", revoked, Some(Settled::Stopped)),
        ("рука", in_hand, None),
        ("другой проект", replaced, Some(Settled::Outdated)),
    ];
    for (told, deed, expected) in cases {
        let (desk, cut) = desk();
        let ann = desk.editor("ann");
        let desk = Arc::new(desk);
        order(&ann, "dim", json!({}));
        let run = start(&desk);
        let (at_desk, by) = (desk.clone(), Client::new(ann.session.clone(), ann.link));
        let clip = first_clip(&desk.document());
        let dim = |batch: &mut Batch| Ok(batch.take(dimmed(clip)).map(drop)?);
        // Документ читает сама проверка, потом сессия смотрит на работу, а третий вход — выпуск.
        cut.before_entry(3, move || deed(&at_desk, &by));
        let finished = finish_with(&desk, run, WhileInHand::Waits, &dim);
        assert!(cut.has_happened(), "{told}");
        match (finished, expected) {
            (Finished::Settled(settled), Some(expected)) => assert_eq!(settled, expected, "{told}"),
            (Finished::NotNow(_), None) => {}
            (other, _) => panic!("{told}: {other:?}"),
        }
        let is_dimmed = opacity(&desk) == DIMMED as f32;
        assert_eq!(is_dimmed, expected == Some(Settled::Accepted), "{told}");
    }
}

/// Ровно между подготовкой и выпуском ответила другая служба. Кому её ответы — вход, у того результат устарел, хотя команды о них и не
/// спрашивали, а документ не изменился. Остальным она не мешает.
#[test]
fn answers_between_the_two_locks_are_an_input_too() {
    for (listens, expected) in [(true, Settled::Outdated), (false, Settled::Accepted)] {
        let (desk, cut) = desk();
        let ann = desk.editor("ann");
        order(&ann, "dim", json!({ "listens": listens }));
        let run = start(&desk);
        let view = desk.session.view(desk.window).unwrap();
        let told = view.knowledge.with_bodies(&view.confirmed, None);
        let (host, learned) = (desk.host.clone(), view.learned(told));
        cut.before_entry(3, move || assert!(host.learn(&learned)));
        let clip = first_clip(&desk.document());
        let inputs = |document: &Project, known: &Knowledge| {
            if listens {
                opacity_and_answers(document, known, clip)
            } else {
                opacity_of(document, clip)
            }
        };
        let finished = desk.host.finish_job_editing(
            run,
            &JobEdit {
                last_look: &|| Ok(()),
                kept: KeptInHistory::Step,
                place: Address::MAIN,
                while_in_hand: WhileInHand::Waits,
                completes: None,
                told: &|_| Map::new(),
                inputs: &inputs,
                commands: &|batch: &mut Batch| Ok(batch.take(dimmed(clip)).map(drop)?),
            },
        );
        assert!(cut.has_happened());
        assert_eq!(settled(finished), expected);
        let is_dimmed = opacity(&desk) == DIMMED as f32;
        assert_eq!(is_dimmed, expected == Settled::Accepted);
    }
}

/// Правка готова, но рядом успели поправить монтаж, и готовят её заново. Пока готовили, файл подменили: смотрят на него на каждой попытке, и прочитанное раньше не ложится. Не подменили — ложится.
#[test]
fn the_disk_is_looked_at_on_every_try() {
    for is_swapped in [false, true] {
        let (desk, cut) = desk();
        let ann = desk.editor("ann");
        order(&ann, "dim", json!({}));
        let run = start(&desk);
        let clip = first_clip(&desk.document());
        let looks = std::cell::Cell::new(0);
        let (session, link) = (ann.session.clone(), ann.link);
        // Сначала сессия смотрит на работу, а второй вход — выпуск: к нему правка уже готова.
        cut.before_entry(2, move || {
            let beside = EditorCommand::AddMarker { at: Time::ZERO };
            session.apply(link, Address::MAIN, beside).unwrap();
        });
        let finished = desk.host.finish_job_editing(
            run,
            &JobEdit {
                last_look: &|| {
                    looks.set(looks.get() + 1);
                    let is_same = !is_swapped || looks.get() == 1;
                    let changed = Refusal::new(RefusalCode::NotAllowedHere);
                    is_same.then_some(()).ok_or(changed)
                },
                kept: KeptInHistory::Step,
                place: Address::MAIN,
                while_in_hand: WhileInHand::Waits,
                completes: None,
                told: &|_| Map::new(),
                inputs: &|document: &Project, _: &Knowledge| opacity_of(document, clip),
                commands: &|batch: &mut Batch| Ok(batch.take(dimmed(clip)).map(drop)?),
            },
        );
        assert!(cut.has_happened());
        assert_eq!(looks.get(), 2);
        let expected = if is_swapped {
            Settled::Failed
        } else {
            Settled::Accepted
        };
        assert_eq!(settled(finished), expected);
        assert_eq!(opacity(&desk) == DIMMED as f32, !is_swapped);
    }
}

/// Работу завела сама программа: правка — от имени владельца, и отменяет её он же. Работа без документа править не вправе.
#[test]
fn a_job_of_the_program_edits_for_the_owner() {
    let (desk, _) = desk();
    let document = desk.document();
    let input = JobInput {
        variant: MAIN,
        revision: desk.revision(),
    };
    let own = |input| JobOrder {
        input,
        versions: opacity_of(&document, first_clip(&document)),
        ..JobOrder::new(DIM, Priority::Background)
    };
    let nowhere = JobOrder {
        versions: InputVersions::new(),
        ..own(None)
    };
    desk.host.order_job(nowhere).unwrap();
    assert_eq!(settled(finish(&desk, start(&desk))), Settled::Failed);
    desk.host.order_job(own(Some(input))).unwrap();
    assert_eq!(settled(finish(&desk, start(&desk))), Settled::Accepted);
    assert_eq!(opacity(&desk), DIMMED as f32);
    desk.session.undo(desk.window).unwrap();
    assert_eq!(desk.document(), document);
    // Работа, которой до проекта дела нет, переживает его смену и потому править не вправе.
    let of_nobody = JobOrder {
        result: ResultIs::OnItsOwn,
        ..own(Some(input))
    };
    desk.host.order_job(of_nobody).unwrap();
    assert_eq!(settled(finish(&desk, start(&desk))), Settled::Failed);
    assert_eq!(desk.document(), document);
}

/// Исполнять некому: стоящие в очереди кончились, идущей велено остановиться, а чужих видов это не касается.
#[test]
fn work_without_executors_is_stopped() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let (going, waits) = (
        order(&ann, "going", json!({})),
        order(&ann, "waits", json!({})),
    );
    let other = JobOrder::new("export.video", Priority::Background);
    let other = desk.host.order_job(other).unwrap();
    let run = start(&desk);
    assert_eq!(run.id(), going);
    desk.host.close_jobs(&[DIM]);
    assert!(run.should_stop());
    assert_eq!(state(&ann, waits), JobState::Cancelled);
    assert!(matches!(
        state(&desk.owner(), other),
        JobState::Queued { .. }
    ));
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
}

/// Программа начала заканчивать, пока заказ составляли. Клиент получает отказ, а не номер работы, которую некому сделать.
#[test]
fn an_order_made_while_closing_is_refused() {
    let (desk, cut) = desk();
    let ann = desk.editor("ann");
    let host = desk.host.clone();
    // Действию уже разрешили начаться; дальше — снимок документа и сам заказ.
    cut.before_entry(4, move || host.close_jobs(&[DIM]));
    let refusal = ann.act("late", DIM, json!({})).unwrap_err();
    assert!(cut.has_happened());
    assert_eq!(refusal.reason.as_deref(), Some(reasons::SESSION_CLOSING));
    assert!(desk.host.start_next_job(&[DIM]).is_none());
    assert_eq!(
        desk.host
            .order_job(JobOrder::new(DIM, Priority::Idle))
            .map_err(|own| own.code),
        Err(RefusalCode::Unavailable)
    );
    let other = JobOrder::new("export.video", Priority::Background);
    assert!(desk.host.order_job(other).is_ok(), "другие виды ни при чём");
}

/// Исполнитель велению остановиться не внял: диск завис. Работа кончается тем, чем должна была, и без него, а его запоздавший результат
/// никуда не ложится. Идущую как надо так не закончить.
#[test]
fn a_job_does_not_wait_for_a_stuck_executor() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let before = desk.document();
    let job = order(&ann, "cancelled", json!({}));
    let run = start(&desk);
    assert_eq!(
        desk.host.stop_waiting_for_job(job, Overdue::Stop),
        Unawaited::GoesOn
    );
    assert!(matches!(state(&ann, job), JobState::Running { .. }));
    ann.act("cancel", "job.cancel", json!({ "job": job }))
        .unwrap();
    assert_eq!(state(&ann, job), JobState::Stopping);
    assert_eq!(
        desk.host.stop_waiting_for_job(job, Overdue::Stop),
        Unawaited::Over
    );
    assert_eq!(state(&ann, job), JobState::Cancelled);
    assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
    assert_eq!(desk.document(), before);

    let job = order(&ann, "outdated", json!({}));
    let run = start(&desk);
    run.give_up();
    assert_eq!(
        desk.host.stop_waiting_for_job(job, Overdue::Stop),
        Unawaited::Over
    );
    assert_eq!(state(&ann, job), JobState::Outdated);
    drop(run);
    assert_eq!(
        state(&ann, job),
        JobState::Outdated,
        "и потерянной она не станет"
    );
}

/// Исполнитель бросает сам, когда видит, что вход устарел: расчёту велено остановиться, а работа ещё идёт, и чем она кончилась, говорит
/// он.
#[test]
fn an_executor_gives_up_by_itself() {
    let (desk, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "dim", json!({}));
    let run = start(&desk);
    let flag = run.stop_flag();
    run.give_up();
    assert!(flag.is_raised() && flag.as_atomic().load(Ordering::Relaxed));
    assert!(matches!(state(&ann, job), JobState::Running { .. }));
    let done = Outcome::Done(None);
    let settled = desk.host.finish_job(run, done, &InputVersions::new());
    assert_eq!(settled, Settled::Outdated);
}

/// Готовое ждёт, пока человек решит, расставаться ли с проектом, хоть час: молчит здесь не исполнитель. А понесли снова и зависли на диске — молчание опять считают.
#[test]
fn a_result_that_waits_for_the_customer_is_not_silent() {
    for is_stuck in [false, true] {
        let dimmer = Arc::new(Dimmer(Default::default()));
        let port = dimmer.clone();
        let desk = Desk::on(film(), settings(), |own| Ports {
            actions: port,
            ..own
        });
        assert!(dimmer.0.set(desk.host.weak()).is_ok());
        let ann = desk.editor("ann");
        let job = order(&ann, "dim", json!({ "silent_ms": 10_000 }));
        let run = start(&desk);
        desk.host.refuse_edits(NoEdits::Parting);
        let run = waiting(finish(&desk, run));
        for _ in 0..60 {
            desk.clock.pass(60);
            desk.host.tick();
        }
        assert!(matches!(state(&ann, job), JobState::Running { .. }));
        desk.host.accept_edits(NoEdits::Parting);
        desk.host.bring_job_again(&run);
        if is_stuck {
            desk.clock.pass(11);
            desk.host.tick();
            assert_eq!(settled(finish(&desk, run)), Settled::Stopped);
            assert_eq!(reason_of(state(&ann, job)), reasons::JOB_SILENT);
        } else {
            desk.clock.pass(9);
            desk.host.tick();
            assert_eq!(settled(finish(&desk, run)), Settled::Accepted);
        }
    }
}
