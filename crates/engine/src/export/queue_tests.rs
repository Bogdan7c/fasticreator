//! Очередь экспортов: порядок, отмена, повтор и заказы, до которых ещё не дошло.
use super::super::request::tests::{demo, request};
use super::{fake::FakeRunner, *};
use crate::test_support::DirectEdits;

fn shelves() -> Shelves {
    Shelves::within(std::env::temp_dir())
}

fn queue() -> (ExportQueue, FakeRunner) {
    let runner = FakeRunner::default();
    (ExportQueue::alone(Box::new(runner.clone()), 100), runner)
}

/// Повтор, до которого очередь ядра уже дошла.
fn repeat(queue: &mut ExportQueue, id: ExportJobId) -> Result<(), NotEnlisted> {
    let snapshot = queue.repeatable(id).ok_or(NotEnlisted::Gone)?;
    let attempt = queue.enlist_again(id, snapshot)?;
    assert!(queue.call(&attempt));
    Ok(())
}

#[test]
fn exports_run_one_by_one_with_the_montage_of_their_own_moment() {
    let (mut queue, runner) = queue();
    let first = demo();
    let mut second = first.clone();
    second.add_marker(crate::model::time::Time::ZERO).unwrap();
    queue
        .submit(
            request(&first, "/tmp/a.mp4"),
            &first,
            FilmStyle::default(),
            &shelves(),
        )
        .unwrap();
    queue
        .submit(
            request(&first, "/tmp/b.mp4"),
            &second,
            FilmStyle::default(),
            &shelves(),
        )
        .unwrap();
    assert_eq!(queue.poll(), []);
    assert_eq!(runner.script().started.len(), 1, "второй ждёт первого");
    runner.send(RunEvent::Progress(0.5));
    assert_eq!(queue.poll(), []);
    assert_eq!(
        *queue.jobs()[0].phase(),
        ExportPhase::Running { progress: 0.5 }
    );
    runner.send(RunEvent::Finished);
    let file = "a.mp4".to_owned();
    assert_eq!(
        queue.poll(),
        [ExportNews::Finished {
            file,
            unimproved: Vec::new(),
            late_cancel: LateCancel::NotAsked
        }]
    );
    let started = &runner.script().started;
    assert_eq!(
        [started[0].project(), started[1].project()],
        [&first, &second]
    );
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
}

/// Отменили, а файл уже на месте: он готов, и это правда — и для окна, и для того, кто следит за попыткой.
#[test]
fn a_file_written_before_the_cancel_arrived_is_a_success() {
    let (mut queue, runner) = queue();
    let project = demo();
    let request = request(&project, "/tmp/a.mp4");
    let begun = queue.submit_watched(request, &project, FilmStyle::default(), &shelves());
    let (id, attempt) = begun.unwrap();
    queue.poll();
    queue.cancel(id);
    assert_eq!(attempt.phase(), ExportPhase::Cancelling);
    runner.send(RunEvent::Finished);
    let file = "a.mp4".to_owned();
    assert_eq!(
        queue.poll(),
        [ExportNews::Finished {
            file,
            unimproved: Vec::new(),
            late_cancel: LateCancel::Written
        }]
    );
    assert_eq!(attempt.phase(), ExportPhase::Succeeded);
    assert_eq!(queue.jobs()[0].late_cancel(), LateCancel::Written);
    queue.cancel(id);
    queue.cancel_attempt(&attempt);
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
}

/// Отмену нажали в миг готовности: строка уже успешна, а человек всё равно слышит, что опоздал, и пропал ли прежний файл. Это
/// верно и когда об успехе уже рассказали, и когда ещё нет.
#[test]
fn a_cancel_pressed_as_the_video_became_ready_is_answered() {
    for (is_replaced, is_told) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut queue, runner) = queue();
        let project = demo();
        let request = request(&project, "/tmp/a.mp4");
        let begun = queue.submit_watched(request, &project, FilmStyle::default(), &shelves());
        let (id, _) = begun.unwrap();
        queue.poll();
        if is_replaced {
            runner.send(RunEvent::Replaced);
        }
        runner.send(RunEvent::Finished);
        queue.advance();
        if is_told {
            queue.take_news();
        }
        queue.cancel(id);
        let late_cancel = if is_replaced {
            LateCancel::Replaced
        } else {
            LateCancel::Written
        };
        let file = "a.mp4".to_owned();
        let news = ExportNews::Finished {
            file,
            unimproved: Vec::new(),
            late_cancel,
        };
        assert_eq!(
            queue.poll(),
            [news],
            "заменён {is_replaced}, рассказано {is_told}"
        );
        assert_eq!(queue.jobs()[0].late_cancel(), late_cancel);
        // Второе нажатие нового не говорит.
        queue.cancel(id);
        assert_eq!(queue.poll(), []);
    }
}

