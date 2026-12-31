//! Заказ из нескольких видео, список заказанного и повтор из того же снимка.
use super::{
    exports::{TO_EXPORT, job_of, refusal_of, target, wait_for_start},
    *,
};
use crate::{
    export::{ExportJobId, ExportPhase, RunEvent},
    model::settings::FrameSize,
};
use media_engine::export::IfTaken;

/// Список видео глазами этого клиента, новые сверху.
pub(super) fn listed(program: &Program) -> Vec<Value> {
    let page = program.read("export.list", Value::Null, None).unwrap();
    page.items.as_array().unwrap().clone()
}

fn jobs_of(output: &Value) -> Vec<u64> {
    let jobs = output["jobs"].as_array().unwrap().iter();
    jobs.map(|job| job.as_u64().unwrap()).collect()
}

fn started(bench: &Bench) -> Vec<String> {
    let script = bench.runner.script();
    let files = script.started.iter().map(|own| &own.request().output);
    let names = files.map(|file| file.file_name().unwrap().to_str().unwrap().to_owned());
    names.collect()
}

/// Просьба вывести эти имена одним заказом.
fn films(bench: &Bench, names: &[&str]) -> Value {
    let also: Vec<Value> = names[1..]
        .iter()
        .map(|name| json!({ "path": target(bench, name) }))
        .collect();
    json!({ "path": target(bench, names[0]), "also": also })
}

/// Три видео одной просьбой: пишутся по очереди и без чьей-либо помощи, а живут порознь. Срыв одного соседей не трогает.
#[test]
fn a_series_is_written_one_by_one_to_the_end() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = films(&bench, &["a.mp4", "b.mp4", "c.mp4"]);
    let jobs = jobs_of(&program.act("all", "export.video", input).unwrap());
    assert_eq!(jobs.len(), 3);
    wait_for_start(&bench, 1);
    let waiting = program.wait_for_job(jobs[2], |_| true);
    assert!(matches!(waiting.state, JobState::Queued { .. }));
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    let why = "no memory".to_owned();
    bench.runner.send(RunEvent::Failed(why.into()));
    wait_for_start(&bench, 3);
    bench.runner.send(RunEvent::Finished);
    for (job, is_done) in jobs.iter().zip([true, false, true]) {
        let over = program.wait_for_job(*job, JobState::is_over);
        assert_eq!(matches!(over.state, JobState::Done { .. }), is_done);
    }
    assert_eq!(started(&bench), ["a.mp4", "b.mp4", "c.mp4"]);
}

/// У каждого видео заказа свои файл и размер, остальное общее. Строка таблицы меняет графику только в своём видео.
#[test]
fn every_video_of_a_series_has_its_own_size() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let input = json!({
        "path": target(&bench, "wide.mp4"),
        "size": { "width": 640, "height": 360 },
        "quality": "high",
        "also": [{ "path": target(&bench, "tall.mp4"), "size": { "width": 360, "height": 640 } }],
    });
    program.act("all", "export.video", input).unwrap();
    wait_for_start(&bench, 1);
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    let script = bench.runner.script();
    let [wide, tall] = &script.started[..] else {
        panic!("ждали двух видео");
    };
    let sizes = [wide, tall].map(|own| own.request().frame_size);
    let size = |width, height| FrameSize::new(width, height).unwrap();
    assert_eq!(sizes, [size(640, 360), size(360, 640)]);
    assert_eq!(wide.request().quality, tall.request().quality);
    assert_eq!(wide.project(), tall.project());
}

