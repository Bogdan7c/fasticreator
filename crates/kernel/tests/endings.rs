//! Работа от просьбы до конца: отменить её можно в любой миг, вход у неё тот, что был при просьбе, диска не касаются ни заказ, ни приём, а готовый файл
//! встаёт на место только с разрешения.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    cut::{Cut, desk_with_cuts},
    desk::{Client, Desk, capability, everything, film, mark, opened, settings},
    folder::Folder,
};
use document::{
    editor::{Batch, EditorCommand},
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        project::{Place as Address, Project},
    },
};
use kernel::*;
use protocol::*;
use serde_json::{Map, Value, json};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

const FIND: &str = "media.find";

fn source(project: &Project) -> MediaId {
    project.media_sources()[0].id()
}

fn path_of(project: &Project) -> Option<&str> {
    project.media_sources()[0].asset_path()
}

/// От чего зависит находка: от файла, который у источника был при заказе.
fn inputs(project: &Project, _: &Knowledge) -> InputVersions {
    let revision = project.media_sources()[0].content_key().revision();
    InputVersions::from([("media:1".to_owned(), revision.value())])
}

/// Служба, которая ставит источнику найденный файл. Который, она узнаёт, когда до него дойдёт.
struct Finder;

impl Actions for Finder {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::EditDirectly, Right::ReadFiles];
        vec![capability(FIND, CapabilityKind::Job, rights)]
    }

    fn names_files_later(&self, _: &str) -> bool {
        true
    }

    fn perform(&self, asked: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        let frozen = asked.frozen.first().expect("просили о ветке");
        Ok(Acted::Ordered(Box::new(JobOrder {
            input: Some(JobInput {
                variant: frozen.variant,
                revision: frozen.revision,
            }),
            versions: inputs(&frozen.document, &frozen.knowledge),
            ..JobOrder::new(FIND, Priority::Interactive)
        })))
    }
}

/// Диск, у которого считают обращения.
struct Counted(Arc<AtomicU32>);

impl Files for Counted {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.0.fetch_add(1, Ordering::SeqCst);
        DiskFiles.real_path(path)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        self.0.fetch_add(1, Ordering::SeqCst);
        DiskFiles.is_link(path)
    }
}

fn desk() -> (Desk, Arc<Cut>, Arc<AtomicU32>) {
    let looks = Arc::<AtomicU32>::default();
    let files = Arc::new(Counted(looks.clone()));
    let (desk, cut) = desk_with_cuts(film(), settings(), |own| Ports {
        actions: Arc::new(Finder),
        files,
        ..own
    });
    (desk, cut, looks)
}

fn order(client: &Client, key: &str) -> JobId {
    let answer = client.act(key, FIND, json!({})).unwrap();
    JobId(answer["job"].as_u64().unwrap())
}

fn start(desk: &Desk) -> JobRun {
    desk.host.start_next_job(&[FIND]).unwrap()
}

fn state(client: &Client, job: JobId) -> JobState {
    client.session.job(client.link, job).unwrap().state
}

fn refusal_of(state: JobState) -> Refusal {
    match state {
        JobState::Failed { refusal } => refusal,
        other => panic!("ждали неудачи: {other:?}"),
    }
}

/// Сдаёт находку: источник получает этот путь.
fn hand_in(desk: &Desk, run: JobRun, path: &str) -> Settled {
    let finished = desk.host.finish_job_editing(
        run,
        &JobEdit {
            last_look: &|| Ok(()),
            kept: KeptInHistory::Step,
            place: Address::MAIN,
            while_in_hand: WhileInHand::GoesBeside,
            completes: None,
            told: &|document| Map::from_iter([("path".to_owned(), json!(path_of(document)))]),
            inputs: &inputs,
            commands: &|batch: &mut Batch| {
                let media = source(&batch.document()?.clone());
                let path = path.to_owned();
                Ok(batch
                    .take(EditorCommand::RelinkMediaSource { media, path })
                    .map(drop)?)
            },
        },
    );
    match finished {
        Finished::Settled(settled) => settled,
        Finished::NotNow(_) => panic!("ждать здесь нечего"),
    }
}