/// Остановить решил сторож, а не человек: об опоздавшей отмене не говорят.
#[test]
fn a_video_the_watchdog_gave_up_on_is_not_called_a_late_cancel() {
    let (mut queue, runner) = queue();
    let project = demo();
    let request = request(&project, "/tmp/a.mp4");
    let begun = queue.submit_watched(request, &project, FilmStyle::default(), &shelves());
    let (_, attempt) = begun.unwrap();
    queue.poll();
    queue.give_up(&attempt);
    assert_eq!(attempt.phase(), ExportPhase::Cancelling);
    runner.send(RunEvent::Replaced);
    runner.send(RunEvent::Finished);
    let file = "a.mp4".to_owned();
    assert_eq!(
        queue.poll(),
        [ExportNews::Finished {
            file,
            unimproved: Vec::new(),
            late_cancel: LateCancel::NotAsked
        }]
    );
}

#[test]
fn cancel_waits_for_the_runner_and_ignores_late_progress() {
    let (mut queue, runner) = queue();
    let project = demo();
    let id = queue
        .submit(
            request(&project, "/tmp/a.mp4"),
            &project,
            FilmStyle::default(),
            &shelves(),
        )
        .unwrap();
    let waiting = queue
        .submit(
            request(&project, "/tmp/b.mp4"),
            &project,
            FilmStyle::default(),
            &shelves(),
        )
        .unwrap();
    queue.poll();
    queue.cancel(waiting);
    assert_eq!(*queue.jobs()[1].phase(), ExportPhase::Cancelled);
    assert_eq!(
        runner.script().cancelled,
        0,
        "ждущая задача чужую не трогает"
    );
    queue.cancel(id);
    queue.cancel(id);
    assert_eq!(runner.script().cancelled, 1);
    runner.send(RunEvent::Progress(0.9));
    queue.poll();
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelling);
    runner.send(RunEvent::Cancelled);
    queue.poll();
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelled);
    assert!(!queue.has_work());
    repeat(&mut queue, id).unwrap();
    queue.poll();
    assert_eq!(runner.script().started.len(), 2);
}

#[test]
fn two_unfinished_exports_never_share_a_file() {
    let (mut queue, _runner) = queue();
    let project = demo();
    let mut submit = || {
        queue.submit(
            request(&project, "/tmp/a.mp4"),
            &project,
            FilmStyle::default(),
            &shelves(),
        )
    };
    let first = submit().unwrap();
    assert_eq!(submit(), Err(ExportValidationError::AlreadyExporting));
    queue.cancel(first);
    queue
        .submit(
            request(&project, "/tmp/a.mp4"),
            &project,
            FilmStyle::default(),
            &shelves(),
        )
        .unwrap();
    let refused = repeat(&mut queue, first);
    assert_eq!(refused, Err(NotEnlisted::SameFile));
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelled);
}

