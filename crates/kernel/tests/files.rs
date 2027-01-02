//! Файл открывают тот самый, на который дали право, а без права ни диска, ни документа, ни программы просьба не касается.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    cut::desk_with_cuts,
    desk::{Client, Desk, capability, command, film, package, settings},
    folder::{Folder, link_to},
};
use document::test_support::full_path;
use document::{
    editor::{Basis, Batch, CommandError, EditorCommand, GestureOutcome},
    model::{knowledge::Knowledge, project::Place as Spot},
};
use kernel::*;
use operations::Access;
use protocol::*;
use serde_json::json;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

fn add(path: &str) -> Vec<Command> {
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    vec![command("media.add", json!({ "file": file }))]
}

/// То же командой документа: так файл добавляет свой код.
fn add_media(path: &str) -> EditorCommand {
    let stage = operations::Stage {
        snapshot: &film(),
        place: Spot::MAIN,
        variant: common::desk::MAIN,
        basis: Basis::AsShown(&Knowledge::default()),
    };
    let done = operations::perform(stage, &add(path)).unwrap();
    done.commands[0].clone()
}

/// Последний добавленный файл проекта.
fn added(desk: &Desk) -> PathBuf {
    let document = desk.document();
    let sources = document.media_sources();
    sources.last().unwrap().asset_path().unwrap().into()
}

/// Правка и проба под рукой называют файл через ссылку. В документ ложится настоящий путь: ссылку после проверки
/// прав могли перевести куда угодно.
#[test]
fn the_document_gets_the_path_the_right_was_given_for() {
    let folder = Folder::new("edit-files");
    let film_file = folder.file("film.mp4", "film");
    folder.file("diary.mp4", "diary");
    for entry in 2..=3 {
        let (desk, cut) = desk_with_cuts(film(), settings(), |own| own);
        let ann = desk.editor("ann");
        let link = folder.link("link.mp4", "film.mp4");
        let edit = package("add", desk.revision(), add(&link));
        let (place, sent) = (folder.place().to_path_buf(), link.clone());
        cut.before_entry(entry, move || {
            std::fs::remove_file(&sent).unwrap();
            link_to(&place.join("diary.mp4"), Path::new(&sent));
        });
        let receipt = ann.edit(edit.clone()).unwrap();
        assert!(cut.has_happened());
        assert_eq!(added(&desk), Path::new(&film_file), "вход {entry}");
        // Повтор узнаётся по присланному.
        assert_eq!(ann.edit(edit).unwrap().revision, receipt.revision);
    }

    let desk = Desk::new();
    let ann = desk.editor("ann");
    let link = folder.link("link.mp4", "film.mp4");
    ann.begin(1).unwrap();
    ann.show(1, 1, add(&link)).unwrap();
    folder.link("link.mp4", "diary.mp4");
    ann.commit(1, 1, "drop").unwrap();
    assert_eq!(added(&desk), Path::new(&film_file));
}

/// Копирует файл, который назвал клиент, и до самого дела ничего о нём не знает.
struct Copies {
    folder: Folder,
    read: Mutex<Vec<String>>,
}

impl Actions for Copies {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::ReadFiles];
        vec![capability("file.copy", CapabilityKind::Action, rights)]
    }

    fn access(&self, _: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        Ok(vec![Access {
            right: Right::ReadFiles,
            path: input["path"].as_str().map(str::to_owned),
        }])
    }

    fn perform(&self, asked: &Asked, _: &str, input: &Value) -> Result<Acted, Refusal> {
        // Права уже проверены, и как раз сейчас ссылку переводят.
        self.folder.link("link.mp4", "diary.mp4");
        assert_eq!(asked.real(&full_path("/etc/passwd")), None);
        let file = asked.real(input["path"].as_str().unwrap()).unwrap();
        let text = std::fs::read_to_string(file.as_path()).unwrap();
        self.read.lock().unwrap().push(text);
        Ok(Acted::Done(Value::Null))
    }
}

