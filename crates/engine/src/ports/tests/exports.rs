//! Экспорт работой ядра: закреплённая версия, ход, отмена, итог и общая с окном очередь.
use super::*;
use crate::ports::exports::Follow;
use crate::{
    export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, RunEvent},
    helper_channel::HelperFailure,
};
use media_engine::{
    error::EngineError,
    export::{FileId, IfTaken, Publishing},
    reshape::SpareSpace,
};
use std::sync::atomic::AtomicBool;

pub(super) const TO_EXPORT: [Right; 4] = [
    Right::ReadProject,
    Right::EditDirectly,
    Right::Export,
    Right::WriteFiles,
];

pub(super) fn target(bench: &Bench, name: &str) -> String {
    bench.folder.path().join(name).to_str().unwrap().to_owned()
}

pub(super) fn job_of(output: &Value) -> u64 {
    output["job"].as_u64().unwrap()
}

/// Ждёт, пока помощнику дадут задание.
pub(super) fn wait_for_start(bench: &Bench, count: usize) {
    let deadline = Instant::now() + PATIENCE;
    while bench.runner.script().started.len() < count {
        assert!(Instant::now() < deadline, "экспорт не начался");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Тот же запрос, что соберёт окно экспорта, если в нём ничего не менять.
pub(super) fn as_from_the_window(project: &Project, output: &str) -> ExportRequest {
    ExportRequest {
        publishing: Publishing {
            if_taken: IfTaken::Refuse,
            folder: None,
        },
        output: output.into(),
        range: TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
        frame_size: project.settings().material_frame(),
        frame_rate: project.settings().frame_rate(),
        format: ExportFormat::ALL[0],
        quality: ExportQuality::Standard,
        audio: ExportAudio::Include,
        spare: SpareSpace::default(),
        row: None,
        frame: None,
    }
}

#[test]
fn a_program_exports_one_revision_and_follows_it_to_the_end() {
    let project = counting_film();
    let bench = Bench::new(project.clone());
    let program = bench.program("maker", &TO_EXPORT);
    let path = target(&bench, "film.mp4");
    let revision = bench.host.revision();
    let output = program.act("one", "export.video", json!({ "path": path }));
    let job = job_of(&output.unwrap());
    // Правка, вышедшая сразу за просьбой, в файл уже не попадёт.
    program.edit("mark", "marker.add", json!({ "at": "2s" }));
    wait_for_start(&bench, 1);
    {
        let script = bench.runner.script();
        assert_eq!(script.started[0].project(), &project);
        // Чужое программа заменять не просила, и папка у неё закреплена; в остальном это та же просьба, что у окна.
        let ordered = script.started[0].clone();
        let publishing = ordered.request().publishing;
        assert_eq!(publishing.if_taken, IfTaken::Refuse);
        assert!(publishing.folder.is_some());
        let ordered = ordered.ordered_from_the_window(Path::new(&path));
        assert_eq!(ordered.request(), &as_from_the_window(&project, &path));
    }
    let input = Some(JobInput {
        variant: VariantId(1),
        revision,
    });
    bench.runner.send(RunEvent::Progress(0.5));
    let half = JobState::Running {
        progress: Some(0.5),
    };
    let running = program.wait_for_job(job, |state| *state == half);
    assert_eq!(running.input, input);
    assert!(running.can_cancel);
    bench.runner.send(RunEvent::Finished);
    let done = program.wait_for_job(job, JobState::is_over);
    let JobState::Done { result } = done.state else {
        panic!("ждали итога: {done:?}");
    };
    assert_eq!(result.unwrap()["revision"], revision.0);
}

/// Просьба этой программы, какой её отдаёт порту ядро: документ в ней снят в миг просьбы.
pub(super) fn asked_to_write(bench: &Bench, program: &Program, path: &str) -> kernel::Asked {
    let project = bench.host.project_turn();
    let sent = AllowedFile {
        right: Right::WriteFiles,
        sent: path.to_owned(),
        real: RealPath::find(&DiskFiles, Path::new(path)).unwrap(),
    };
    kernel::Asked {
        frozen: vec![bench.host.frozen(project, VariantId::MAIN).unwrap()],
        remembered: None,
        client: program.link.client(),
        operation: OperationId::new("one").unwrap(),
        project,
        variant: VariantId::MAIN,
        files: vec![sent],
        rights: TO_EXPORT.to_vec(),
        warrant: None,
        jobs_at_most: 1,
    }
}

/// Заменить видео разрешили прежнему проекту, а пока до него дошла очередь, открыли другой. Его в этот файл не выводят.
#[test]
fn a_video_of_another_project_is_not_ordered_instead() {
    let bench = Bench::new(counting_film());
    let path = target(&bench, "film.mp4");
    let asked = asked_to_write(&bench, &bench.program("maker", &TO_EXPORT), &path);
    let input = json!({ "path": path, "if_exists": "replace" });
    let export = || bench.exports.perform(&asked, "export.video", &input);
    assert!(matches!(export(), Ok(Acted::Ordered(_))));
    bench.host.open(Opened::new(counting_film())).unwrap();
    let refused = export().unwrap_err();
    assert_eq!(reason(&refused), reasons::PROJECT_REPLACED);
}

/// Все настройки доходят до помощника. Чего в просьбе нет, то берут из проекта.
#[test]
fn every_choice_reaches_the_helper() {
    let project = counting_film();
    let bench = Bench::new(project.clone());
    let program = bench.program("maker", &TO_EXPORT);
    let path = target(&bench, "film.mkv");
    let input = json!({
        "path": path,
        "range": { "start": "1s", "end": "2s" },
        "size": { "width": 640, "height": 480 },
        "frame_rate": "25",
        "codec": "av1",
        "quality": "high",
        "sound": "muted",
        "if_shape_differs": "crop",
    });
    program.act("one", "export.video", input).unwrap();
    wait_for_start(&bench, 1);
    let script = bench.runner.script();
    let request = script.started[0].request();
    let range = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
    assert_eq!(request.range, range);
    assert_eq!(
        (request.frame_size.width(), request.frame_size.height()),
        (640, 480)
    );
    assert_eq!(request.frame_rate.ratio().as_f64(), 25.0);
    assert_eq!(request.format.label(), "MKV · AV1");
    assert_eq!(request.quality, ExportQuality::High);
    assert_eq!(request.audio, ExportAudio::Muted);
    assert_eq!(request.spare, SpareSpace::Crop);
}

#[test]
fn a_cancelled_export_stops_its_helper() {
    let bench = Bench::new(counting_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    program
        .act("stop", "job.cancel", json!({ "job": job }))
        .unwrap();
    let deadline = Instant::now() + PATIENCE;
    while bench.runner.script().cancelled == 0 {
        assert!(Instant::now() < deadline, "помощника не остановили");
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.runner.send(RunEvent::Cancelled);
    let stopped = program.wait_for_job(job, JobState::is_over);
    assert_eq!(stopped.state, JobState::Cancelled);
}

/// Помощник дописал ролик и ждёт слова. Пока право на месте, слово дают; отобранное раньше в файл ролик не пускает.
#[test]
fn the_video_is_put_in_place_only_while_the_right_stands() {
    for is_revoked in [false, true] {
        let bench = Bench::new(counting_film());
        let program = bench.program("maker", &TO_EXPORT);
        let input = json!({ "path": target(&bench, "film.mp4") });
        program.act("one", "export.video", input).unwrap();
        wait_for_start(&bench, 1);
        // Помощнику сказано ждать слова столько же, сколько редактор ждёт его самого.
        assert_eq!(bench.runner.script().word_waits, [PATIENCE]);
        if is_revoked {
            let connector = ConnectorId::new("maker").unwrap();
            let nothing = Rights::read(&DiskFiles, Vec::new());
            bench.host.set_rights(&connector, nothing);
        }
        bench.runner.send(RunEvent::ReadyToPlace);
        let deadline = Instant::now() + PATIENCE;
        let answered = || {
            let script = bench.runner.script();
            (script.placed, script.cancelled)
        };
        while answered() == (0, 0) {
            assert!(Instant::now() < deadline, "помощнику не ответили");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (placed, cancelled) = answered();
        assert_eq!(
            (placed, cancelled > 0),
            (usize::from(!is_revoked), is_revoked)
        );
        bench.runner.send(RunEvent::Cancelled);
    }
}

/// Файл стал исходником без единой правки проекта: ссылку, по которой взят исходник, перевели на него. Перед самым словом
/// исходники читают с диска заново.
#[cfg(unix)]
#[test]
fn a_file_that_became_a_source_is_not_replaced_at_the_last_word() {
    let sources = TempDir::new("ports-source-link");
    let link = sources.path().join("source.mp4");
    std::os::unix::fs::symlink(media_engine::test_support::counter(), &link).unwrap();
    let video = MediaStreams::only(MediaKind::Video);
    let bench = Bench::new(film_of(&link, video, 6.0));
    let program = bench.program("maker", &TO_EXPORT);
    let path = target(&bench, "film.mp4");
    let input = json!({ "path": path });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    // Версия проекта та же, а стоит он теперь на том файле, который видео займёт.
    std::fs::write(&path, "the source now").unwrap();
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    bench.runner.send(RunEvent::ReadyToPlace);
    let deadline = Instant::now() + PATIENCE;
    let answered = || {
        let script = bench.runner.script();
        (script.placed, script.cancelled)
    };
    while answered() == (0, 0) {
        assert!(Instant::now() < deadline, "помощнику не ответили");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(answered().0, 0, "исходник открытого проекта заменят");
    bench.runner.send(RunEvent::Cancelled);
    let refusal = refusal_of(&program, job);
    assert_eq!(reason(&refusal), reasons::EXPORT_OVER_SOURCE);
}

/// Исходник на диске, который перестал отвечать, пока не подняли `is_silent`, отвечает как есть. Дальше — молчит навсегда.
fn falls_silent(source: &Path) -> (Follow, Arc<AtomicBool>) {
    let (source, is_silent) = (source.to_owned(), Arc::new(AtomicBool::new(false)));
    let silent = Arc::clone(&is_silent);
    let follow: Follow = Arc::new(move |path| {
        if path == source && silent.load(Ordering::Acquire) {
            loop {
                std::thread::park();
            }
        }
        FileId::followed(path)
    });
    (follow, is_silent)
}

/// Стол, на котором экспорт ведут над подставным диском и с коротким терпением.
fn over_disk(source: &Path, follow: Follow, patience: Duration) -> Bench {
    let video = MediaStreams::only(MediaKind::Video);
    let mut bench = Bench::new(film_of(source, video, 6.0));
    // Прежний поток уходит раньше, чем придёт свой.
    bench.worker = None;
    let owner = OwnerReads::TheList;
    let carried = bench
        .exports
        .carry_over(follow, &bench.host, owner, patience);
    bench.worker = Some(carried.unwrap());
    bench
}

/// Заказывает замену лежащего файла: исходники сверяют только тогда, когда есть что потерять.
fn replacing(bench: &Bench, program: &Program, name: &str) -> u64 {
    let path = target(bench, name);
    std::fs::write(&path, "former").unwrap();
    let input = json!({ "path": path, "if_exists": "replace" });
    job_of(&program.act(name, "export.video", input).unwrap())
}

/// Исходник молчит навсегда. Видео кончается неудачей с причиной, следующее идёт своим чередом, а закрытие не ждёт диска.
#[test]
fn a_silent_source_holds_neither_the_next_video_nor_closing() {
    let source = media_engine::test_support::counter();
    let (follow, is_silent) = falls_silent(&source);
    is_silent.store(true, Ordering::Release);
    let mut bench = over_disk(&source, follow, Duration::from_millis(400));
    let program = bench.program("maker", &TO_EXPORT);
    let held = replacing(&bench, &program, "held.mp4");
    let next = json!({ "path": target(&bench, "next.mp4") });
    let next = job_of(&program.act("next", "export.video", next).unwrap());
    let refusal = refusal_of(&program, held);
    assert_eq!(refusal.details["why"], "file_silent");
    // Следующему заменять нечего, и молчащий диск ему не помеха.
    wait_for_start(&bench, 1);
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(next, JobState::is_over);
    assert_eq!(bench.runner.script().started.len(), 1);
    let kept = std::fs::read_to_string(target(&bench, "held.mp4")).unwrap();
    assert_eq!(kept, "former");
    // Закрывают посреди сверки, которая не кончится никогда.
    replacing(&bench, &program, "last.mp4");
    std::thread::sleep(Duration::from_millis(50));
    let began = Instant::now();
    bench.worker = None;
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "закрытие ждёт диска"
    );
}

/// Диск замолчал, пока помощник писал. Слова ему не дают, и прежний файл цел.
#[test]
fn a_source_that_fell_silent_while_writing_gets_no_last_word() {
    let source = media_engine::test_support::counter();
    let (follow, is_silent) = falls_silent(&source);
    let bench = over_disk(&source, follow, Duration::from_millis(400));
    let program = bench.program("maker", &TO_EXPORT);
    let job = replacing(&bench, &program, "film.mp4");
    wait_for_start(&bench, 1);
    is_silent.store(true, Ordering::Release);
    bench.runner.send(RunEvent::ReadyToPlace);
    let deadline = Instant::now() + PATIENCE;
    while bench.runner.script().cancelled == 0 {
        assert!(Instant::now() < deadline, "помощника не остановили");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.runner.script().placed, 0, "слово дали вслепую");
    bench.runner.send(RunEvent::Cancelled);
    let refusal = refusal_of(&program, job);
    assert_eq!(refusal.details["why"], "file_silent");
}

/// Заказ считается начатым и пока ждёт в ядре, и пока пишется: служба по нему решает, можно ли уходить.
#[test]
fn an_order_counts_until_it_is_over() {
    let bench = Bench::new(counting_film());
    let program = bench.program("maker", &TO_EXPORT);
    assert!(!bench.exports.has_orders());
    let mut jobs = Vec::new();
    for name in ["one", "two"] {
        let input = json!({ "path": target(&bench, &format!("{name}.mp4")) });
        jobs.push(job_of(&program.act(name, "export.video", input).unwrap()));
        assert!(bench.exports.has_orders());
    }
    wait_for_start(&bench, 1);
    // Второе ещё стоит в ядре: до общей очереди оно не дошло, а отменить его уже можно.
    let stop = json!({ "job": jobs[1] });
    program.act("stop", "job.cancel", stop).unwrap();
    assert!(bench.exports.has_orders());
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(jobs[0], JobState::is_over);
    let deadline = Instant::now() + PATIENCE;
    while bench.exports.has_orders() {
        assert!(Instant::now() < deadline, "законченный заказ не забыт");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(bench.runner.script().started.len(), 1);
}

/// Видеоблок один: пока пишется файл окна, работа клиента честно стоит в очереди, а человек её потом видит в своём списке.
#[test]
fn the_window_and_a_program_share_one_queue() {
    let bench = Bench::new(counting_film());
    let own = json!({ "path": target(&bench, "own.mp4") });
    bench.owner().act("own", "export.video", own).unwrap();
    wait_for_start(&bench, 1);
    let program = bench.program("maker", &TO_EXPORT);
    let taken = json!({ "path": target(&bench, "own.mp4") });
    let refused = program.act("same", "export.video", taken).unwrap_err();
    assert_eq!(reason(&refused), reasons::EXPORT_SAME_FILE);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    let waiting = program.wait_for_job(job, |_| true);
    assert!(
        matches!(waiting.state, JobState::Queued { .. }),
        "{waiting:?}"
    );
    assert_eq!(bench.runner.script().started.len(), 1);
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(job, JobState::is_over);
    let mut queue = bench.desk.queue();
    assert_eq!(queue.jobs().len(), 2);
    // Двигал очередь поток экспорта, а итог обоих окно всё равно узнает.
    assert_eq!(queue.take_news().len(), 2);
}

#[test]
fn a_failed_export_says_why() {
    let bench = Bench::new(counting_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let why = "Cannot make /home/anna/secret.mp4".to_owned();
    bench.runner.send(RunEvent::Failed(why.into()));
    // Слова помощника — владельцу: в них пути и имена, а заказчику хватает причины.
    let refusal = refusal_of(&program, job);
    assert_eq!(reason(&refusal), reasons::EXPORT_FAILED);
    assert_eq!(refusal.details, Default::default());

    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("two", "export.video", input).unwrap());
    wait_for_start(&bench, 2);
    let decode = EngineError::Decode {
        path: "/home/anna/secret.mov".into(),
        reason: "no such codec".to_owned(),
    };
    bench.runner.send(RunEvent::Failed((&decode).into()));
    let refusal = refusal_of(&program, job);
    assert_eq!(refusal.details["why"], "cannot_decode");
    assert!(!format!("{refusal:?}").contains("secret"));

    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = job_of(&program.act("three", "export.video", input).unwrap());
    wait_for_start(&bench, 3);
    let physics = crate::refusal::EngineRefusal::Physics;
    bench.runner.send(RunEvent::Failed(physics.into()));
    let refusal = refusal_of(&program, job);
    assert_eq!(reason(&refusal), reasons::EXPORT_FAILED);
    assert_eq!(refusal.details["why"], "physics");

    // Пропавший исходник зовётся одинаково, заметил его помощник до работы или движок посреди неё. Имени файла здесь нет.
    let lost = HelperFailure::MissingFiles(vec!["secret.mov".to_owned()]);
    let gone = EngineError::SourceMissing("/home/anna/secret.mov".into());
    for (number, failure) in [lost, (&gone).into()].into_iter().enumerate() {
        let input = json!({ "path": target(&bench, "film.mp4") });
        let action = program.act(&format!("lost {number}"), "export.video", input);
        let job = job_of(&action.unwrap());
        wait_for_start(&bench, 4 + number);
        bench.runner.send(RunEvent::Failed(failure));
        let refusal = refusal_of(&program, job);
        assert_eq!(reason(&refusal), reasons::EXPORT_FAILED);
        assert_eq!(refusal.details["why"], "file_missing");
        assert!(!format!("{refusal:?}").contains("secret"));
    }
}

/// Чем сорвалась работа.
pub(super) fn refusal_of(program: &Program, job: u64) -> Refusal {
    let failed = program.wait_for_job(job, JobState::is_over);
    match failed.state {
        JobState::Failed { refusal } => refusal,
        other => panic!("ждали срыва: {other:?}"),
    }
}

#[test]
fn a_wrong_export_is_refused_before_it_is_ordered() {
    let bench = Bench::new(counting_film());
    let program = bench.program("maker", &TO_EXPORT);
    let mut count = 0;
    let mut why = |input: Value| {
        count += 1;
        let key = format!("try-{count}");
        let refused = program.act(&key, "export.video", input).unwrap_err();
        reason(&refused).to_owned()
    };
    let film = |name: &str| target(&bench, name);
    assert_eq!(
        why(json!({ "path": film("film.avi") })),
        reasons::EXPORT_WRONG_EXTENSION
    );
    let odd_pair = json!({ "path": film("film.mov"), "codec": "av1" });
    assert_eq!(why(odd_pair), reasons::EXPORT_CODEC);
    let odd = json!({ "path": film("film.mp4"), "size": { "width": 641, "height": 480 } });
    assert_eq!(why(odd), reasons::EXPORT_ODD_SIZE);
    let far = json!({ "path": film("film.mp4"), "range": { "start": "1s", "end": "60s" } });
    assert_eq!(why(far), reasons::EXPORT_OUTSIDE);
    std::fs::write(film("old.mp4"), b"old").unwrap();
    assert_eq!(
        why(json!({ "path": film("old.mp4") })),
        reasons::FILE_EXISTS
    );
    // Чужую папку право не покрывает: до проверок экспорта дело не доходит.
    assert_eq!(
        why(json!({ "path": "/tmp/film.mp4" })),
        reasons::OUTSIDE_FOLDERS
    );
    // Кадра, которого в проекте нет, молча основным не заменяют.
    let gone = json!({ "path": film("film.mp4"), "frame": "format-999" });
    let refused = program.act("no frame", "export.video", gone).unwrap_err();
    assert_eq!(refused.code, RefusalCode::NotFound);
    assert_eq!(refused.field.as_deref(), Some("frame"));
    assert!(bench.runner.script().started.is_empty());
    assert_eq!(program.situation().jobs, []);
    program
        .act(
            "over",
            "export.video",
            json!({ "path": film("old.mp4"), "if_exists": "replace" }),
        )
        .unwrap();
}

/// Потерянный файл в готовом видео недопустим, и узнают об этом до очереди. За пределами отрезка он не мешает.
#[test]
fn lost_files_stop_an_export_that_needs_them() {
    let video = MediaStreams::only(MediaKind::Video);
    let bench = Bench::new(film_of(Path::new("/nonexistent/film.mp4"), video, 2.0));
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    let refused = program.act("one", "export.video", input).unwrap_err();
    assert_eq!(reason(&refused), reasons::EXPORT_LOST_FILES);
    assert_eq!(refused.details["count"], 1);
}

/// Программа закрывается: начатое отменяют, и никто никого не ждёт.
#[test]
fn closing_the_program_cancels_what_was_begun() {
    let mut bench = Bench::new(counting_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({ "path": target(&bench, "film.mp4") });
    program.act("one", "export.video", input).unwrap();
    wait_for_start(&bench, 1);
    assert!(bench.exports.has_orders());
    bench.worker = None;
    assert_eq!(bench.runner.script().cancelled, 1);
    assert!(!bench.exports.has_orders());
    assert!(Actions::ready(&*bench.exports, "export.video").is_ok());
}

/// Где уронить того, кто ведёт экспорт.
enum Falls {
    /// Заводя помощника.
    Starting,
    /// Спрашивая о новостях уже идущего.
    Listening,
    /// И ещё раз, пока первое падение разбирают.
    ListeningTwice,
}

/// Упавший посреди экспорта не останавливает очередь: видео кончается названной причиной, помощника останавливают, а следующее
/// доходит до конца.
#[test]
fn a_crash_while_carrying_one_export_spares_the_next() {
    for falls in [Falls::Starting, Falls::Listening, Falls::ListeningTwice] {
        let bench = Bench::new(counting_film());
        let program = bench.program("maker", &TO_EXPORT);
        {
            let mut script = bench.runner.script();
            match falls {
                Falls::Starting => script.start_panics = 1,
                Falls::Listening => script.poll_panics = 1,
                Falls::ListeningTwice => script.poll_panics = 2,
            }
        }
        let order = |key: &str, name: &str| {
            let input = json!({ "path": target(&bench, name) });
            job_of(&program.act(key, "export.video", input).unwrap())
        };
        let first = order("one", "first.mp4");
        let second = order("two", "second.mp4");
        // Помощника первого видео, если его успели завести, просят остановиться, и он слушается.
        if matches!(falls, Falls::Listening) {
            let deadline = Instant::now() + PATIENCE;
            while bench.runner.script().cancelled == 0 {
                assert!(Instant::now() < deadline, "помощника не остановили");
                std::thread::sleep(Duration::from_millis(5));
            }
            bench.runner.send(RunEvent::Cancelled);
        }
        let failed = program.wait_for_job(first, JobState::is_over);
        let JobState::Failed { refusal } = failed.state else {
            panic!("первое видео кончилось иначе: {:?}", failed.state);
        };
        assert_eq!(refusal.details["why"], "export_crashed");
        // У упавшего при заводе помощника не было: первый заведённый — уже второго видео.
        let helpers = if matches!(falls, Falls::Starting) {
            1
        } else {
            2
        };
        wait_for_start(&bench, helpers);
        bench.runner.send(RunEvent::Finished);
        let done = program.wait_for_job(second, JobState::is_over);
        assert!(
            matches!(done.state, JobState::Done { .. }),
            "{:?}",
            done.state
        );
        assert!(!bench.exports.has_orders());
    }
}

/// Карта не открылась, и видео здесь не выйдет никак. Но сперва говорят о том, что в просьбе можно исправить: иначе, поставив драйвер, человек узнал бы об этом только теперь.
#[test]
fn what_can_be_put_right_is_said_before_the_card() {
    let bench = Bench::without_card(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let film = |name: &str| target(&bench, name);
    std::fs::write(film("old.mp4"), b"old").unwrap();
    let twice = json!({ "path": film("same.mp4"), "also": [{ "path": film("same.mp4") }] });
    let far = json!({ "path": film("film.mp4"), "range": { "start": "1s", "end": "60s" } });
    let asked = [
        (far, reasons::EXPORT_OUTSIDE),
        (json!({ "path": film("old.mp4") }), reasons::FILE_EXISTS),
        (
            json!({ "path": film("нет/film.mp4") }),
            reasons::EXPORT_NO_FOLDER,
        ),
        (json!({ "path": "/tmp/film.mp4" }), reasons::OUTSIDE_FOLDERS),
        (twice, reasons::EXPORT_SAME_FILE),
        (
            json!({ "path": film("film.mp4") }),
            reasons::CARD_NOT_OPENED,
        ),
    ];
    for (number, (input, expected)) in asked.into_iter().enumerate() {
        let refused = program.act(&format!("try-{number}"), "export.video", input);
        assert_eq!(reason(&refused.unwrap_err()), expected);
    }
    assert!(bench.desk.queue().jobs().is_empty());
}

/// Правка доходит до файла. Помощник пишет свой журнал отдельно, поэтому путь от версии монтажа до готового файла обязан быть виден
/// в общем: по нему `diagnostics.chain` отвечает, попала ли правка в ролик.
#[test]
fn a_chain_leads_from_an_edit_to_the_finished_file() {
    let journal = crate::journal::heard::journal().clone();
    let bench = Bench::new(counting_film());
    let mut settings = recorder::Settings::default();
    settings.triggers.after = Duration::ZERO;
    let black_box = crate::black_box::BlackBox::on(journal, settings);
    bench.diagnostics.follow(&black_box);
    let rights = [&TO_EXPORT[..], &[Right::ReadTelemetry, Right::ReadDeep]].concat();
    let program = bench.program("maker", &rights);
    // Соседние проверки пишут в тот же журнал, а номера версий у них тоже с начала: уходим подальше от их номеров.
    for step in 0..40 {
        let input = json!({ "at": format!("{step}/25s") });
        program.edit(&format!("mark-{step}"), "marker.add", input);
    }
    let revision = bench.host.revision();
    let path = target(&bench, "chain.mp4");
    let output = program.act("one", "export.video", json!({ "path": path }));
    let job = job_of(&output.unwrap());
    wait_for_start(&bench, 1);
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(job, JobState::is_over);
    let about = format!("revision:{}", revision.0);
    let chain = program
        .read(
            "diagnostics.chain",
            json!({ "about": about, "seconds": 60 }),
            None,
        )
        .unwrap()
        .items;
    let arrivals = chain["arrivals"].as_array().unwrap();
    let file = arrivals.iter().find(|own| own["by"] == "export.finished");
    let file = file.unwrap_or_else(|| panic!("файла в цепочке нет: {chain}"));
    let links = chain["links"].as_array().unwrap();
    let link = links.iter().find(|own| own["id"] == file["id"]).unwrap();
    let causes = link["causes"].as_array().unwrap();
    assert!(causes.iter().any(|cause| *cause == about), "{link}");
}

/// Проба под рукой ещё не правка: ни файл, ни кадр другой программе её не видят.
#[test]
fn what_is_in_hand_reaches_neither_the_file_nor_another_program() {
    let bench = Bench::new(drawn_film());
    let hand = bench.program("hand", &frames::TO_SEE);
    let rights = [&TO_EXPORT[..], &[Right::ReadFrames]].concat();
    let other = bench.program("other", &rights);
    let frame = || {
        let lease = other.lease("project.frame", json!({ "at": "1s" })).unwrap();
        (lease.inputs.clone(), other.bytes(&lease))
    };
    let confirmed = bench.document();
    let before = frame();
    let clip = confirmed.tracks()[0].clips()[0].id().value();
    let clip = format!("clip:{clip}");
    let gesture = |step: Value| {
        let step = serde_json::from_value(step).unwrap();
        let answer = hand.ask(Request::Gesture(step));
        assert!(
            !matches!(answer, ServerMessage::Refused { .. }),
            "{answer:?}"
        );
    };
    let expected = bench.host.revision();
    let place = json!({ "variant": 1 });
    gesture(json!({ "step": "begin", "gesture": 1, "expected": expected, "place": place }));
    let hide = json!({ "clip": clip, "look": { "opacity": 0.0 } });
    let commands = json!([{ "op": "clip.set_look", "input": hide }]);
    gesture(json!({ "step": "show", "gesture": 1, "number": 1, "commands": commands }));

    assert_eq!(frame(), before, "кадр другой программы увидел пробу");
    let path = target(&bench, "film.mp4");
    let output = other.act("one", "export.video", json!({ "path": path }));
    output.unwrap();
    wait_for_start(&bench, 1);
    assert_eq!(bench.runner.script().started[0].project(), &confirmed);
    bench.runner.send(RunEvent::Finished);
    // Проба была настоящей: подтверждённая, она меняет и документ, и кадр.
    gesture(json!({ "step": "commit", "gesture": 1, "number": 1, "operation": "drag" }));
    assert_ne!(bench.document(), confirmed);
    assert_ne!(frame().1, before.1);
}