/// Одно видео заказа не годится — не начинают ни одного, и строк в списке не появляется. Отказ называет, которое.
#[test]
fn a_series_with_a_wrong_video_starts_nothing() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let refused = |key: &str, input: Value| {
        let refused = program.act(key, "export.video", input).unwrap_err();
        let field = refused.field.clone().unwrap_or_default().to_string();
        (reason(&refused).to_owned(), field)
    };
    let twice = films(&bench, &["a.mp4", "b.mp4", "a.mp4"]);
    let same = (
        reasons::EXPORT_SAME_FILE.to_owned(),
        "also[1].path".to_owned(),
    );
    assert_eq!(refused("twice", twice), same);
    // Имена и видео названы все: за раз их и исправят.
    let twice = films(&bench, &["a.mp4", "b.mp4", "a.mp4"]);
    let details = program
        .act("named", "export.video", twice)
        .unwrap_err()
        .details;
    let shared = target(&bench, "a.mp4");
    assert_eq!(details["files"], json!([shared]));
    assert_eq!(details["fields"], json!(["path", "also[1].path"]));
    let mut odd = films(&bench, &["a.mp4", "b.mp4"]);
    odd["also"][0]["size"] = json!({ "width": 641, "height": 480 });
    let size = (
        reasons::EXPORT_ODD_SIZE.to_owned(),
        "also[0].size".to_owned(),
    );
    assert_eq!(refused("odd", odd), size);
    let mut lost_row = films(&bench, &["a.mp4", "b.mp4"]);
    lost_row["also"][0]["row"] = json!({ "clip": "clip:4000000", "values": {} });
    assert!(refused("row", lost_row).1.starts_with("also[0].row"));
    assert_eq!(listed(&program), [] as [Value; 0]);
    assert_eq!(started(&bench), [] as [&str; 0]);
    assert!(!bench.desk.queue().has_work());
}

/// Имена заняты: называют все сразу. Согласие относится к каждому имени само по себе, и файл, о котором не спрашивали, не тронут.
#[test]
fn a_consent_belongs_to_the_names_it_was_given_for() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    for name in ["b.mp4", "c.mp4"] {
        std::fs::write(target(&bench, name), "прежнее").unwrap();
    }
    let mut input = films(&bench, &["a.mp4", "b.mp4", "c.mp4"]);
    let refused = window
        .act("one", "export.video", input.clone())
        .unwrap_err();
    assert_eq!(reason(&refused), reasons::FILE_EXISTS);
    let taken = json!([target(&bench, "b.mp4"), target(&bench, "c.mp4")]);
    assert_eq!(refused.details["files"], taken);
    for other in 0..2 {
        input["also"][other]["if_exists"] = json!("replace");
    }
    // Пока человек решал, появился и сосед, о котором он не знает.
    std::fs::write(target(&bench, "a.mp4"), "чужое").unwrap();
    let refused = window
        .act("two", "export.video", input.clone())
        .unwrap_err();
    assert_eq!(refused.details["files"], json!([target(&bench, "a.mp4")]));
    std::fs::remove_file(target(&bench, "a.mp4")).unwrap();
    window.act("three", "export.video", input).unwrap();
    wait_for_start(&bench, 1);
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    let script = bench.runner.script();
    let consents = script.started.iter();
    let consents: Vec<_> = consents
        .map(|own| own.request().publishing.if_taken)
        .collect();
    assert_eq!(consents, [IfTaken::Refuse, IfTaken::Replace]);
}

/// Ядро заказа не приняло: очередь полна. В списке от него ничего не остаётся.
#[test]
fn an_order_the_kernel_refused_leaves_no_line() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let mut accepted = 0;
    let refused = loop {
        let name = format!("{accepted}.mp4");
        let input = json!({ "path": target(&bench, &name) });
        match program.act(&name, "export.video", input) {
            Ok(_) => accepted += 1,
            Err(refusal) => break refusal,
        }
        assert!(accepted < 100, "очередь без предела");
    };
    assert_eq!(reason(&refused), reasons::JOB_QUEUE_FULL);
    assert_eq!(listed(&program).len(), accepted);
    // Имя, которого не приняли, свободно.
    assert_eq!(bench.desk.queue().jobs().len(), accepted);
}

