//! Ответы служб: службы считают рядом и друг друга не стирают, прежний проект новому ничего не рассказывает, а свой код ждёт
//! ответов так же, как чужой клиент.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    cut::desk_with_cuts,
    desk::{Desk, MAIN, clips, command, everything, fade, film, opened, package, settings},
    falling::Falling,
};
use document::{
    editor::{Batch, CommandError, EditorCommand},
    model::{ear::HeardSounds, media::MediaContentKey, project::Place as Spot},
};
use kernel::*;
use protocol::*;
use std::sync::Arc;

fn desk_of(scene: &Falling) -> Desk {
    Desk::with(scene.project.clone(), settings(), Arc::new(NothingHere))
}

/// Правку подготовили по одному ответу, а к выпуску пришёл другой, посчитанный от того же снимка. Документ получает то, что
/// следует из нынешнего.
#[test]
fn an_edit_is_never_released_on_a_replaced_answer() {
    let scene = Falling::new();
    let fell_by = |desk: &Desk, down| {
        let view = desk.session.view(desk.window).unwrap();
        view.learned(Falling::fell_by(&view.knowledge, &view.confirmed, down))
    };
    let hold = |desk: &Desk| package("hold", desk.revision(), vec![scene.hold_on()]);
    let honest = desk_of(&scene);
    assert!(honest.host.learn(&fell_by(&honest, 250.0)));
    honest.editor("ann").edit(hold(&honest)).unwrap();

    for entry in 1..=3 {
        let (desk, cut) = desk_with_cuts(scene.project.clone(), settings(), |own| own);
        let ann = desk.editor("ann");
        // Служба держит один снимок и шлёт уточнения, посчитанные от него.
        let (first, second) = (fell_by(&desk, 100.0), fell_by(&desk, 250.0));
        assert!(desk.host.learn(&first));
        let host = desk.host.clone();
        cut.before_entry(entry, move || assert!(host.learn(&second)));
        ann.edit(hold(&desk)).unwrap();
        assert!(cut.has_happened());
        assert_eq!(desk.document(), honest.document(), "вход {entry}");
    }
}

/// Какой-нибудь файл.
fn file() -> MediaContentKey {
    film().media_sources()[0].content_key()
}

/// Его прослушали: звука в нём нет.
fn heard_a_file(heard: &HeardSounds) -> HeardSounds {
    heard.with(file(), None)
}

/// Физика и слух взяли один снимок и ответили по очереди. Каждый добавил своё и не стёр чужого, а клиент, которому сказали
/// «готово», правит.
#[test]
fn services_do_not_wipe_each_other() {
    let scene = Falling::new();
    let desk = desk_of(&scene);
    let ann = desk.editor("ann");
    ann.listen(&[Topic::Document]);
    let edit = package("hold", desk.revision(), vec![scene.hold_on()]);
    let waits = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(waits.code, RefusalCode::NotReady);
    let view = desk.session.view(desk.window).unwrap();
    let bodies = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    let nothing_new = view.knowledge.with_heard(HeardSounds::default());
    assert!(desk.host.learn(&view.learned(bodies)));
    assert!(matches!(ann.news()[..], [EventBody::AnswersReady { .. }]));
    let before = desk.session.view(desk.window).unwrap().knowledge.revision();
    assert!(desk.host.learn(&view.learned(nothing_new)));
    let now = desk.session.view(desk.window).unwrap().knowledge;
    assert_eq!(now.revision(), before, "нового слух не сказал");
    ann.edit(edit).unwrap();

    // Услышанное доходит и от давнего снимка.
    let heard = heard_a_file(view.knowledge.heard());
    let heard = view.knowledge.with_heard(heard);
    assert!(desk.host.learn(&view.learned(heard)));
    let now = desk.session.view(desk.window).unwrap().knowledge;
    assert!(now.heard().knows(file()));
    assert!(now.bodies_of(&scene.project).is_some());
    assert!(now.revision() > before);
}

