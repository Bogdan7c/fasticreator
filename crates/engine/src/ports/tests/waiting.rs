//! Заказ, который ждёт своей очереди: за это время место могли занять, папку подменить, а право — отозвать.
use super::{
    exports::{TO_EXPORT, job_of, refusal_of, target, wait_for_start},
    orders::listed,
    *,
};
use crate::{
    cache_kind::CacheKind,
    export::{ExportPhase, RunEvent, Unimproved},
};
use media_engine::error::EngineError;
use std::{os::unix::fs::symlink, path::PathBuf};

/// Стол, на котором видеоблок занят экспортом окна: заказы программ стоят в очереди ядра.
fn busy() -> Bench {
    let bench = Bench::new(drawn_film());
    let own = json!({ "path": target(&bench, "own.mp4") });
    bench.owner().act("own", "export.video", own).unwrap();
    wait_for_start(&bench, 1);
    bench
}

fn order(bench: &Bench, program: &Program, key: &str, name: &str) -> u64 {
    let input = json!({ "path": target(bench, name) });
    let job = job_of(&program.act(key, "export.video", input).unwrap());
    let is_waiting = |state: &JobState| matches!(state, JobState::Queued { .. });
    program.wait_for_job(job, is_waiting);
    job
}

/// Файла не было, когда просили, а к началу он появился. Чужая работа цела, и помощника ради неё не запускали.
#[test]
fn a_file_that_appeared_while_waiting_is_not_replaced() {
    let bench = busy();
    let program = bench.program("maker", &TO_EXPORT);
    let job = order(&bench, &program, "one", "film.mp4");
    let path = target(&bench, "film.mp4");
    std::fs::write(&path, "чужая работа").unwrap();
    bench.runner.send(RunEvent::Finished);
    assert_eq!(reason(&refusal_of(&program, job)), reasons::FILE_EXISTS);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "чужая работа");
    assert_eq!(bench.runner.script().started.len(), 1, "начали впустую");
}

/// Двое заказали одно и то же имя, пока его не было. Файл достаётся первому, а второй узнаёт об этом сразу, не простояв всю очередь.
#[test]
fn two_programs_do_not_overwrite_each_other() {
    let bench = busy();
    let (ann, bob) = (
        bench.program("ann", &TO_EXPORT),
        bench.program("bob", &TO_EXPORT),
    );
    let first = order(&bench, &ann, "one", "film.mp4");
    let input = json!({ "path": target(&bench, "film.mp4") });
    let refused = bob.act("one", "export.video", input.clone()).unwrap_err();
    assert_eq!(reason(&refused), reasons::EXPORT_SAME_FILE);
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    // Помощник написал файл первого.
    std::fs::write(target(&bench, "film.mp4"), "видео первого").unwrap();
    bench.runner.send(RunEvent::Finished);
    let done = ann.wait_for_job(first, JobState::is_over);
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    let refused = bob.act("two", "export.video", input).unwrap_err();
    assert_eq!(reason(&refused), reasons::FILE_EXISTS);
    assert_eq!(bench.runner.script().started.len(), 2);
}

/// Место заняли, когда видео уже дописывали: отказ приходит от помощника, а программа слышит ту же причину.
#[test]
fn a_place_taken_at_the_last_moment_has_the_same_reason() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let begin = |key: &str, started: usize| {
        let input = json!({ "path": target(&bench, "film.mp4") });
        let job = job_of(&program.act(key, "export.video", input).unwrap());
        wait_for_start(&bench, started);
        job
    };
    let path = PathBuf::from(target(&bench, "film.mp4"));
    let cases = [
        (EngineError::PlaceTaken(path.clone()), reasons::FILE_EXISTS),
        (
            EngineError::FolderChanged(path),
            reasons::EXPORT_FOLDER_CHANGED,
        ),
    ];
    for (number, (error, expected)) in cases.into_iter().enumerate() {
        let job = begin(&format!("try-{number}"), number + 1);
        bench.runner.send(RunEvent::Failed((&error).into()));
        assert_eq!(reason(&refusal_of(&program, job)), expected);
    }
}