fn action(desk: &Desk, key: &str) -> Action {
    Action {
        operation: OperationId::new(key).unwrap(),
        seen: Some(desk.session.view(desk.window).unwrap().event),
        action: FIND.to_owned(),
        input: json!({}),
    }
}

/// Передумать можно в любой миг между просьбой и номером работы. Отозвали до регистрации — работа родилась отменённой, и ни одному исполнителю её
/// не дадут; после — отменена, как любая.
#[test]
fn an_order_can_be_taken_back_at_any_moment() {
    for entry in 0..=3 {
        let (desk, cut, _) = desk();
        let stop = StopFlag::default();
        let (session, link) = (desk.session.clone(), desk.window);
        let recall = {
            let stop = stop.clone();
            move || session.recall_order(link, &stop).unwrap()
        };
        let placing = desk
            .session
            .begin_order(desk.window, action(&desk, "find"), stop)
            .unwrap();
        if entry == 0 {
            recall();
        } else {
            cut.before_entry(entry, recall);
        }
        let job = placing.place().unwrap().job().unwrap();
        // Последний вход — уже после заказа.
        let run = desk.host.start_next_job(&[FIND]);
        assert!(cut.has_happened(), "вход {entry}");
        assert!(run.is_none(), "вход {entry}: исполнитель увидел отозванное");
        assert_eq!(state(&desk.owner(), job), JobState::Cancelled);
        assert_eq!(desk.document(), film());
    }
}

/// Вход — тот, что был в миг просьбы. Пока её составляли, источнику нашли другой файл: поздняя находка его не затирает.
#[test]
fn an_order_is_about_what_was_there_when_it_was_asked() {
    let (desk, _, _) = desk();
    let placing = desk
        .session
        .begin_order(desk.window, action(&desk, "find"), StopFlag::default())
        .unwrap();
    let newer = EditorCommand::RelinkMediaSource {
        media: source(&desk.document()),
        path: "/films/newer.mp4".to_owned(),
    };
    desk.session
        .apply(desk.window, Address::MAIN, newer)
        .unwrap();
    let job = placing.place().unwrap().job().unwrap();
    let run = start(&desk);
    assert_eq!(hand_in(&desk, run, "/films/late.mp4"), Settled::Outdated);
    assert_eq!(state(&desk.owner(), job), JobState::Outdated);
    assert_eq!(path_of(&desk.document()), Some("/films/newer.mp4"));
}

/// Просьба, которой нужна чужая работа, ждёт её сама: спрашивать, кончилась ли та, никому не надо. Кончилась та ничем — эту не начинают вовсе.
#[test]
fn an_order_waits_for_the_work_it_needs() {
    for is_done in [true, false] {
        let (desk, _, _) = desk();
        let order = |key| {
            let action = action(&desk, key);
            let placing = desk
                .session
                .begin_order(desk.window, action, StopFlag::default());
            placing.unwrap()
        };
        let first = order("first").place().unwrap().job().unwrap();
        let second = order("second").after(first).place().unwrap().job().unwrap();
        let run = start(&desk);
        assert_eq!(run.id(), first);
        assert!(
            desk.host.start_next_job(&[FIND]).is_none(),
            "первая ещё идёт"
        );
        if is_done {
            let done = Outcome::Done(None);
            let settled =
                desk.host
                    .finish_job(run, done, &inputs(&desk.document(), &Default::default()));
            assert_eq!(settled, Settled::Accepted);
            assert_eq!(start(&desk).id(), second);
        } else {
            desk.session.cancel_job(desk.window, first).unwrap();
            drop(run);
            assert!(desk.host.start_next_job(&[FIND]).is_none(), "её начали");
            let refusal = refusal_of(state(&desk.owner(), second));
            assert_eq!(
                refusal.reason.as_deref(),
                Some(reasons::JOB_DEPENDENCY_FAILED)
            );
        }
    }
}