/// То же, когда служба отвечает итогом работы, а другая успела ответить, пока набор сводили.
#[test]
fn a_job_adds_its_answers_to_those_of_others() {
    let scene = Falling::new();
    for entry in 1..=3 {
        let (desk, cut) = desk_with_cuts(scene.project.clone(), settings(), |own| own);
        let view = desk.session.view(desk.window).unwrap();
        let bodies = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
        let bodies = view.learned(bodies);
        let heard = heard_a_file(view.knowledge.heard());
        let heard = view.learned(view.knowledge.with_heard(heard));
        desk.host
            .order_job(JobOrder::new("sound.hear", Priority::Interactive))
            .unwrap();
        let run = desk.host.start_next_job(&["sound.hear"]).unwrap();
        let host = desk.host.clone();
        cut.before_entry(entry, move || assert!(host.learn(&bodies)));
        let settled = learned(&desk, run, &heard);
        assert_eq!(settled, Settled::Accepted);
        assert!(cut.has_happened());
        let now = desk.session.view(desk.window).unwrap().knowledge;
        assert!(now.heard().knows(file()), "вход {entry}");
        assert!(now.bodies_of(&scene.project).is_some(), "вход {entry}");
    }
}

/// Сдаёт работу, которая принесла только ответы и ни от чего в документе не зависела.
fn learned(desk: &Desk, run: JobRun, learned: &Learned) -> Settled {
    let end = JobEnd {
        told: None,
        inputs: &|_: &_, _: &_| InputVersions::new(),
        learned: Some(learned),
    };
    desk.host.finish_job_with(run, &end)
}

/// Работа знала свой документ, а версий входов не назвала. Проект с тех пор сменили: её ответы новому не нужны, даже если
/// забыла она назвать и документ.
#[test]
fn a_job_of_the_former_project_teaches_nothing() {
    let scene = Falling::new();
    let revision = Revision(1);
    let inputs = [
        Some(JobInput {
            variant: MAIN,
            revision,
        }),
        None,
    ];
    for input in inputs {
        for entry in 0..=3 {
            let (desk, cut) = desk_with_cuts(scene.project.clone(), settings(), |own| own);
            let view = desk.session.view(desk.window).unwrap();
            let late = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
            let late = view.learned(late);
            let order = JobOrder {
                input,
                ..JobOrder::new("physics.solve", Priority::Interactive)
            };
            desk.host.order_job(order).unwrap();
            let run = desk.host.start_next_job(&["physics.solve"]).unwrap();
            let next = scene.project.clone();
            let host = desk.host.clone();
            let open = move || drop(host.open(opened(next)).unwrap());
            if entry == 0 {
                open();
            } else {
                cut.before_entry(entry, open);
            }
            let settled = learned(&desk, run, &late);
            assert_eq!(settled, Settled::Outdated, "{input:?}, вход {entry}");
            let now = desk.session.view(desk.window).unwrap();
            assert!(now.knowledge.bodies_of(&now.confirmed).is_none());
        }
    }
}

/// Работу заказали для нынешнего проекта, а ответы она принесла о прежнем. Номера в них те же, но говорят они не о нём.
#[test]
fn answers_about_another_project_are_not_learned() {
    let scene = Falling::new();
    let desk = desk_of(&scene);
    let view = desk.session.view(desk.window).unwrap();
    let former = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    let former = view.learned(former);
    drop(desk.host.open(opened(scene.project.clone())).unwrap());
    let order = JobOrder {
        input: Some(JobInput {
            variant: MAIN,
            revision: desk.revision(),
        }),
        ..JobOrder::new("physics.solve", Priority::Interactive)
    };
    desk.host.order_job(order).unwrap();
    let run = desk.host.start_next_job(&["physics.solve"]).unwrap();
    let settled = learned(&desk, run, &former);
    assert_ne!(settled, Settled::Accepted);
    let now = desk.session.view(desk.window).unwrap();
    assert!(now.knowledge.bodies_of(&now.confirmed).is_none());
}

fn once(desk: &Desk, name: &str) -> OnceKey {
    OnceKey {
        operation: common::operation(name),
        fingerprint: Fingerprint::of_typed(&name),
        seen: desk.session.view(desk.window).unwrap().revision,
    }
}