#[test]
fn refused_start_is_a_failure_and_the_next_job_still_runs() {
    let (mut queue, runner) = queue();
    let project = demo();
    runner.script().refusal = Some("no memory".into());
    for name in ["/tmp/a.mp4", "/tmp/b.mp4"] {
        queue
            .submit(
                request(&project, name),
                &project,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
    }
    let (file, reason) = ("a.mp4".to_owned(), "no memory".to_owned().into());
    assert_eq!(queue.poll(), [ExportNews::Failed { file, reason }]);
    assert_eq!(
        *queue.jobs()[1].phase(),
        ExportPhase::Running { progress: 0.0 }
    );
}
/// Законченные держат снимки проектов, поэтому их помнят не больше, чем велено. Идущего и ждущего предел не касается.
#[test]
fn finished_exports_do_not_keep_their_projects_forever() {
    let runner = FakeRunner::default();
    let mut queue = ExportQueue::alone(Box::new(runner.clone()), 2);
    let project = demo();
    for number in 0..6 {
        let request = request(&project, &format!("/tmp/{number}.mp4"));
        let style = FilmStyle::default();
        queue.submit(request, &project, style, &shelves()).unwrap();
    }
    queue.advance();
    for _ in 0..4 {
        runner.send(RunEvent::Finished);
        queue.advance();
    }
    let left: Vec<String> = queue
        .jobs()
        .iter()
        .map(|job| file_label(job.snapshot().request()))
        .collect();
    assert_eq!(left, ["2.mp4", "3.mp4", "4.mp4", "5.mp4"]);
    // Итоги к этому пределу отношения не имеют: снимка в них нет, а о сорвавшемся видео человек узнаёт, даже если строки о нём уже не помнят.
    assert_eq!(queue.poll().len(), 4);
}

/// Попытка провалилась, человек запустил задачу снова. Тот, кто заказал первую, узнаёт о провале, а не о чужом успехе, и
/// отменить чужую не может.
#[test]
fn a_retry_does_not_change_the_fate_of_the_former_attempt() {
    let (mut queue, runner) = queue();
    let project = demo();
    let request = request(&project, "/tmp/a.mp4");
    let style = FilmStyle::default();
    let begun = queue.submit_watched(request, &project, style, &shelves());
    let (id, first) = begun.unwrap();
    queue.poll();
    runner.send(RunEvent::Failed("no memory".to_owned().into()));
    queue.poll();
    repeat(&mut queue, id).unwrap();
    queue.poll();
    let failed = ExportPhase::Failed("no memory".to_owned().into());
    assert_eq!(first.phase(), failed);
    queue.cancel_attempt(&first);
    assert_eq!(runner.script().cancelled, 0, "остановили чужую попытку");
    runner.send(RunEvent::Finished);
    queue.poll();
    assert_eq!(first.phase(), failed);
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
}

/// Снимок видео в файл с этим именем.
fn film(name: &str) -> Arc<ExportSnapshot> {
    let project = demo();
    let request = request(&project, name);
    let style = FilmStyle::default();
    Arc::new(ExportSnapshot::new(request, project, style, &shelves()))
}

fn phases(queue: &ExportQueue) -> Vec<ExportPhase> {
    let jobs = queue.jobs().iter();
    jobs.map(|job| job.phase().clone()).collect()
}

/// Заказанное видно в списке сразу, а начинают его, только когда до него дошла очередь ядра. Пропал заказ — строки нет.
#[test]
fn an_awaited_video_does_not_start_and_goes_with_its_order() {
    let (mut queue, runner) = queue();
    let begun = queue.enlist(vec![film("/tmp/a.mp4"), film("/tmp/b.mp4")]);
    let begun = begun.unwrap();
    assert_eq!(queue.poll(), []);
    assert_eq!(phases(&queue), [ExportPhase::Queued, ExportPhase::Queued]);
    assert!(runner.script().started.is_empty());
    assert!(queue.has_work());
    assert!(queue.call(&begun[1].1));
    queue.poll();
    assert_eq!(runner.script().started.len(), 1, "зовут не по списку");
    queue.withdraw(&begun[0].1);
    // Начатое отзывом заказа не вынуть: для этого есть отмена.
    queue.withdraw(&begun[1].1);
    assert_eq!(phases(&queue), [ExportPhase::Running { progress: 0.0 }]);
}

/// Ждущее отменил человек: строка остаётся, чтобы её можно было повторить, а очередь ядра её уже не начнёт.
#[test]
fn a_cancelled_awaited_video_stays_listed() {
    let (mut queue, runner) = queue();
    let begun = queue.enlist(vec![film("/tmp/a.mp4")]).unwrap();
    let (id, attempt) = &begun[0];
    queue.cancel(*id);
    assert!(!queue.call(attempt));
    queue.withdraw(attempt);
    queue.poll();
    assert_eq!(phases(&queue), [ExportPhase::Cancelled]);
    assert!(runner.script().started.is_empty());
    assert!(queue.repeatable(*id).is_some());
}

/// Один файл дважды в одном заказе, чужой незаконченный файл — и не записывают ничего.
#[test]
fn an_order_is_listed_whole_or_not_at_all() {
    let (mut queue, _) = queue();
    let twice = vec![film("/tmp/a.mp4"), film("/tmp/b.mp4"), film("/tmp/a.mp4")];
    assert_eq!(queue.enlist(twice).err(), Some(vec![0, 2]));
    assert!(queue.jobs().is_empty());
    queue.enlist(vec![film("/tmp/b.mp4")]).unwrap();
    let same = vec![film("/tmp/a.mp4"), film("/tmp/b.mp4")];
    assert_eq!(queue.enlist(same).err(), Some(vec![1]));
    assert_eq!(queue.jobs().len(), 1);
}

/// Повтор, которого ядро не приняло, оставляет строку прежней: с той же причиной и с той же возможностью повторить.
#[test]
fn a_retry_that_was_not_taken_leaves_the_failure() {
    let (mut queue, runner) = queue();
    let begun = queue.enlist(vec![film("/tmp/a.mp4")]).unwrap();
    let (id, first) = &begun[0];
    queue.call(first);
    queue.poll();
    runner.send(RunEvent::Failed("no memory".to_owned().into()));
    queue.poll();
    let again = queue.enlist_again(*id, film("/tmp/a.mp4")).unwrap();
    assert_eq!(phases(&queue), [ExportPhase::Queued]);
    let twice = queue.enlist_again(*id, film("/tmp/c.mp4"));
    assert_eq!(twice.err(), Some(NotEnlisted::Gone), "она уже ждёт");
    queue.withdraw(&again);
    let failed = ExportPhase::Failed("no memory".to_owned().into());
    assert_eq!(phases(&queue), [failed]);
    assert!(queue.repeatable(*id).is_some());
}

/// Помощника перестали ждать. Он уходит как остановленный, а человеку говорят, что экспорт не удался и почему. Отменённому человеком молчание в
/// вину не ставят.
#[test]
fn a_silent_helper_is_a_failure_and_not_a_cancel() {
    let (mut queue, runner) = queue();
    let silent = ExportPhase::Failed(HelperFailure::Engine(EngineRefusal::HelperSilent));
    for (is_cancelled_first, ends) in [(false, silent), (true, ExportPhase::Cancelled)] {
        let begun = queue.enlist(vec![film("/tmp/a.mp4")]).unwrap();
        let (id, attempt) = &begun[0];
        queue.call(attempt);
        queue.advance();
        if is_cancelled_first {
            queue.cancel(*id);
        }
        queue.give_up(attempt);
        assert_eq!(attempt.phase(), ExportPhase::Cancelling);
        runner.send(RunEvent::Cancelled);
        queue.advance();
        assert_eq!(attempt.phase(), ends);
    }
    assert_eq!(queue.take_news().len(), 1, "об отмене человек знает и сам");
}

fn put(queue: &mut ExportQueue, project: &Project, number: usize) -> ExportJobId {
    let request = request(project, &format!("/tmp/{number}.mp4"));
    let style = FilmStyle::default();
    queue.submit(request, project, style, &shelves()).unwrap()
}

fn lack_of_memory() -> RunEvent {
    RunEvent::Failed("no memory".to_owned().into())
}

fn listed(queue: &ExportQueue) -> Vec<ExportJobId> {
    queue.jobs().iter().map(ExportJob::id).collect()
}

/// Сорвавшееся и отменённое из списка не пропадают, пока человек их не увидел: иначе о них не узнать и не повторить. Предел действует на увиденное, а готовое место уступает сразу.
#[test]
fn what_nobody_has_seen_stays_in_the_list() {
    let runner = FakeRunner::default();
    let mut queue = ExportQueue::alone(Box::new(runner.clone()), 1);
    let project = demo();
    let jobs: Vec<_> = (0..5).map(|own| put(&mut queue, &project, own)).collect();
    queue.advance();
    for event in [lack_of_memory(), RunEvent::Finished, RunEvent::Finished] {
        runner.send(event);
        queue.advance();
    }
    queue.cancel(jobs[3]);
    runner.send(RunEvent::Cancelled);
    queue.advance();
    queue.cancel(jobs[4]);
    runner.send(RunEvent::Cancelled);
    queue.advance();
    let unseen = [jobs[0], jobs[3], jobs[4]];
    assert!(unseen.iter().all(|own| listed(&queue).contains(own)));
    assert!(
        queue.repeatable(jobs[3]).is_some(),
        "отменённое не повторить"
    );
    // Увиденное держится, пока его не больше, чем велено.
    queue.saw(jobs[3]);
    assert_eq!(listed(&queue), unseen);
    queue.saw(jobs[4]);
    assert_eq!(listed(&queue), [jobs[0], jobs[4]]);
}

/// Человек не заглядывал в список целую вечность. Дальше предела неувиденное не копят, но сперва расстаются с увиденным, а о каждой забытой строке говорят.
#[test]
fn a_forgotten_row_is_not_forgotten_silently() {
    let runner = FakeRunner::default();
    let mut queue = ExportQueue::alone(Box::new(runner.clone()), 5);
    let project = demo();
    let fail = |queue: &mut ExportQueue, number| {
        let job = put(queue, &project, number);
        queue.advance();
        runner.send(lack_of_memory());
        queue.advance();
        job
    };
    let seen = fail(&mut queue, 0);
    queue.saw(seen);
    let unseen: Vec<_> = (1..FINISHED_AT_MOST)
        .map(|own| fail(&mut queue, own))
        .collect();
    assert!(listed(&queue).contains(&seen), "места ещё хватает");
    let last = fail(&mut queue, FINISHED_AT_MOST);
    assert!(!listed(&queue).contains(&seen), "увиденное уходит первым");
    assert_eq!(listed(&queue).len(), FINISHED_AT_MOST);
    queue.take_news();
    let next = fail(&mut queue, FINISHED_AT_MOST + 1);
    let left = listed(&queue);
    assert!(!left.contains(&unseen[0]) && left.contains(&last) && left.contains(&next));
    let told = queue.take_news();
    assert_eq!(told[1], (unseen[0], ExportNews::Forgotten));
    assert_eq!(told.len(), 2);
}