#[test]
fn an_action_opens_the_file_the_right_was_given_for() {
    let folder = Folder::new("action-files");
    folder.file("film.mp4", "film");
    folder.file("diary.mp4", "diary");
    let link = folder.link("link.mp4", "film.mp4");
    let copies = Arc::new(Copies {
        folder,
        read: Mutex::default(),
    });
    let desk = Desk::acting(copies.clone());
    let ann = desk.editor("ann");
    ann.act("copy", "file.copy", json!({ "path": link }))
        .unwrap();
    assert_eq!(*copies.read.lock().unwrap(), ["film"]);
}

/// Свой код собирает команды сам, и подставить в них путь некому. Файл он называет настоящим путём, а о ссылке ему говорят, куда
/// она ведёт.
#[test]
fn own_code_names_files_by_their_real_path() {
    let folder = Folder::new("own-files");
    let real = folder.file("film.mp4", "film");
    let link = folder.link("link.mp4", "film.mp4");
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let run = |path: &str| {
        let add = add_media(path);
        desk.session.run(
            ann.link,
            &Package::at(Spot::MAIN),
            move |batch: &mut Batch| batch.take(add.clone()).map(drop),
        )
    };
    let Err(Refused::<CommandError>::ByKernel(refusal)) = run(&link) else {
        panic!("по ссылке потом открыли бы не то");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PATH_IS_LINK));
    assert_eq!(refusal.details["real"], json!(real));
    run(&real).unwrap();
    assert_eq!(added(&desk), Path::new(&real));
}

/// Окно бросило на монтаж файл, взятый по ссылке. Человек вправе назвать его как угодно: путь остаётся таким, каким он его дал.
#[test]
fn the_window_may_use_a_link() {
    let folder = Folder::new("window-files");
    folder.file("film.mp4", "film");
    let link = folder.link("link.mp4", "film.mp4");
    let desk = Desk::new();
    let add = add_media(&link);
    let session = &desk.session;
    session.begin_gesture(desk.window, Spot::MAIN).unwrap();
    session
        .preview(desk.window, |batch: &mut Batch| {
            batch.take(add.clone()).map(drop)
        })
        .unwrap();
    let done = session.commit_gesture(desk.window).unwrap();
    assert!(matches!(done, GestureOutcome::Committed(_)), "{done:?}");
    assert_eq!(added(&desk), Path::new(&link));
}

/// Файла, на который ведёт ссылка, ещё не было. Он появился, и та же просьба под тем же ключом проходит: беда была не в ней.
#[test]
fn a_file_that_appears_is_added_by_the_same_request() {
    let folder = Folder::new("late-files");
    let link = folder.link("link.mp4", "film.mp4");
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let edit = package("add", desk.revision(), add(&link));
    let refusal = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PATH_BROKEN_LINK));
    let real = folder.file("film.mp4", "film");
    ann.edit(edit).unwrap();
    assert_eq!(added(&desk), Path::new(&real));
}

/// О файлах велено спрашивать. Пока владелец не ответил, клиент не узнаёт и того, что файл не прочитать.
#[test]
fn a_problem_is_told_only_after_the_owner_agrees() {
    let folder = Folder::new("asked-files");
    let broken = folder.link("broken.mp4", "nothing.mp4");
    let desk = Desk::new();
    let mut grants = common::desk::everything();
    for grant in &mut grants {
        if grant.right == Right::ReadFiles {
            grant.decision = Decision::Ask;
        }
    }
    let ann = desk.join("ann", grants);
    let edit = package("add", desk.revision(), add(&broken));
    let asked = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    let question = desk.session.questions(desk.window).unwrap()[0].clone();
    assert_eq!(question.right, Right::ReadFiles);
    desk.session
        .answer(desk.window, question.id, Answer::Once)
        .unwrap();
    let told = ann.edit(edit).unwrap_err();
    assert_eq!(told.reason.as_deref(), Some(reasons::PATH_BROKEN_LINK));
}

/// Диск, у которого спрашивают.
#[derive(Default)]
struct Watched(AtomicU32);

impl Files for Watched {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.0.fetch_add(1, Ordering::SeqCst);
        DiskFiles.real_path(path)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        self.0.fetch_add(1, Ordering::SeqCst);
        DiskFiles.is_link(path)
    }
}

/// Программа, которую спрашивают.
#[derive(Default)]
struct Listens(AtomicU32);

