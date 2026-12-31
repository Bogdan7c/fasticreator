//! Работы, которые программа заводит сама: готовят впрок, и после каждой перемены решают заново, чего не хватает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, clips, fade, film, mark, opened};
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
    let job = desk.host.order_job_about(project, order()).unwrap();
    let run = desk.host.start_job(job).unwrap();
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
    let job = desk.host.order_job_about(open.project, order()).unwrap();
    desk.host.open(opened(film())).unwrap();
    assert!(desk.host.job_state(job).unwrap().is_over());
    let refusal = desk
        .host
        .order_job_about(open.project, order())
        .unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
}

/// Своё программа отзывает, что бы с ним ни было: стоит в очереди, считается или кончилось. Заказанного клиентом так не остановить.
#[test]
fn a_program_recalls_only_its_own() {
    let desk = Desk::acting(std::sync::Arc::new(common::program::Orders));
    let project = desk.host.project_turn();
    let waiting = desk.host.order_job_about(project, order()).unwrap();
    desk.host.recall_job(waiting);
    assert_eq!(desk.host.job_state(waiting), Some(JobState::Cancelled));
    let going = desk.host.order_job_about(project, order()).unwrap();
    let run = desk.host.start_job(going).unwrap();
    desk.host.recall_job(going);
    assert!(run.should_stop());
    let _ = desk
        .host
        .finish_job(run, Outcome::Stopped, &InputVersions::new());
    assert_eq!(desk.host.job_state(going), Some(JobState::Cancelled));
    desk.host.recall_job(going);

    let ann: Client = desk.editor("ann");
    let foreign = ordered_by(&ann);
    desk.host.recall_job(foreign);
    let state = desk.host.job_state(foreign).unwrap();
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    desk.clock.pass(Duration::from_secs(1).as_secs());
}

/// Работа, которую заказал клиент.
fn ordered_by(client: &Client) -> JobId {
    let input = common::program::order(Priority::Interactive, &[]);
    let told = client.act("job", common::program::ORDER, input).unwrap();
    JobId(told["job"].as_u64().unwrap())
}
