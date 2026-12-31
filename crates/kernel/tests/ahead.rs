//! Работы, которые программа заводит сама: готовят впрок, и после каждой перемены решают заново, чего не хватает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, MAIN, clips, fade, film, mark, opened, settings};
use kernel::*;
use protocol::*;
use std::time::Duration;

const STUDY: &str = "camera.study";

fn order() -> JobOrder {
    JobOrder {
        versions: InputVersions::from([("camera".to_owned(), 1)]),
        ..JobOrder::new(STUDY, Priority::Background)
    }
}

/// Будят всё, от чего могло стать нужным другое, и освободившиеся руки. Доля идущей работы, показ и чужие подключения ни при чём: первая приходит по много
/// раз в секунду, и каждый раз спрашивать все службы было бы незачем.
#[test]
fn followers_hear_only_what_could_change_the_plan() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document())[0].clone();
    let mut ear = desk.host.ear_for_followers();
    let mut heard = |what: &str, is_expected: bool, deed: &mut dyn FnMut()| {
        deed();
        assert_eq!(ear.has_news(), is_expected, "{what}");
    };
    heard("правка", true, &mut || {
        ann.send("mark", vec![mark(1.0)]).unwrap();
    });
    heard("отмена", true, &mut || {
        ann.undo("back", desk.revision()).unwrap();
    });
    heard("ветка", true, &mut || {
        ann.branch("beside");
    });
    heard("жест", false, &mut || {
        ann.begin(1).unwrap();
        ann.show(1, 1, vec![fade(&clip, 40.0)]).unwrap();
    });
    let view = desk.session.view(desk.window).unwrap();
    heard("ответы", true, &mut || {
        let known = common::falling::Crashes::known(&view.knowledge, &view.confirmed);
        assert!(desk.host.learn(&view.learned(known)));
    });
    let project = desk.host.project_turn();
    let job = desk.host.order_job_about(project, order(), None).unwrap();
    let run = desk.host.start_job(job.id()).unwrap();
    heard("доля", false, &mut || {
        let progress = Some(0.5);
        desk.clock.pass(1);
        desk.host.report_job(
            &run,
            Report {
                progress,
                memory_bytes: 0,
            },
        );
    });
    let mut run = Some(run);
    heard("конец работы", true, &mut || {
        let run = run.take().unwrap();
        let current = run.versions().clone();
        let _ = desk.host.finish_job(run, Outcome::Done(None), &current);
    });
    heard("гость", false, &mut || {
        desk.editor("bob");
    });
    heard("руки вернулись", true, &mut || {
        desk.host.take_jobs_again(&[STUDY]);
    });
    heard("другой проект", true, &mut || {
        desk.host.open(opened(film())).unwrap();
    });
}

/// Снимок — на один миг: все ветки, та, что в окне, и проект, по которому считали. Просьба по снимку прежнего проекта не находит в новом ничего своего и получает
/// отказ.
#[test]
fn a_program_orders_only_about_what_is_open() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let branch = ann.branch("beside");
    let open = desk.host.everywhere();
    let variants: Vec<_> = open.documents.iter().map(|own| own.variant).collect();
    assert_eq!(variants, [VariantId::MAIN, branch]);
    assert_eq!(
        (open.shown, open.project),
        (VariantId::MAIN, desk.host.project_turn())
    );
    assert!(open.awaited.is_empty());
    let job = desk
        .host
        .order_job_about(open.project, order(), None)
        .unwrap();
    desk.host.open(opened(film())).unwrap();
    assert_eq!(job.ending(), Some(&Ending::Outdated));
    let refusal = desk
        .host
        .order_job_about(open.project, order(), None)
        .unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
}

/// Снимок сняли, а ветку с тех пор убрали: считать для неё уже нечего, и исполнителю такая работа не достаётся.
#[test]
fn nothing_is_ordered_about_a_removed_branch() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let branch = ann.branch("beside");
    let project = desk.host.project_turn();
    let about = |variant| JobOrder {
        input: Some(JobInput {
            variant,
            revision: Revision(1),
        }),
        ..order()
    };
    assert!(
        desk.host
            .order_job_about(project, about(branch), None)
            .is_ok()
    );
    ann.drop_branch("gone", branch).unwrap();
    let refused = desk.host.order_job_about(project, about(branch), None);
    assert_eq!(refused.unwrap_err().code, RefusalCode::NotFound);
    assert!(desk.host.start_next_job(&[STUDY]).is_none());
    let main = desk.host.order_job_about(project, about(MAIN), None);
    assert!(main.is_ok(), "главная на месте");
}