/// Пока просьбу составляли, открыли другой проект: в очередь такая не встаёт, и считать её зря никто не начнёт.
#[test]
fn an_order_of_the_former_project_does_not_queue() {
    let (desk, _, _) = desk();
    let placing = desk
        .session
        .begin_order(desk.window, action(&desk, "find"), StopFlag::default())
        .unwrap();
    desk.host.open(opened(film())).unwrap();
    let refusal = placing.place().unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert!(desk.host.start_next_job(&[FIND]).is_none());

    // То же, когда проект сменили уже в самом действии.
    let (desk, cut, _) = desk_replaced_midway();
    let refusal = desk.editor("ann").act("find", FIND, json!({})).unwrap_err();
    assert!(cut.has_happened());
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert!(desk.host.start_next_job(&[FIND]).is_none());
}

/// Стол, на котором проект сменят ровно перед тем, как заказ встанет в очередь.
fn desk_replaced_midway() -> (Desk, Arc<Cut>, Arc<AtomicU32>) {
    let (desk, cut, looks) = desk();
    let host = desk.host.clone();
    // Подключение, просьба, разрешение, а затем сам заказ.
    cut.before_entry(5, move || drop(host.open(opened(film())).unwrap()));
    (desk, cut, looks)
}

/// Куда ведёт путь, узнают один раз: когда до файла дошла работа. Ни заказ, ни приём диска не касаются, а ссылка, которую перевели после, никого
/// никуда не уводит.
#[test]
fn only_the_work_itself_goes_to_the_disk() {
    let folder = Folder::new("late-files");
    let film_file = folder.file("film.mp4", "film");
    folder.file("diary.mp4", "diary");
    let link = folder.link("link.mp4", "film.mp4");
    let (desk, _, looks) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "find");
    assert_eq!(looks.load(Ordering::SeqCst), 0, "заказ пошёл на диск");
    let run = start(&desk);
    let real = desk.host.enter_file(&run, Right::ReadFiles, &link).unwrap();
    assert_eq!(real.as_path(), Path::new(&film_file));
    let after_make = looks.load(Ordering::SeqCst);
    folder.link("link.mp4", "diary.mp4");
    assert_eq!(hand_in(&desk, run, &film_file), Settled::Accepted);
    assert_eq!(
        looks.load(Ordering::SeqCst),
        after_make,
        "приём пошёл на диск"
    );
    assert_eq!(path_of(&desk.document()), Some(film_file.as_str()));
    let JobState::Done { result } = state(&ann, job) else {
        panic!("находка не легла");
    };
    assert_eq!(
        result.unwrap()["path"],
        film_file,
        "рассказывают о том документе, который вышел"
    );
}

/// Право на файл сверяют, когда до него дошли, и дают его на один этот файл. Назвать в правке другой нельзя, даже соседний или тот же через ссылку.
#[test]
fn the_right_is_for_the_file_the_work_has_entered() {
    let folder = Folder::new("entered-files");
    let film_file = folder.file("film.mp4", "film");
    let link = folder.link("link.mp4", "film.mp4");
    let neighbour = folder.file("other.mp4", "other");
    let (desk, _, _) = desk();
    let ann = desk.editor("ann");
    let before = desk.document();
    for wrong in [&link, &neighbour] {
        let job = order(&ann, wrong);
        let run = start(&desk);
        desk.host.enter_file(&run, Right::ReadFiles, &link).unwrap();
        assert_eq!(hand_in(&desk, run, wrong), Settled::Failed);
        let refusal = refusal_of(state(&ann, job));
        assert_eq!(refusal.missing_right, Some(Right::ReadFiles), "{wrong}");
        assert_eq!(desk.document(), before);
    }

    // Права на файлы нет вовсе — отказ сразу, работы не будет.
    let rights = |right| Grant {
        right,
        ..allow(right)
    };
    let blind = [Right::ReadProject, Right::EditDirectly].map(rights);
    let blind = desk.join("blind", blind.to_vec());
    let refusal = blind.act("find", FIND, json!({})).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));

    // Право только на другую папку: заказать можно, а войти нельзя. Папка настоящая: придуманное «/films» на Windows не полный путь, там нужен диск.
    let foreign = Folder::new("entered-elsewhere");
    let elsewhere = Grant {
        scope: Scope {
            folders: vec![foreign.place().display().to_string()],
            ..Scope::default()
        },
        ..allow(Right::ReadFiles)
    };
    let narrow = [Right::ReadProject, Right::EditDirectly].map(rights);
    let narrow = desk.join("narrow", narrow.into_iter().chain([elsewhere]).collect());
    order(&narrow, "find");
    let run = start(&desk);
    let refused = desk.host.enter_file(&run, Right::ReadFiles, &film_file);
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);
    // Остановленной входить некуда, даже туда, куда право есть.
    desk.host.close_jobs(&[FIND]);
    let allowed = foreign.file("a.mp4", "a");
    let refused = desk.host.enter_file(&run, Right::ReadFiles, &allowed);
    assert_eq!(refused.unwrap_err().code, RefusalCode::Cancelled);
    drop(run);
}