/// Помощник внутри программы просит то же, что чужой клиент, и ответов ему не хватает так же. Отказ у него тот же, службы знают,
/// что считать, о готовности ему скажут, и та же просьба под тем же ключом проходит.
#[test]
fn own_code_waits_for_answers_like_everyone() {
    let scene = Falling::new();
    let desk = desk_of(&scene);
    let ann = desk.join("ann", everything());
    ann.listen(&[Topic::Document, Topic::Clients]);
    let sent = scene.hold_on();
    let stage = operations::Stage {
        snapshot: &scene.project,
        place: Spot::MAIN,
        variant: MAIN,
        basis: document::editor::Basis::AsShown(&ready(&desk, &scene)),
    };
    let commands = operations::perform(stage, std::slice::from_ref(&sent)).unwrap();
    let hold: EditorCommand = commands.commands[0].clone();
    let key = once(&desk, "hold");
    let package = Package::at(Spot::MAIN);
    let ask = || {
        desk.session
            .run_once(ann.link, &key, &package, |batch: &mut Batch| {
                batch.take(hold.clone()).map(drop)
            })
    };
    let refused = ask().unwrap_err();
    let waits = Refused::ByDocument(CommandError::NotReady(Vec::new()));
    assert_eq!(
        std::mem::discriminant(&refused),
        std::mem::discriminant(&waits)
    );
    assert_eq!(desk.host.awaited().len(), 1, "службы знают, что считать");
    let foreign = desk.editor("bob");
    let same = foreign.send("same", vec![sent]).unwrap_err();
    let told = ann.news().into_iter().find_map(|body| match body {
        EventBody::Refused { refusal } => Some(refusal),
        _ => None,
    });
    let told = told.expect("отказ слышен и здесь");
    assert_eq!((told.code, &told.reason), (same.code, &same.reason));
    assert_eq!(told.command, Some(0));

    let view = desk.session.view(desk.window).unwrap();
    assert!(desk.host.learn(&view.learned(ready(&desk, &scene))));
    let told = EventBody::AnswersReady {
        to: ann.id(),
        waited: common::operation("hold"),
    };
    assert_eq!(ann.news(), [told]);
    assert!(matches!(ask().unwrap(), Once::Done(..)));
    assert!(matches!(ask().unwrap(), Once::Before(_)));
}

fn ready(desk: &Desk, scene: &Falling) -> document::model::knowledge::Knowledge {
    let view = desk.session.view(desk.window).unwrap();
    Falling::fell_by(&view.knowledge, &scene.project, 100.0)
}

/// Отказ своему коду назван так же, как чужому клиенту за те же команды, и повтор под тем же ключом слышит его же.
#[test]
fn own_code_is_refused_in_the_same_words() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    ann.listen(&[Topic::Clients]);
    let clips = clips(&desk.document());
    let gone = vec![
        fade(&clips[0], 5.0),
        command("clip.delete", serde_json::json!({ "clips": ["clip:999"] })),
    ];
    let same = bob.send("same", gone).unwrap_err();
    let package = Package::at(Spot::MAIN);
    let delete = |clip: u64| EditorCommand::DeleteClips {
        clips: vec![document::model::ids::ClipId::from_value(clip)],
        gap: document::model::project::GapPolicy::Keep,
        links: document::model::project::LinkPolicy::IgnoreLinks,
    };
    let key = once(&desk, "gone");
    let first: u64 = clips[0].strip_prefix("clip:").unwrap().parse().unwrap();
    let ask = || {
        desk.session
            .run_once(ann.link, &key, &package, |batch: &mut Batch| {
                batch.take(delete(first))?;
                batch.take(delete(999)).map(drop)
            })
    };
    assert!(matches!(ask(), Err(Refused::ByDocument(_))));
    let again = ask().unwrap_err();
    let Refused::ByKernel(refusal) = again else {
        panic!("повтор получает прежний ответ: {again:?}");
    };
    assert_eq!((refusal.code, refusal.reason), (same.code, same.reason));
    assert_eq!(refusal.command, Some(1));

    // Код отказался сам, хотя команды проходили: это видно и в журнале, и в ответе повтору.
    let key = once(&desk, "own");
    let ask = || {
        let own = |_: &mut Batch| Err::<(), _>(CommandError::NoGesture);
        desk.session.run_once(ann.link, &key, &package, own)
    };
    assert!(matches!(
        ask(),
        Err(Refused::ByDocument(CommandError::NoGesture))
    ));
    let Err(Refused::ByKernel(refusal)) = ask() else {
        panic!("повтор получает прежний ответ");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::REFUSED_BY_AUTHOR));
}