/// Чем кончилась своя работа, знают и тогда, когда список кончившихся её уже вытеснил. Спроси список — и неудача выглядела бы тем, чего ещё не пробовали.
#[test]
fn an_ending_outlives_the_list_of_the_finished() {
    let mut few = settings();
    few.hub.jobs.finished_kept = 1;
    let desk = Desk::with(film(), few, std::sync::Arc::new(NothingHere));
    let project = desk.host.project_turn();
    let ends = |outcome: Outcome| {
        let own = desk.host.order_job_about(project, order(), None).unwrap();
        let run = desk.host.start_job(own.id()).unwrap();
        let current = run.versions().clone();
        let _ = desk.host.finish_job(run, outcome, &current);
        own
    };
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::JOB_SILENT);
    let failed = ends(Outcome::Failed(refusal.clone()));
    for _ in 0..3 {
        assert_eq!(ends(Outcome::Done(None)).ending(), Some(&Ending::Done));
    }
    let listed = desk.session.job(desk.window, failed.id());
    assert_eq!(listed.unwrap_err().code, RefusalCode::OutcomeUnknown);
    assert_eq!(failed.ending(), Some(&Ending::Failed(refusal)));
}

/// Очередь полна, и заказ не взяли. Место в ней появляется, когда чью-то работу взяли в руки, а до её конца могут пройти часы: звонят сразу.
#[test]
fn a_free_place_in_the_queue_is_told() {
    let desk = Desk::new();
    let project = desk.host.project_turn();
    let order_one = || desk.host.order_job_about(project, order(), None);
    let mut waiting = 0;
    let refusal = loop {
        match order_one() {
            Ok(_) => waiting += 1,
            Err(refusal) => break refusal,
        }
        assert!(waiting < 1_000, "предела у очереди нет");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::JOB_QUEUE_FULL));
    let mut ear = desk.host.ear_for_followers();
    assert!(!ear.has_news());
    let first = desk.host.start_next_job(&[STUDY]).unwrap();
    assert!(ear.has_news(), "место есть, а об этом никто не сказал");
    order_one().unwrap();
    // Отказов с тех пор не было — и звонить не о чем.
    let _second = desk.host.start_next_job(&[STUDY]).unwrap();
    assert!(!ear.has_news());
    drop(first);
}

/// Своё программа отзывает, что бы с ним ни было: стоит в очереди, считается или кончилось. Заказанного клиентом так не остановить.
#[test]
fn a_program_recalls_only_its_own() {
    let desk = Desk::acting(std::sync::Arc::new(common::program::Orders));
    let project = desk.host.project_turn();
    let waiting = desk.host.order_job_about(project, order(), None).unwrap();
    assert_eq!(waiting.ending(), None);
    desk.host.recall_job(waiting.id());
    assert_eq!(waiting.ending(), Some(&Ending::Cancelled));
    let going = desk.host.order_job_about(project, order(), None).unwrap();
    let run = desk.host.start_job(going.id()).unwrap();
    desk.host.recall_job(going.id());
    assert!(run.should_stop());
    let _ = desk
        .host
        .finish_job(run, Outcome::Stopped, &InputVersions::new());
    assert_eq!(going.ending(), Some(&Ending::Cancelled));
    desk.host.recall_job(going.id());

    let ann: Client = desk.editor("ann");
    let foreign = ordered_by(&ann);
    desk.host.recall_job(foreign);
    let state = ann.session.job(ann.link, foreign).unwrap().state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    desk.clock.pass(Duration::from_secs(1).as_secs());
}

/// Работа, которую заказал клиент.
fn ordered_by(client: &Client) -> JobId {
    let input = common::program::order(Priority::Interactive, &[]);
    let told = client.act("job", common::program::ORDER, input).unwrap();
    JobId(told["job"].as_u64().unwrap())
}