/// Отобрали право на файл, в который работа уже вошла: она остановлена, как и с любым другим правом.
#[test]
fn a_right_to_an_entered_file_can_be_taken_away() {
    let folder = Folder::new("revoked-files");
    let film_file = folder.file("film.mp4", "film");
    let (desk, _, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "find");
    let run = start(&desk);
    desk.host
        .enter_file(&run, Right::ReadFiles, &film_file)
        .unwrap();
    let mut left = everything();
    left.retain(|own| own.right != Right::ReadFiles);
    desk.host
        .set_rights(&common::connector("ann"), common::rights(left));
    assert!(run.should_stop());
    assert_ne!(hand_in(&desk, run, &film_file), Settled::Accepted);
    assert!(state(&ann, job).is_over());
    assert_eq!(desk.document(), film());
}

/// Исполнители кончились: стоящее в очереди получает отказ, а не ждёт вечно, и новому отвечают им же — даже тому, кого составляли в этот миг.
/// Вернулись — берут снова.
#[test]
fn a_queue_without_hands_does_not_wait_forever() {
    let why = Refusal::new(RefusalCode::Busy).because(reasons::EXECUTORS_STUCK);
    let (desk, cut, _) = desk();
    let ann = desk.editor("ann");
    let going = order(&ann, "going");
    let run = start(&desk);
    let waits = order(&ann, "waits");
    desk.host.turn_away_jobs(&[FIND], &why);
    assert_eq!(refusal_of(state(&ann, waits)), why);
    assert!(!run.should_stop(), "начатого не трогают");
    assert_eq!(
        ann.act("late", FIND, json!({})).unwrap_err().reason,
        why.reason
    );
    let other = JobOrder::new("export.video", Priority::Background);
    assert!(desk.host.order_job(other).is_ok(), "другие виды ни при чём");
    desk.host.take_jobs_again(&[FIND]);
    let host = desk.host.clone();
    let told = why.clone();
    // Просьба, разрешение, а затем сам заказ.
    cut.before_entry(3, move || host.turn_away_jobs(&[FIND], &told));
    assert_eq!(
        ann.act("midway", FIND, json!({})).unwrap_err().reason,
        why.reason
    );
    assert!(cut.has_happened());
    desk.host.take_jobs_again(&[FIND]);
    order(&ann, "again");
    // Конец программы сильнее: после него уже не берут.
    desk.host.close_jobs(&[FIND]);
    desk.host.take_jobs_again(&[FIND]);
    let refusal = ann.act("over", FIND, json!({})).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::SESSION_CLOSING));
    let _ = desk
        .host
        .finish_job(run, Outcome::Stopped, &InputVersions::new());
    assert_eq!(state(&ann, going), JobState::Cancelled);
}