impl Listens {
    fn note(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Actions for Listens {
    fn list(&self) -> Vec<Capability> {
        vec![capability(
            "listen",
            CapabilityKind::Action,
            vec![Right::Export],
        )]
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.note();
        Ok(())
    }

    fn access(&self, _: &str, _: &Value) -> Result<Vec<Access>, Refusal> {
        self.note();
        Ok(Vec::new())
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.note();
        Ok(Acted::Done(Value::Null))
    }
}

impl Resources for Listens {
    fn right(&self, _: &str) -> Right {
        self.note();
        Right::ReadFrames
    }

    fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        self.note();
        Err(Refusal::new(RefusalCode::Unavailable))
    }
}

/// Кому нельзя, тот не узнаёт ничего: ни есть ли такой файл, ни есть ли такое место в документе, ни что думает программа. Отказ
/// один и тот же, о чём бы он ни спросил.
#[test]
fn without_a_right_nothing_is_touched() {
    let (disk, program) = (Arc::new(Watched::default()), Arc::new(Listens::default()));
    let (files, actions, resources) = (disk.clone(), program.clone(), program.clone());
    let desk = Desk::on(film(), settings(), |own| Ports {
        files,
        actions,
        resources,
        ..own
    });
    let reader = desk.join("reader", vec![common::allow(Right::ReadProject)]);
    disk.0.store(0, Ordering::SeqCst);
    let place = Place {
        sequence: Sequence::Compound(999),
        ..Place::root(common::desk::MAIN)
    };
    let nowhere = |gesture| GestureStep::Begin {
        gesture: GestureId(gesture),
        expected: reader.revision(),
        place: place.clone(),
    };
    let not_granted = (RefusalCode::Forbidden, reasons::NOT_GRANTED.to_owned());
    let try_out = |client: &Client, path: &str| {
        let revision = desk.revision();
        client.edit(Edit {
            mode: EditMode::DryRun,
            ..package("try", revision, add(path))
        })
    };
    for path in [
        &full_path("/etc/passwd/x"),
        &full_path("/no/such/file"),
        &full_path("/etc/passwd"),
        "not absolute",
    ] {
        assert_eq!(code(try_out(&reader, path)), not_granted, "{path}");
    }
    assert_eq!(code(reader.gesture(nowhere(1))), not_granted);
    assert_eq!(code(reader.act("a", "listen", json!({}))), not_granted);
    assert_eq!(disk.0.load(Ordering::SeqCst), 0, "диска не касались");
    assert_eq!(program.0.load(Ordering::SeqCst), 0, "программу не звали");

    let closed = (
        RefusalCode::Forbidden,
        reasons::CONNECTION_CLOSED.to_owned(),
    );
    let gone = desk.editor("gone");
    let begin = nowhere(1);
    disk.0.store(0, Ordering::SeqCst);
    desk.session.disconnect(gone.link);
    assert_eq!(code(try_out(&gone, &full_path("/etc/passwd/x"))), closed);
    assert_eq!(code(gone.gesture(begin)), closed);
    assert_eq!(code(gone.act("a", "listen", json!({}))), closed);
    let answer = gone.ask(Request::Acquire {
        resource: "frame".to_owned(),
        input: json!({}),
        place: Place::root(common::desk::MAIN),
    });
    assert!(matches!(answer, ServerMessage::Refused { .. }));
    assert_eq!(disk.0.load(Ordering::SeqCst), 0, "диска не касались");
    assert_eq!(program.0.load(Ordering::SeqCst), 0, "программу не звали");
}

/// Право есть на одну папку. О том, что лежит за её стенами, клиент не узнаёт и по виду отказа: читается ли файл, есть ли он,
/// ведёт ли туда битая ссылка — ответ один.
#[test]
fn a_refusal_does_not_tell_what_is_behind_the_wall() {
    let (own, foreign) = (Folder::new("own"), Folder::new("foreign"));
    own.file("film.mp4", "film");
    foreign.file("diary.mp4", "diary");
    let broken = foreign.link("broken.mp4", "nothing.mp4");
    let desk = Desk::new();
    let mut grants = vec![
        common::allow(Right::ReadProject),
        common::allow(Right::EditDirectly),
    ];
    grants.push(Grant {
        scope: Scope {
            folders: vec![own.place().display().to_string()],
            ..Scope::default()
        },
        ..common::allow(Right::ReadFiles)
    });
    let ann = desk.join("ann", grants);
    let ask = |path: &str| ann.send(path.rsplit('/').next().unwrap(), add(path));
    let outside = (RefusalCode::Forbidden, reasons::OUTSIDE_FOLDERS.to_owned());
    let inside_a_file = format!("{}/x", foreign.path("diary.mp4"));
    let behind = [
        foreign.path("diary.mp4"),
        foreign.path("nothing.mp4"),
        inside_a_file,
        broken,
    ];
    for path in &behind {
        assert_eq!(code(ask(path)), outside, "{path}");
    }
    // У себя в папке беда названа как есть.
    let broken = own.link("broken.mp4", "nothing.mp4");
    let (code, reason) = code(ask(&broken));
    assert_eq!(
        (code, &*reason),
        (RefusalCode::Forbidden, reasons::PATH_BROKEN_LINK)
    );
    ask(&own.path("film.mp4")).unwrap();
}

/// Программа узнаёт, показать ли клиенту путь. Прав это не тратит, владельца не спрашивает и до следующей перемены прав ничего
/// не обещает.
#[test]
fn the_program_learns_whether_a_path_may_be_shown() {
    let folder = Folder::new("lets");
    let own = folder.file("own.mp4", "own");
    // Ссылка внутри своей папки, ведущая наружу, наружу и ведёт.
    let outside = folder.file("outside.mp4", "outside");
    std::fs::create_dir_all(folder.place().join("allowed")).unwrap();
    let link = folder.link("allowed/link.mp4", "outside.mp4");
    std::fs::rename(&own, folder.place().join("allowed/own.mp4")).unwrap();
    let mut inside = common::allow(Right::ReadFiles);
    inside.scope.folders = vec![folder.path("allowed")];
    let desk = Desk::new();
    let ann = desk.join("ann", vec![inside]);
    let asks = common::grant(Right::ReadFiles, Decision::Ask);
    let bob = desk.join("bob", vec![asks]);
    let lets = |client: &Client, path: Option<&str>| {
        let access = Access {
            right: Right::ReadFiles,
            path: path.map(str::to_owned),
        };
        desk.host.lets(client.id(), access)
    };
    let own = folder.path("allowed/own.mp4");
    assert!(lets(&ann, Some(&own)));
    for closed in [&outside, &link, "own.mp4"] {
        assert!(!lets(&ann, Some(closed)), "{closed}");
    }
    assert!(
        !lets(&ann, None),
        "право ограничено папкой, а место не названо"
    );
    assert!(!lets(&bob, Some(&own)));
    assert_eq!(bob.situation().questions, [], "владельца не беспокоят");
    desk.host
        .set_rights(&common::connector("ann"), Rights::default());
    assert!(!lets(&ann, Some(&own)));
    let gone = ClientId(9_999);
    let access = Access::from(Right::ReadFiles);
    assert!(!desk.host.lets(gone, access));
}

/// Проба назвала файл, и право читать файлы отобрали. Жест держится и на нём: вернули право — прежний жест это не оживляет.
#[test]
fn a_gesture_holds_to_every_right_its_trials_used() {
    let folder = Folder::new("gesture-files");
    let film_file = folder.file("film.mp4", "film");
    let desk = Desk::new();
    let ann = desk.join("ann", common::desk::everything());
    let before = desk.revision();
    ann.begin(1).unwrap();
    ann.show(1, 1, add(&film_file)).unwrap();

    let connector = common::connector("ann");
    let mut without = common::desk::everything();
    without.retain(|own| own.right != Right::ReadFiles);
    desk.host.set_rights(&connector, common::rights(without));
    desk.host
        .set_rights(&connector, common::rights(common::desk::everything()));

    let refusal = ann.commit(1, 1, "add").unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert_eq!(desk.revision(), before);
    // Снятый человеком жест уступает место новому, и тот идёт как обычно.
    let cancel = GestureStep::Cancel {
        gesture: GestureId(1),
    };
    ann.ask(Request::Gesture(cancel));
    ann.begin(2).unwrap();
    ann.show(2, 1, add(&film_file)).unwrap();
    ann.commit(2, 1, "again").unwrap();
    assert_eq!(added(&desk), Path::new(&film_file));
}