/// Разрешённую папку подменили, пока заказ ждал: ссылкой в чужое место или другой папкой под тем же именем.
#[test]
fn a_folder_swapped_while_waiting_gets_nothing() {
    type Swap = fn(&Path, &Path);
    let swaps: [Swap; 2] = [
        |folder, elsewhere| symlink(elsewhere, folder).unwrap(),
        |folder, _| std::fs::create_dir(folder).unwrap(),
    ];
    for swap in swaps {
        let bench = busy();
        let inner = PathBuf::from(target(&bench, "videos"));
        std::fs::create_dir(&inner).unwrap();
        let program = bench.program("maker", &TO_EXPORT);
        let job = order(&bench, &program, "one", "videos/film.mp4");
        let elsewhere = TempDir::new("ports-elsewhere");
        std::fs::rename(&inner, target(&bench, "moved")).unwrap();
        swap(&inner, elsewhere.path());
        bench.runner.send(RunEvent::Finished);
        assert_eq!(
            reason(&refusal_of(&program, job)),
            reasons::EXPORT_FOLDER_CHANGED
        );
        assert_eq!(bench.runner.script().started.len(), 1);
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }
}

/// Право отозвали, пока заказ ждал. Очередь дошла — писать не начинают.
#[test]
fn a_right_revoked_while_waiting_stops_the_order() {
    let bench = busy();
    let program = bench.program("maker", &TO_EXPORT);
    let job = order(&bench, &program, "one", "film.mp4");
    let reading = Grant {
        right: Right::ReadProject,
        decision: Decision::Allow,
        scope: Scope::default(),
    };
    let rights = Rights::read(&DiskFiles, vec![reading]);
    let connector = ConnectorId::new("maker").unwrap();
    bench.host.set_rights(&connector, rights);
    let refusal = refusal_of(&program, job);
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    bench.runner.send(RunEvent::Finished);
    let until = Instant::now() + PATIENCE;
    while bench.desk.queue().has_work() {
        assert!(Instant::now() < until, "экспорт окна не закончился");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Очередь свободна, и поток экспорта успел бы взять следующего.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(bench.runner.script().started.len(), 1);
}

/// Видео уже лежало на месте, когда программа передумала, а владелец отозвал право. Итог — готово: файл есть, и клиент это
/// узнаёт.
#[test]
fn a_video_that_is_already_written_is_done_despite_a_cancel() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    program
        .act("stop", "job.cancel", json!({ "job": job }))
        .unwrap();
    program.wait_for_job(job, |state| matches!(state, JobState::Stopping));
    bench.runner.send(RunEvent::Finished);
    let done = program.wait_for_job(job, JobState::is_over);
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
}

/// Файл вышел, но не всё в нём улучшено: заказчик узнаёт об этом из итога, а имён клипов в нём нет.
#[test]
fn a_video_says_which_clips_were_left_as_filmed() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let left = Unimproved {
        clip: 7,
        name: "Отпуск".to_owned(),
        lacks: vec![CacheKind::CleanFootage, CacheKind::DetailedFootage],
        is_from_former_video: false,
    };
    // А этот вышел со всем, о чём просили, но маска на нём от прежнего видео.
    let former = Unimproved {
        clip: 8,
        name: "Улица".to_owned(),
        lacks: Vec::new(),
        is_from_former_video: true,
    };
    bench.runner.send(RunEvent::Unimproved(vec![left, former]));
    bench.runner.send(RunEvent::Finished);
    let done = program.wait_for_job(job, JobState::is_over);
    let JobState::Done {
        result: Some(result),
    } = done.state
    else {
        panic!("ждали готового");
    };
    let expected = json!([{ "clip": "clip:7", "lacks": ["clean-footage", "detailed-footage"] }]);
    assert_eq!(result["unimproved"], expected);
    assert_eq!(result["former_video"], json!(["clip:8"]));
}

/// Экспорт программы сорвался, человек запустил его снова из своего списка. Программа узнаёт о своём срыве, а не о чужом
/// успехе.
#[test]
fn a_retry_from_the_window_is_not_the_programs_export() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let why = "no memory".to_owned();
    bench.runner.send(RunEvent::Failed(why.into()));
    assert_eq!(reason(&refusal_of(&program, job)), reasons::EXPORT_FAILED);
    let window = bench.owner();
    let again = json!({ "export": listed(&window)[0]["export"] });
    let retried = job_of(&window.act("again", "export.retry", again).unwrap());
    wait_for_start(&bench, 2);
    assert_eq!(reason(&refusal_of(&program, job)), reasons::EXPORT_FAILED);
    bench.runner.send(RunEvent::Finished);
    window.wait_for_job(retried, JobState::is_over);
    assert_eq!(reason(&refusal_of(&program, job)), reasons::EXPORT_FAILED);
    assert_eq!(bench.runner.script().cancelled, 0);
    let queue = bench.desk.queue();
    assert_eq!(queue.jobs().len(), 1, "строка у них одна");
    assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
}