/// Вход или право изменились, работу отменили — перед самым переездом или между сверкой входов и разрешением. На место не встаёт ничего.
#[test]
fn a_file_takes_its_place_only_when_it_is_still_wanted() {
    type Deed = fn(&Desk, JobId);
    let outdated: Deed = |desk, _| {
        let newer = EditorCommand::RelinkMediaSource {
            media: source(&desk.document()),
            path: "/films/newer.mp4".to_owned(),
        };
        let place = Address::MAIN;
        desk.session.apply(desk.window, place, newer).unwrap();
    };
    let cancelled: Deed = |desk, job| desk.session.cancel_job(desk.window, job).unwrap();
    let replaced: Deed = |desk, _| drop(desk.host.open(opened(film())).unwrap());
    let revoked: Deed = |desk, _| {
        let rights = common::rights(vec![allow(Right::ReadProject)]);
        desk.host.set_rights(&common::connector("ann"), rights);
    };
    let beside: Deed = |desk, _| drop(desk.owner().send("beside", vec![mark(1.0)]).unwrap());
    let cases = [
        (outdated, Some(NotPublished::Outdated)),
        (cancelled, Some(NotPublished::Stopped)),
        (replaced, Some(NotPublished::Stopped)),
        (revoked, Some(NotPublished::Stopped)),
        (beside, None),
    ];
    for (case, (deed, expected)) in cases.into_iter().enumerate() {
        for entry in 0..=3 {
            let (desk, cut, _) = desk();
            let desk = Arc::new(desk);
            let ann = desk.editor("ann");
            let job = order(&ann, "find");
            let run = start(&desk);
            let own = Arc::clone(&desk);
            if entry == 0 {
                deed(&own, job);
            } else {
                cut.before_entry(entry, move || deed(&own, job));
            }
            let begun = desk.host.begin_publishing(&run, &inputs);
            assert!(cut.has_happened(), "случай {case}, вход {entry}");
            assert_eq!(begun.err(), expected, "случай {case}, вход {entry}");
            let settled = desk
                .host
                .finish_job(run, Outcome::Stopped, &InputVersions::new());
            assert_ne!(settled, Settled::Accepted);
        }
    }
}

/// Остановиться велят, пока готовое встаёт на место. Просьбу принимают всегда: начатый переезд кончается, и если делать больше нечего, работа
/// сделана, а если есть что — остального не будет. Переезд виден и сам по себе.
#[test]
fn a_stop_on_the_way_is_remembered() {
    type Deed = fn(&Desk, &Client, JobId);
    let cancel: Deed = |desk, _, job| desk.session.cancel_job(desk.window, job).unwrap();
    let opens: Deed = |desk, _, _| drop(desk.host.open(opened(film())).unwrap());
    let closes: Deed = |desk, _, _| desk.host.close_jobs(&[FIND]);
    let forbids: Deed = |desk, _, _| {
        let connector = ConnectorId::new("ann").unwrap();
        desk.host
            .set_rights(&connector, Rights::read(&DiskFiles, Vec::new()));
    };
    let silent: Deed = |_, _, _| ();
    for (case, (deed, ends)) in [
        (cancel, Some(JobState::Cancelled)),
        (opens, Some(JobState::Outdated)),
        (closes, Some(JobState::Cancelled)),
        (forbids, None),
        (silent, None),
    ]
    .into_iter()
    .enumerate()
    {
        let is_told = case < 4;
        for is_last in [true, false] {
            let (desk, _, _) = desk();
            let ann = desk.editor("ann");
            ann.listen(&[Topic::Jobs]);
            let job = order(&ann, "find");
            let run = start(&desk);
            let half = Report {
                progress: Some(0.5),
                memory_bytes: 0,
            };
            desk.host.report_job(&run, half);
            desk.host.begin_publishing(&run, &inputs).unwrap();
            let seen = desk.session.job(desk.window, job).unwrap();
            let publishing = JobState::Publishing {
                progress: Some(0.5),
            };
            assert_eq!(seen.state, publishing, "случай {case}");
            assert!(seen.can_cancel);
            let news = ann.news();
            let is_shown = |body: &EventBody| matches!(body, EventBody::Job { job } if job.state == publishing);
            assert!(news.iter().any(is_shown), "{news:?}");
            deed(&desk, &ann, job);
            assert_eq!(run.should_stop(), is_told, "случай {case}");
            let owner = desk.owner();
            if is_told {
                assert_eq!(state(&owner, job), JobState::Stopping, "случай {case}");
            }
            if is_last {
                let done = Outcome::Done(Some(json!("file")));
                let settled = desk.host.finish_job(run, done, &InputVersions::new());
                assert_eq!(settled, Settled::Accepted, "случай {case}");
                assert!(matches!(state(&owner, job), JobState::Done { .. }));
                continue;
            }
            desk.host.end_publishing(&run);
            assert_eq!(run.stop_flag().moving(), None);
            let next = desk.host.begin_publishing(&run, &inputs);
            if is_told {
                assert_eq!(next, Err(NotPublished::Stopped), "случай {case}");
            } else {
                next.unwrap();
                desk.host.end_publishing(&run);
            }
            let done = Outcome::Done(Some(json!("rest")));
            let ordered = run.versions().clone();
            let settled = desk.host.finish_job(run, done, &ordered);
            assert_eq!(settled == Settled::Accepted, !is_told, "случай {case}");
            if let Some(ends) = &ends {
                assert_eq!(state(&owner, job), *ends, "случай {case}");
            }
        }
    }
}

