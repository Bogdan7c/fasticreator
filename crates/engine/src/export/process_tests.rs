//! Связь с помощником. Вместо него сценарии оболочки: видеокарта не нужна.
use super::super::queue::{ExportNews, ExportPhase, ExportQueue, LateCancel};
use super::super::request::{
    ExportRequest,
    tests::{demo, request},
};
use super::*;
use crate::{
    cache_kind::CacheKind,
    cache_making::{CacheTask, Shelved},
    export::ExportDesk,
    helper_channel::{HelperFailure, Unimproved, to_line},
    refusal::EngineRefusal,
};
use color::Profile;
use media_engine::{
    films::{FilmFormat, FilmStyle},
    steady::EdgePart,
};
use std::{path::Path, sync::Mutex};

/// Помощник, который прочитал задание и дальше ведёт себя по сценарию.
fn queue(script: &str) -> ExportQueue {
    let script = format!("read -r task\n{script}");
    ExportQueue::alone(
        Box::new(HelperProcess {
            program: "sh".into(),
            arguments: vec!["-c".into(), script.into()],
            wake: Arc::new(|| {}),
            cancel_patience: Duration::from_millis(200),
        }),
        100,
    )
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("fasticreator-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn submit(queue: &mut ExportQueue, output: &Path) {
    let project = demo();
    let request = request(&project, output.to_str().unwrap());
    let shelves = crate::shelves::Shelves::within(std::env::temp_dir());
    queue
        .submit(request, &project, FilmStyle::default(), &shelves)
        .unwrap();
}

fn wait(queue: &mut ExportQueue, done: impl Fn(&ExportPhase) -> bool) -> Vec<ExportNews> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut news = Vec::new();
    while !done(queue.jobs()[0].phase()) {
        assert!(Instant::now() < deadline, "{:?}", queue.jobs()[0].phase());
        news.extend(queue.poll());
        std::thread::sleep(Duration::from_millis(2));
    }
    news
}