/// Ждущее видео из середины отменили строкой списка: номер его работы известен раньше очереди, и место свободно сразу.
#[test]
fn a_waiting_video_is_cancelled_by_its_line() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    let input = films(&bench, &["a.mp4", "b.mp4", "c.mp4"]);
    let jobs = jobs_of(&window.act("all", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let line = bench.desk.queue().jobs()[1].id();
    assert_eq!(bench.exports.job_of(line), Some(JobId(jobs[1])));
    bench.desk.queue().cancel(line);
    window
        .session
        .cancel_job(window.link, JobId(jobs[1]))
        .unwrap();
    let over = window.wait_for_job(jobs[1], |_| true);
    assert_eq!(over.state, JobState::Cancelled, "ждать первого незачем");
    assert_eq!(bench.exports.job_of(line), None);
    bench.runner.send(RunEvent::Finished);
    wait_for_start(&bench, 2);
    assert_eq!(started(&bench), ["a.mp4", "c.mp4"]);
    // Строка на месте: отменённое можно повторить.
    let states = listed(&window);
    assert_eq!(states[1]["state"], "cancelled");
}

/// Документ ушёл вперёд, а повторяют прежнее: тот же снимок и та же версия. Согласием на замену повтор не становится.
#[test]
fn a_retry_writes_the_same_montage() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let path = target(&bench, "film.mp4");
    let input = json!({ "path": path });
    let job = job_of(&program.act("one", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let export = listed(&program)[0]["export"].clone();
    let retry = |key: &str| program.act(key, "export.retry", json!({ "export": export }));
    let early = retry("early").unwrap_err();
    assert_eq!(reason(&early), reasons::EXPORT_NOT_REPEATED);
    bench
        .runner
        .send(RunEvent::Failed("no memory".to_owned().into()));
    let failed = program.wait_for_job(job, JobState::is_over);
    program.edit("mark", "marker.add", json!({ "at": "2s" }));
    std::fs::write(&path, "чужое").unwrap();
    assert_eq!(reason(&retry("taken").unwrap_err()), reasons::FILE_EXISTS);
    std::fs::remove_file(&path).unwrap();
    let again = job_of(&retry("again").unwrap());
    wait_for_start(&bench, 2);
    {
        let script = bench.runner.script();
        assert_eq!(script.started[0].project(), script.started[1].project());
    }
    let going = program.wait_for_job(again, |state| matches!(state, JobState::Running { .. }));
    assert_eq!(going.input, failed.input, "версия у снимка прежняя");
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(again, JobState::is_over);
    let done = retry("late").unwrap_err();
    assert_eq!(reason(&done), reasons::EXPORT_NOT_REPEATED);
}

/// О чужом видео программа узнаёт не больше, чем из списка работ: ни пути, ни подробностей неудачи. Повторить его она не может, а человек видит всё, что
/// заказал сам, и повторяет любое.
#[test]
fn a_program_learns_little_about_the_exports_of_others() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    let input = json!({ "path": target(&bench, "secret.mp4") });
    let job = job_of(&window.act("own", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    let program = bench.program("maker", &TO_EXPORT);
    let seen = &listed(&program)[0];
    assert_eq!(seen["job"], job);
    assert_eq!(seen["state"], "running");
    assert_eq!(seen["is_own"], false);
    let decode = crate::refusal::EngineRefusal::CannotDecode {
        file: "secret.mov".to_owned(),
    };
    let decode = crate::helper_channel::HelperFailure::Engine(decode);
    bench.runner.send(RunEvent::Failed(decode));
    refusal_of(&window, job);
    let seen = &listed(&program)[0];
    assert!(!seen.to_string().contains("secret"), "{seen}");
    assert_eq!(seen["refusal"]["details"], Value::Null, "{seen}");
    let own = &listed(&window)[0];
    assert_eq!(own["path"], target(&bench, "secret.mp4"));
    assert_eq!(own["refusal"]["details"]["why"], "cannot_decode");
    let again = json!({ "export": seen["export"] });
    let refused = program.act("again", "export.retry", again.clone());
    assert_eq!(refused.unwrap_err().code, RefusalCode::NotFound);
    window.act("again", "export.retry", again).unwrap();
    wait_for_start(&bench, 2);
}

/// Программе, которой открыта одна папка, повтор отвечает «такого нет» и о номере, которого не было, и о чужом видео: файла
/// она не называла, и спрашивать с неё право на файл без места не о чем. Свой заказ в своей папке она повторяет.
#[test]
fn a_retry_under_a_folder_grant_names_the_file_of_the_former_order() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    let input = json!({ "path": target(&bench, "secret.mp4") });
    let job = job_of(&window.act("own", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    bench
        .runner
        .send(RunEvent::Failed("no memory".to_owned().into()));
    window.wait_for_job(job, JobState::is_over);
    let program = bench.program("maker", &TO_EXPORT);
    let elsewhere = bench.folder.path().join("maker");
    std::fs::create_dir(&elsewhere).unwrap();
    writes_only_in(&bench, "maker", elsewhere.to_str().unwrap());
    let retry = |key: &str, export: &Value| {
        let refused = program.act(key, "export.retry", json!({ "export": export }));
        refused.unwrap_err().code
    };
    let others = listed(&program)[0]["export"].clone();
    assert_eq!(retry("none", &json!(99)), RefusalCode::NotFound);
    assert_eq!(retry("others", &others), RefusalCode::NotFound);

    let path = elsewhere.join("own.mp4");
    let own = program.act("one", "export.video", json!({ "path": path }));
    let own = job_of(&own.unwrap());
    wait_for_start(&bench, 2);
    bench
        .runner
        .send(RunEvent::Failed("no memory".to_owned().into()));
    program.wait_for_job(own, JobState::is_over);
    let export = listed(&program)[0]["export"].clone();
    program
        .act("again", "export.retry", json!({ "export": export }))
        .unwrap();
    wait_for_start(&bench, 3);
}

/// Права программы на экспорт, где писать ей можно только в эту папку.
fn writes_only_in(bench: &Bench, name: &str, folder: &str) {
    let grants = TO_EXPORT.iter().map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: Scope {
            folders: (*right == Right::WriteFiles)
                .then(|| folder.to_owned())
                .into_iter()
                .collect(),
            ..Scope::default()
        },
    });
    let rights = Rights::read(&DiskFiles, bench.host.signed(grants.collect()));
    let connector = ConnectorId::new(name).unwrap();
    bench.host.set_rights(&connector, rights);
}

/// Повтор чужого видео держится и на праве читать его содержимое: отобрали это одно право — кончилась и работа.
#[test]
fn a_retry_of_anothers_export_needs_the_content_right_all_along() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    let input = json!({ "path": target(&bench, "secret.mp4") });
    let job = job_of(&window.act("own", "export.video", input).unwrap());
    wait_for_start(&bench, 1);
    bench
        .runner
        .send(RunEvent::Failed("no memory".to_owned().into()));
    window.wait_for_job(job, JobState::is_over);
    let reads = [&TO_EXPORT[..], &[Right::ReadContent]].concat();
    let program = bench.program("maker", &reads);
    let export = listed(&program)[0]["export"].clone();
    let again = program.act("again", "export.retry", json!({ "export": export }));
    let again = job_of(&again.unwrap());
    wait_for_start(&bench, 2);

    let folder = bench.folder.path().to_str().unwrap().to_owned();
    writes_only_in(&bench, "maker", &folder);
    // Помощник слышит, что пора бросать, и подтверждает это.
    window.wait_for_job(again, |state| *state == JobState::Stopping);
    bench.runner.send(RunEvent::Cancelled);
    let over = window.wait_for_job(again, JobState::is_over);
    let JobState::Failed { refusal } = over.state else {
        panic!("работа пережила отобранное право: {:?}", over.state);
    };
    assert_eq!(refusal.missing_right, Some(Right::ReadContent));
}

/// Список листают от новых к старым.
#[test]
fn a_list_can_be_read_in_pages_from_the_newest() {
    let bench = Bench::new(drawn_film());
    let window = bench.owner();
    let input = films(&bench, &["a.mp4", "b.mp4", "c.mp4"]);
    window.act("all", "export.video", input).unwrap();
    let page = |after: Option<String>| {
        let page = Page { most: 2, after };
        window.read("export.list", Value::Null, Some(page)).unwrap()
    };
    let numbers = |page: &PageOf| -> Vec<u64> {
        let items = page.items.as_array().unwrap().iter();
        items.map(|own| own["export"].as_u64().unwrap()).collect()
    };
    let first = page(None);
    assert_eq!(numbers(&first), [3, 2]);
    let second = page(first.next.clone());
    assert_eq!(numbers(&second), [1]);
    assert_eq!(second.next, None);
}

/// Кодер ещё у помощника кеша: видео ждёт, пока тот выйдет, и до этого не начинается. А пока есть незаписанные видео, кодера не дают никому.
#[test]
fn a_video_waits_until_the_encoder_is_returned() {
    let bench = Bench::new(drawn_film());
    let program = bench.program("maker", &TO_EXPORT);
    let coder = bench.desk.borrow_coder().unwrap();
    assert!(bench.desk.borrow_coder().is_none(), "кодер один");
    assert!(!coder.is_awaited());
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = program.act("one", "export.video", input).unwrap();
    let job = job["job"].as_u64().unwrap();
    program.wait_for_job(job, |state| matches!(state, JobState::Running { .. }));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(started(&bench), [] as [&str; 0], "два кодера рядом");
    assert!(coder.is_awaited());
    drop(coder);
    wait_for_start(&bench, 1);
    assert!(bench.desk.borrow_coder().is_none(), "кодер у видео");
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(job, JobState::is_over);
    assert!(bench.desk.borrow_coder().is_some());
}

/// Кодер не вернули никогда: завис тот, у кого он был. Видео ждёт не дольше, чем ждало бы своего помощника, и кончается той же причиной.
#[test]
fn an_encoder_that_is_never_returned_does_not_hold_a_video_forever() {
    let mut bench = Bench::new(drawn_film());
    bench.worker = None;
    let hasty = Duration::from_millis(100);
    let carried = bench.exports.carry(&bench.host, OwnerReads::TheList, hasty);
    bench.worker = Some(carried.unwrap());
    let program = bench.program("maker", &TO_EXPORT);
    let _coder = bench.desk.borrow_coder().unwrap();
    let input = json!({ "path": target(&bench, "film.mp4") });
    let job = program.act("one", "export.video", input).unwrap();
    let refusal = refusal_of(&program, job["job"].as_u64().unwrap());
    assert_eq!(refusal.details["why"], "helper_silent");
    assert_eq!(started(&bench), [] as [&str; 0]);
}

/// Помощник завис. Его закрывают, заказ кончается неудачей с причиной, а следующий начинается: одного зависшего все остальные ждать не должны.
#[test]
fn a_silent_helper_does_not_hold_the_others() {
    let mut bench = Bench::new(drawn_film());
    // Прежний поток уходит раньше, чем придёт нетерпеливый.
    bench.worker = None;
    let hasty = Duration::from_millis(100);
    let carried = bench.exports.carry(&bench.host, OwnerReads::TheList, hasty);
    bench.worker = Some(carried.unwrap());
    let program = bench.program("maker", &TO_EXPORT);
    let input = films(&bench, &["a.mp4", "b.mp4"]);
    let jobs = jobs_of(&program.act("all", "export.video", input).unwrap());
    let deadline = Instant::now() + PATIENCE;
    while bench.runner.script().cancelled == 0 {
        assert!(Instant::now() < deadline, "зависшего не остановили");
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.runner.send(RunEvent::Cancelled);
    let refusal = refusal_of(&program, jobs[0]);
    assert_eq!(refusal.details["why"], "helper_silent");
    wait_for_start(&bench, 2);
    bench.runner.send(RunEvent::Finished);
    program.wait_for_job(jobs[1], JobState::is_over);
    let line = |place: usize| bench.desk.queue().jobs()[place].phase().clone();
    assert!(matches!(line(0), ExportPhase::Failed(_)));
    assert_eq!(line(1), ExportPhase::Succeeded);
    assert_eq!(bench.exports.job_of(ExportJobId::numbered(77)), None);
}