/// Кусок за куском: каждый переезд смотритель считает отдельно.
#[test]
fn every_move_is_counted_on_its_own() {
    let (desk, _, _) = desk();
    order(&desk.editor("ann"), "pieces");
    let run = start(&desk);
    let mut overseer = desk.host.ear_for_overseers();
    desk.host.begin_publishing(&run, &inputs).unwrap();
    assert!(overseer.has_news(), "зависнуть можно и на переезде");
    let first = run.stop_flag().moving().unwrap();
    desk.host.end_publishing(&run);
    assert_eq!(run.stop_flag().moving(), None);
    desk.host.begin_publishing(&run, &inputs).unwrap();
    assert_ne!(run.stop_flag().moving(), Some(first));
}

/// Смотритель решил, что переезд завис, а он как раз кончился: следующий уже идёт, и остановился ли он, не знает никто. Прежнее решение на него не
/// распространяется, где бы работа ни стояла.
#[test]
fn a_verdict_on_one_move_does_not_touch_the_next() {
    let (desk, _, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "many files");
    let run = start(&desk);
    desk.host.begin_publishing(&run, &inputs).unwrap();
    let first = Overdue::Move(run.stop_flag().moving().unwrap());
    let goes_on = |why: &str| {
        let answer = desk.host.stop_waiting_for_job(job, first);
        assert_eq!(answer, Unawaited::GoesOn, "{why}");
        assert!(!run.should_stop(), "{why}");
    };
    desk.host.begin_next_file(&run).unwrap();
    goes_on("встал один файл, едет другой");
    desk.host.end_publishing(&run);
    goes_on("переезд кончился");
    desk.host.begin_publishing(&run, &inputs).unwrap();
    goes_on("начался следующий");
    let answer = desk.host.stop_waiting_for_job(job, Overdue::Stop);
    assert_eq!(answer, Unawaited::GoesOn, "остановиться не велели");
    let second = Overdue::Move(run.stop_flag().moving().unwrap());
    let answer = desk.host.stop_waiting_for_job(job, second);
    assert_eq!(answer, Unawaited::Over);
    // Решено: очнувшийся следующего файла уже не поставит.
    let next = desk.host.begin_next_file(&run);
    assert_eq!(next, Err(NotPublished::Stopped));
}

/// Следующий файл ставят, только пока ставят: не начали, кончили или велели остановиться — нельзя.
#[test]
fn the_next_file_needs_a_permission_too() {
    let (desk, _, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "many files");
    let run = start(&desk);
    let next = || desk.host.begin_next_file(&run);
    assert_eq!(next(), Err(NotPublished::Stopped), "ещё не начали");
    desk.host.begin_publishing(&run, &inputs).unwrap();
    assert_eq!(next(), Ok(()));
    desk.session.cancel_job(desk.window, job).unwrap();
    let before = run.stop_flag().moving();
    assert_eq!(next(), Err(NotPublished::Stopped), "велели остановиться");
    assert_eq!(run.stop_flag().moving(), before, "следующий не начался");
    desk.host.end_publishing(&run);
    assert_eq!(next(), Err(NotPublished::Stopped), "кончили");
}