#[test]
fn helper_receives_the_whole_task_and_its_words_reach_the_queue() {
    let folder = folder("export-task");
    let copy = folder.join("task.json");
    let mut queue = queue(&format!(
        r#"printf '%s' "$task" > {}
        echo 'слова драйвера'
        echo '{{"progress":0.25}}'
        echo '"finished"'"#,
        copy.display()
    ));
    submit(&mut queue, &folder.join("movie.mp4"));
    let news = wait(&mut queue, |phase| *phase == ExportPhase::Succeeded);
    let file = "movie.mp4".to_owned();
    assert_eq!(
        news,
        [ExportNews::Finished {
            file,
            unimproved: Vec::new(),
            late_cancel: LateCancel::NotAsked
        }]
    );
    let task: ExportTask = serde_json::from_slice(&std::fs::read(copy).unwrap()).unwrap();
    assert_eq!(task.montage().unwrap(), demo());
    assert_eq!(task.output, folder.join("movie.mp4"));
    assert_eq!((task.width, task.height), (1920, 1080));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Помощник назвал клипы, которые улучшить не вышло. Файл готов, а рядом с ним помнят и о них. Повтор начинает с чистого листа.
#[test]
fn clips_left_unimproved_are_told_with_the_ready_file() {
    let folder = folder("export-unimproved");
    let told =
        r#"{"unimproved":[{"clip":7,"name":"Отпуск","lacks":["clean-footage","smooth-frames"]}]}"#;
    let mut queue = queue(&format!("echo '{told}'\necho '\"finished\"'"));
    submit(&mut queue, &folder.join("movie.mp4"));
    let news = wait(&mut queue, |phase| *phase == ExportPhase::Succeeded);
    let unimproved = vec![Unimproved {
        clip: 7,
        name: "Отпуск".to_owned(),
        lacks: vec![CacheKind::CleanFootage, CacheKind::SmoothFrames],
        is_from_former_video: false,
    }];
    assert_eq!(queue.jobs()[0].unimproved(), unimproved);
    let file = "movie.mp4".to_owned();
    let late_cancel = LateCancel::NotAsked;
    assert_eq!(
        news,
        [ExportNews::Finished {
            file,
            unimproved,
            late_cancel
        }]
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// Помощник пополнил общую полку, и об этом узнают все, кто по ней рисует, — даже если самого видео не вышло.
#[test]
fn what_the_helper_shelved_is_told_to_everyone() {
    let folder = folder("export-shelved");
    let part = EdgePart {
        source: "/clips/a b.mov".into(),
        profile: Some(Profile::SLog3),
        number: 7,
    };
    let edges = CacheTask::edges(&part, FilmStyle::default());
    let shelved = [
        &edges,
        &CacheTask::Trial {
            format: FilmFormat::Hevc,
        },
    ]
    .into_iter()
    .filter_map(CacheTask::fills)
    .collect::<Vec<_>>();
    assert_eq!(shelved, [Shelved::Edges(part)]);
    let told = to_line(&HelperMessage::Shelved(Box::new(shelved[0].clone()))).unwrap();
    let runner = HelperProcess {
        program: "sh".into(),
        arguments: vec![
            "-c".into(),
            format!("read -r task\necho '{}'\necho '\"cancelled\"'", told.trim()).into(),
        ],
        wake: Arc::new(|| {}),
        cancel_patience: Duration::from_millis(200),
    };
    let desk = ExportDesk::alone(Box::new(runner), 100);
    let heard = Arc::<Mutex<Vec<Shelved>>>::default();
    desk.tells_of_shelved({
        let heard = Arc::clone(&heard);
        move |own| heard.lock().unwrap().push(own.clone())
    });
    submit(&mut desk.queue(), &folder.join("movie.mp4"));
    let deadline = Instant::now() + Duration::from_secs(20);
    while desk.queue().has_work() {
        assert!(Instant::now() < deadline);
        desk.advance();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(*heard.lock().unwrap(), shelved);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Не проверка, а половина замера `tools/budgets`: пишет задание, с которым редактор позвал бы помощника вывести этот проект целиком.
/// Самого помощника потом зовёт замер, готовой программой.
///
/// `FASTICREATOR_COST_PROJECT=<проект> FASTICREATOR_COST_FILM=<ролик> FASTICREATOR_COST_TASK=<куда задание>`.
#[test]
#[ignore = "замер, а не проверка"]
fn export_task_for_a_measurement() {
    let named = |name: &str| PathBuf::from(std::env::var(name).unwrap());
    let project = std::fs::read(named("FASTICREATOR_COST_PROJECT")).unwrap();
    let project = crate::project_file::decode(&project).unwrap();
    let task = named("FASTICREATOR_COST_TASK");
    let script = format!(
        r#"printf '%s' "$task" > '{}'; echo '"finished"'"#,
        task.display()
    );
    let mut queue = queue(&script);
    let settings = project.settings();
    let request = ExportRequest {
        frame_size: settings.frame_size(),
        frame_rate: settings.frame_rate(),
        ..request(&project, named("FASTICREATOR_COST_FILM").to_str().unwrap())
    };
    let shelves = crate::shelves::Shelves::within(std::env::temp_dir());
    queue
        .submit(request, &project, FilmStyle::default(), &shelves)
        .unwrap();
    wait(&mut queue, |phase| *phase == ExportPhase::Succeeded);
}

#[test]
fn a_refusal_reaches_the_queue_as_a_code_or_as_the_words_of_the_helper() {
    let folder = folder("export-refusal");
    let refusal = EngineRefusal::NoSound {
        file: "intro.mov".to_owned(),
    };
    for (line, expected) in [
        (
            r#"{"failed":{"engine":{"no_sound":{"file":"intro.mov"}}}}"#,
            HelperFailure::Engine(refusal),
        ),
        (
            r#"{"failed":{"engine":"physics"}}"#,
            HelperFailure::Engine(EngineRefusal::Physics),
        ),
        (
            r#"{"failed":{"missing_files":["intro.mov","song.mp3"]}}"#,
            HelperFailure::MissingFiles(vec!["intro.mov".to_owned(), "song.mp3".to_owned()]),
        ),
        (
            r#"{"failed":"The export range is wrong"}"#,
            HelperFailure::Told("The export range is wrong".to_owned()),
        ),
    ] {
        let mut queue = queue(&format!("echo '{line}'"));
        submit(&mut queue, &folder.join("movie.mp4"));
        let news = wait(&mut queue, |phase| matches!(phase, ExportPhase::Failed(_)));
        let file = "movie.mp4".to_owned();
        let reason = expected;
        assert_eq!(news, [ExportNews::Failed { file, reason }]);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Имя временного файла у помощников этих проверок.
const DRAFT: &str = ".fasticreator-test.part";

/// Помощник завёл временный файл в папке и рассказал о нём.
fn begins_in(folder: &Path) -> String {
    format!(
        r#"cd {} && echo x > {DRAFT}
        set -- $(stat -c '%d %i' {DRAFT})
        echo "{{\"draft\":{{\"name\":\"{DRAFT}\",\"file\":{{\"device\":$1,\"number\":$2}}}}}}"
        echo '{{"progress":0.5}}'"#,
        folder.display()
    )
}

fn has_begun(phase: &ExportPhase) -> bool {
    matches!(phase, ExportPhase::Running { progress } if *progress > 0.0)
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

/// Папку переименовали посреди записи, на её место поставили другую, и в ней лежит чужой файл под тем же именем. Помощник упал:
/// своё убрано там, где он писал, чужое цело.
#[test]
fn debris_is_removed_from_the_folder_it_was_written_to() {
    let root = folder("export-swapped");
    let (own, moved) = (root.join("own"), root.join("moved"));
    std::fs::create_dir(&own).unwrap();
    let mut queue = queue(&format!("{}\nexec sleep 60", begins_in(&own)));
    submit(&mut queue, &own.join("movie.mp4"));
    wait(&mut queue, has_begun);
    assert_eq!(names(&own), [DRAFT]);
    std::fs::rename(&own, &moved).unwrap();
    std::fs::create_dir(&own).unwrap();
    std::fs::write(own.join(DRAFT), "чужое").unwrap();
    let id = queue.jobs()[0].id();
    queue.cancel(id);
    wait(&mut queue, |phase| *phase == ExportPhase::Cancelled);
    assert_eq!(names(&moved), <[String; 0]>::default());
    assert_eq!(std::fs::read_to_string(own.join(DRAFT)).unwrap(), "чужое");
    std::fs::remove_dir_all(root).unwrap();
}

/// Помощник поставил готовый файл на место, но сказать об этом не успел: упал, или его добили после отмены. Видео есть, и числится
/// оно готовым.
#[test]
fn a_published_file_is_a_success_whatever_happened_next() {
    let folder = folder("export-published");
    let film = folder.join("movie.mp4");
    for (ending, is_cancelled) in [("kill -ABRT $$", false), ("exec sleep 60", true)] {
        let publishes = format!("{}\nmv {DRAFT} movie.mp4", begins_in(&folder));
        let mut queue = queue(&format!(
            "{publishes}\necho '{{\"progress\":1.0}}'\n{ending}"
        ));
        submit(&mut queue, &film);
        if is_cancelled {
            wait(
                &mut queue,
                |phase| matches!(phase, ExportPhase::Running { progress } if *progress == 1.0),
            );
            let id = queue.jobs()[0].id();
            queue.cancel(id);
        }
        let news = wait(&mut queue, |phase| *phase == ExportPhase::Succeeded);
        let file = "movie.mp4".to_owned();
        let late_cancel = if is_cancelled {
            LateCancel::Written
        } else {
            LateCancel::NotAsked
        };
        assert_eq!(
            news,
            [ExportNews::Finished {
                file,
                unimproved: Vec::new(),
                late_cancel
            }]
        );
        assert_eq!(names(&folder), ["movie.mp4"]);
        std::fs::remove_file(&film).unwrap();
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Помощник сказал, что поставил файл поверх лежавшего: опоздавшая отмена так и говорит, чем бы ни кончился сам помощник.
#[test]
fn a_replacement_the_helper_reports_reaches_who_cancelled_too_late() {
    let folder = folder("export-replaced");
    let publishes = format!("{}\nmv {DRAFT} movie.mp4", begins_in(&folder));
    let mut queue = queue(&format!(
        "{publishes}\necho '\"replaced\"'\necho '{{\"progress\":1.0}}'\nexec sleep 60"
    ));
    submit(&mut queue, &folder.join("movie.mp4"));
    wait(
        &mut queue,
        |phase| matches!(phase, ExportPhase::Running { progress } if *progress == 1.0),
    );
    let id = queue.jobs()[0].id();
    queue.cancel(id);
    wait(&mut queue, |phase| *phase == ExportPhase::Succeeded);
    assert_eq!(queue.jobs()[0].late_cancel(), LateCancel::Replaced);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn crashed_helper_is_a_failure_and_leaves_no_debris() {
    let folder = folder("export-crash");
    // Так же падает настоящий помощник: драйвер обрывает его посреди записи.
    let mut queue = queue(&format!("{}\nkill -ABRT $$", begins_in(&folder)));
    submit(&mut queue, &folder.join("movie.mp4"));
    let news = wait(&mut queue, |phase| matches!(phase, ExportPhase::Failed(_)));
    let [ExportNews::Failed { reason, .. }] = &news[..] else {
        panic!("{news:?}");
    };
    let HelperFailure::Told(reason) = reason else {
        panic!("{reason:?}");
    };
    assert!(reason.contains("signal: 6"), "{reason}");
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        0,
        "остался обломок"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// Следящий поток умер посреди записи и итога не скажет никогда. Работа кончается названной причиной, а не тишиной, помощник не остаётся жить, и очередь идёт дальше.
#[test]
fn a_lost_watcher_ends_the_export_with_a_reason_and_the_queue_goes_on() {
    let folder = folder("export-lost-watcher");
    let script = "read -r task\necho '{\"progress\":0.5}'\nexec sleep 60";
    let mut queue = ExportQueue::alone(
        Box::new(HelperProcess {
            program: "sh".into(),
            arguments: vec!["-c".into(), script.into()],
            // Так следящий поток и падает: внутри чужого звонка окну.
            wake: Arc::new(|| panic!("будить некого")),
            cancel_patience: Duration::from_millis(200),
        }),
        100,
    );
    submit(&mut queue, &folder.join("first.mp4"));
    submit(&mut queue, &folder.join("second.mp4"));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut news = Vec::new();
    let is_over = |phase: &ExportPhase| matches!(phase, ExportPhase::Failed(_));
    while !queue.jobs().iter().all(|job| is_over(job.phase())) {
        let phases: Vec<_> = queue.jobs().iter().map(|job| job.phase().clone()).collect();
        assert!(Instant::now() < deadline, "очередь встала: {phases:?}");
        news.extend(queue.poll());
        std::thread::sleep(Duration::from_millis(2));
    }
    let reasons = news.iter().filter_map(|news| match news {
        ExportNews::Failed { reason, .. } => Some(format!("{reason:?}")),
        _ => None,
    });
    let reasons: Vec<String> = reasons.collect();
    assert_eq!(reasons.len(), 2, "{news:?}");
    assert!(
        reasons.iter().all(|reason| reason.contains("lost contact")),
        "{reasons:?}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// Тот же мёртвый следящий поток после просьбы остановиться: это отмена, а не ошибка.
#[test]
fn a_lost_watcher_of_a_cancelled_export_ends_as_cancelled() {
    let folder = folder("export-lost-cancelled");
    let script = "read -r task\necho '{\"progress\":0.5}'\nexec sleep 60";
    let mut queue = ExportQueue::alone(
        Box::new(HelperProcess {
            program: "sh".into(),
            arguments: vec!["-c".into(), script.into()],
            wake: Arc::new(|| panic!("будить некого")),
            cancel_patience: Duration::from_millis(200),
        }),
        100,
    );
    submit(&mut queue, &folder.join("movie.mp4"));
    let id = queue.jobs()[0].id();
    queue.cancel(id);
    wait(&mut queue, |phase| *phase == ExportPhase::Cancelled);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cancel_closes_the_channel_and_waits_for_the_answer() {
    let folder = folder("export-cancel");
    let mut queue = queue(r#"echo '{"progress":0.1}'; cat; echo '"cancelled"'"#);
    submit(&mut queue, &folder.join("movie.mp4"));
    wait(
        &mut queue,
        |phase| matches!(phase, ExportPhase::Running { progress } if *progress > 0.0),
    );
    let id = queue.jobs()[0].id();
    queue.cancel(id);
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelling);
    let news = wait(&mut queue, |phase| *phase == ExportPhase::Cancelled);
    assert_eq!(news, []);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Отменили, пока канал был в руках у того, кто передаёт задание, — хоть в самую последнюю минуту. Помощник узнаёт об этом сразу, а
/// не когда выйдет срок и его добьют.
#[test]
fn a_cancel_during_the_hand_over_closes_the_channel() {
    // Читает, пока канал не закроют, и выходит сам.
    let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
    let input = child.stdin.take();
    let link = Link {
        child: Mutex::new(child),
        talk: Mutex::new(Talk {
            input,
            is_cancelled: false,
        }),
    };
    let input = link.take_input().unwrap();
    link.cancel();
    link.return_input(input);
    let until = Instant::now() + Duration::from_secs(10);
    while lock(&link.child).try_wait().unwrap().is_none() {
        if Instant::now() > until {
            lock(&link.child).kill().unwrap();
            panic!("канал остался открытым");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(link.is_cancelled() && link.take_input().is_none());
}

#[test]
fn hung_helper_is_killed_after_cancel_wherever_it_hangs() {
    let folder = folder("export-hung");
    // Первый не слышит отмену, второй уже закрыл вывод, но не выходит.
    for script in ["exec sleep 60", "exec >&-\nexec sleep 60"] {
        let mut queue = queue(script);
        submit(&mut queue, &folder.join("movie.mp4"));
        queue.poll();
        // Второму нужно время, чтобы дойти до зависания.
        std::thread::sleep(Duration::from_millis(100));
        let id = queue.jobs()[0].id();
        queue.cancel(id);
        wait(&mut queue, |phase| *phase == ExportPhase::Cancelled);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Программу заканчивает система. Зависшего помощника останавливают за отпущенный срок, а не за обычный, и ждущий экспорт уже не
/// начинается.
#[test]
fn nothing_outlives_a_program_that_is_told_to_end() {
    let folder = folder("export-ending");
    let runner = HelperProcess {
        program: "sh".into(),
        arguments: vec!["-c".into(), "exec sleep 60".into()],
        wake: Arc::new(|| {}),
        cancel_patience: Duration::from_secs(60),
    };
    let mut queue = ExportQueue::alone(Box::new(runner), 100);
    submit(&mut queue, &folder.join("movie.mp4"));
    submit(&mut queue, &folder.join("next.mp4"));
    queue.poll();
    let began = std::time::Instant::now();
    queue.stop_all(Duration::from_millis(100));
    wait(&mut queue, |phase| *phase == ExportPhase::Cancelled);
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(!queue.has_work());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn missing_program_is_reported_instead_of_waiting_forever() {
    let folder = folder("export-missing");
    let mut queue = ExportQueue::alone(
        Box::new(HelperProcess {
            program: "/nonexistent/fasticreator".into(),
            arguments: Vec::new(),
            wake: Arc::new(|| {}),
            cancel_patience: Duration::from_millis(200),
        }),
        100,
    );
    submit(&mut queue, &folder.join("movie.mp4"));
    assert!(matches!(&queue.poll()[..], [ExportNews::Failed { .. }]));
    assert!(!queue.has_work());
    std::fs::remove_dir_all(folder).unwrap();
}