/// Диск завис прямо на переезде: работу кончают без исполнителя и честно говорят, что чем кончилось, не знает никто. А тот, кого перестали ждать раньше,
/// права ставить готовое на место уже не получит.
#[test]
fn nobody_publishes_for_a_work_that_is_not_waited_for() {
    let (desk, _, _) = desk();
    let ann = desk.editor("ann");
    let job = order(&ann, "stuck on the way");
    let run = start(&desk);
    desk.host.begin_publishing(&run, &inputs).unwrap();
    let moving = Overdue::Move(run.stop_flag().moving().unwrap());
    assert_eq!(desk.host.stop_waiting_for_job(job, moving), Unawaited::Over);
    assert_eq!(
        refusal_of(state(&ann, job)).code,
        RefusalCode::OutcomeUnknown
    );
    // Очнётся — увидит, что дальше делать незачем.
    assert!(run.should_stop());
    drop(run);

    let job = order(&ann, "left");
    let run = start(&desk);
    desk.session.cancel_job(desk.window, job).unwrap();
    assert_eq!(
        desk.host.stop_waiting_for_job(job, Overdue::Stop),
        Unawaited::Over
    );
    assert_eq!(state(&ann, job), JobState::Cancelled);
    let refused = desk.host.begin_publishing(&run, &inputs);
    assert_eq!(refused, Err(NotPublished::Stopped));
}

/// Рассказ о посчитанном сверяют под тем же замком, под которым работа кончается: вход, который изменился ровно между ними, замечают. Правка в стороне
/// не мешает.
#[test]
fn a_told_result_is_checked_under_the_lock() {
    for (is_input, expected) in [(true, Settled::Outdated), (false, Settled::Accepted)] {
        for entry in 1..=3 {
            let (desk, cut, _) = desk();
            order(&desk.editor("ann"), "find");
            let run = start(&desk);
            let (session, window) = (desk.session.clone(), desk.window);
            let media = source(&desk.document());
            cut.before_entry(entry, move || {
                let command = if is_input {
                    let path = "/films/newer.mp4".to_owned();
                    EditorCommand::RelinkMediaSource { media, path }
                } else {
                    let at = document::model::time::Time::ZERO;
                    EditorCommand::AddMarker { at }
                };
                session.apply(window, Address::MAIN, command).unwrap();
            });
            let end = JobEnd {
                told: Some(json!(1)),
                inputs: &inputs,
                learned: None,
            };
            let settled = desk.host.finish_job_with(run, &end);
            assert!(cut.has_happened(), "вход {entry}");
            assert_eq!(settled, expected, "вход {entry}");
        }
    }
}

/// Служба, которой нужны все ветки сразу, и та, которой до проекта нет дела.
struct Everywhere(Arc<std::sync::Mutex<Vec<Vec<VariantId>>>>);

impl Actions for Everywhere {
    fn list(&self) -> Vec<Capability> {
        let whole = |id| Capability {
            rights_by_input: Vec::new(),
            acts_on: ActsOn::Whole,
            ..capability(id, CapabilityKind::Job, vec![Right::ReadProject])
        };
        vec![whole("project.tidy"), whole("models.fetch")]
    }

    fn is_about_project(&self, action: &str, _: &Value) -> bool {
        action == "project.tidy"
    }

    fn perform(&self, asked: &Asked, action: &str, _: &Value) -> Result<Acted, Refusal> {
        let seen = asked.frozen.iter().map(|own| own.variant).collect();
        self.0.lock().unwrap().push(seen);
        let order = JobOrder::new(action, Priority::Interactive);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

/// Служба обо всём проекте получает все ветки одного мига, главная первой. Той, которой до проекта нет дела, не дают ничего.
#[test]
fn a_work_about_the_whole_project_gets_every_variant() {
    let seen = Arc::default();
    let (desk, _) = desk_with_cuts(film(), settings(), |own| Ports {
        actions: Arc::new(Everywhere(Arc::clone(&seen))),
        ..own
    });
    let owner = desk.owner();
    let made = owner.act("aside", "variant.make", json!({ "name": "Aside" }));
    let aside = VariantId(made.unwrap()["id"].as_u64().unwrap());
    owner.act("tidy", "project.tidy", json!({})).unwrap();
    owner.act("fetch", "models.fetch", json!({})).unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [vec![VariantId::MAIN, aside], vec![]]
    );
}
