//! Ветки и файл проекта: пишут их одним снимком, открывают все вместе, а что не сохранено, известно о каждой.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    branch::everything_of,
    code,
    desk::{Client, Desk, MAIN, clips, fade, film, mark, opened, settings, turn},
    folder::Folder,
};
use document::{
    editor::{AutosaveScope, DocumentOrigin, SaveState, SaveTarget},
    project_file::{AtomicProjectWriter, ProjectRecord, load_document, save_document},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{path::Path, time::SystemTime};

const WRITTEN: SystemTime = SystemTime::UNIX_EPOCH;

struct Table {
    desk: Desk,
    ann: Client,
    window: Client,
    clips: Vec<String>,
}

fn table() -> Table {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clips = clips(&desk.document());
    Table {
        desk,
        ann,
        window,
        clips,
    }
}

impl Table {
    fn begin(&self) -> ProjectSave {
        let begin = self
            .desk
            .host
            .begin_save(SaveTarget::OwnFile, Cause::kernel());
        begin.unwrap()
    }

    fn save(&self) {
        let begin = self.begin();
        assert!(self.desk.host.complete_save(begin.ticket, WRITTEN));
    }

    fn unsaved(&self) -> Vec<(u64, Option<bool>)> {
        let list = self.window.list().into_iter();
        list.map(|own| (own.id.0, own.is_unsaved)).collect()
    }

    fn file(&self) -> FileState {
        self.window.situation().file
    }
}

/// Пишет настоящий файл и открывает его заново в другой сессии.
fn write(begin: &ProjectSave, path: &Path) {
    let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
    let record = record.with_variants(&begin.variants);
    save_document(record, path, &AtomicProjectWriter::new()).unwrap();
}

fn read(path: &Path) -> Opened {
    let loaded = load_document(path).unwrap();
    Opened {
        document: loaded.document,
        origin: DocumentOrigin::File {
            written_at: loaded.written_at,
            identity: loaded.identity,
        },
        variants: loaded.variants,
    }
}

#[test]
fn what_is_unsaved_is_known_of_every_branch() {
    let table = table();
    let (ann, window, clips) = (&table.ann, &table.window, &table.clips);
    assert_eq!(table.file(), FileState::NeverSaved);
    let made = ann.branch("bright");
    // Самой ветки в файле ещё нет.
    assert_eq!(table.unsaved(), [(1, Some(false)), (2, Some(true))]);
    assert_eq!(table.file(), FileState::Unsaved);
    table.save();
    assert_eq!(table.unsaved(), [(1, Some(false)), (2, Some(false))]);
    assert_eq!(table.file(), FileState::Saved);

    window.listen(&[Topic::Document]);
    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    assert_eq!(table.unsaved(), [(1, Some(false)), (2, Some(true))]);
    assert_eq!(table.file(), FileState::Unsaved);
    let told = |wanted: VariantId| {
        let news = window.news();
        news.iter()
            .any(|body| matches!(body, EventBody::Unsaved { variant, .. } if *variant == wanted))
    };
    assert!(told(made));
    // Вернулись к записанному — снова сохранено.
    ann.undo_in(made, "undo").unwrap();
    assert_eq!(table.file(), FileState::Saved);
    // Имя ветки лежит в файле тоже.
    let name = json!({ "variant": made, "name": "Dark" });
    ann.act("rename", "variant.rename", name).unwrap();
    assert_eq!(table.unsaved(), [(1, Some(false)), (2, Some(false))]);
    assert_eq!(table.file(), FileState::Unsaved);
    table.save();
    ann.drop_branch("drop", made).unwrap();
    assert_eq!(table.file(), FileState::Unsaved);
}

/// Пока файл пишут, правят дальше. В файле — ровно тот миг, с которого запись началась, во всех ветках сразу.
#[test]
fn a_save_is_one_moment_of_all_the_branches() {
    let table = table();
    let (ann, window, clips) = (&table.ann, &table.window, &table.clips);
    let made = ann.branch("bright");
    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let begin = table.begin();
    assert_eq!(table.file(), FileState::Saving);
    // Принятое во время записи в этот снимок не попадает ни с одной стороны.
    window.accept("accept", &everything_of(made)).unwrap();
    ann.send_in(made, "turn", vec![turn(&clips[1], 5.0)])
        .unwrap();
    let [saved] = begin.variants.list.as_slice() else {
        panic!("{:?}", begin.variants);
    };
    let clip = document::model::ids::ClipId::from_value(clips[0][5..].parse().unwrap());
    let opacity =
        |document: &document::model::project::Project| document.clip(clip).unwrap().style().opacity;
    assert_eq!(opacity(&saved.document), 40.0);
    assert_ne!(opacity(&begin.snapshot), 40.0);
    assert!(table.desk.host.complete_save(begin.ticket, WRITTEN));
    assert_eq!(table.unsaved(), [(1, Some(true)), (2, Some(true))]);
    // Прежнее содержимое файла читают и у ветки.
    let at = window.ask(Request::Read(Read {
        query: "object.get".to_owned(),
        input: json!({ "object": clips[1] }),
        place: Place::root(made),
        state: DocumentState::Saved,
        at: None,
        page: None,
    }));
    let ServerMessage::Page { page, .. } = at else {
        panic!("{at:?}");
    };
    assert_eq!(page.items["look"]["rotation"], json!(0.0));
    let failed = table.begin();
    assert!(table.desk.host.fail_save(failed.ticket));
    assert_eq!(table.file(), FileState::Failed);
    table.save();
    assert_eq!(table.file(), FileState::Saved);
}

/// Главная не менялась, а ветка — да: автосохранение видит и её. Не удалось — об этом сказано.
#[test]
fn an_autosave_notices_a_branch() {
    let table = table();
    let made = table.ann.branch("bright");
    table.save();
    assert!(
        table
            .desk
            .host
            .begin_autosave(AutosaveScope::Everything)
            .is_none()
    );
    let commands = vec![fade(&table.clips[0], 40.0)];
    table.ann.send_in(made, "fade", commands).unwrap();
    let start = table.desk.host.begin_autosave(AutosaveScope::Everything);
    let Some(AutosaveStart::Project(begin)) = start else {
        panic!("{start:?}");
    };
    // Второй записи рядом не начинают.
    let host = &table.desk.host;
    assert!(host.begin_autosave(AutosaveScope::Everything).is_none());
    assert!(
        host.begin_save(SaveTarget::OwnFile, Cause::kernel())
            .is_none()
    );
    host.fail_save(begin.ticket);
    assert_eq!(table.file(), FileState::Failed);
    let start = host.begin_autosave(AutosaveScope::Everything);
    let Some(AutosaveStart::Project(begin)) = start else {
        panic!("{start:?}");
    };
    host.complete_save(begin.ticket, WRITTEN);
    assert_eq!(table.file(), FileState::Saved);
}

/// Файл открыли в другой сессии: ветки, их работа, начала, хозяева и выбранная — на месте. Счёт номеров общий и идёт дальше.
#[test]
fn branches_survive_the_file() {
    let folder = Folder::new("branch-files");
    let path = folder.place().join("film.fcreator");
    let table = table();
    let (ann, window, clips) = (&table.ann, &table.window, &table.clips);
    let gone = ann.branch("gone");
    let bright = ann.branch("Bright");
    let input = json!({ "name": "Brighter", "parent": bright });
    let child = window.make_as("child", input).unwrap().id;
    ann.drop_branch("drop", gone).unwrap();
    ann.send_in(bright, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    window.accept("accept", &everything_of(bright)).unwrap();
    ann.send_in(bright, "turn", vec![turn(&clips[1], 15.0)])
        .unwrap();
    let marked = window.send_in(child, "mark", vec![mark(1.0)]).unwrap();
    window.send("own", vec![turn(&clips[2], 5.0)]).unwrap();
    window.choose("show", bright).unwrap();
    let before = ([bright, child]).map(|variant| ann.compared(variant));
    write(&table.begin(), &path);

    let desk = Desk::opening(read(&path), settings(), |ports| ports);
    // Коннектор тот же, а человек за ним — новое подключение.
    let ann = desk.editor("ann");
    let window = desk.owner();
    let list = window.list();
    let told: Vec<_> = list
        .iter()
        .map(|own| (own.id, own.name.as_deref(), own.parent, own.is_yours))
        .collect();
    assert_eq!(
        told,
        [
            (MAIN, None, None, false),
            (bright, Some("Bright"), Some(MAIN), false),
            (child, Some("Brighter"), Some(bright), true)
        ]
    );
    assert!(ann.list()[1].is_yours);
    assert!(list.iter().all(|own| own.is_unsaved == Some(false)));
    assert_eq!(window.situation().file, FileState::Saved);
    assert_eq!(window.situation().variant, bright, "показывают ту же");
    assert_eq!(desk.session.view(desk.window).unwrap().variant, bright);
    assert_eq!(ann.situation().variant, MAIN);
    assert_eq!([bright, child].map(|variant| ann.compared(variant)), before);
    // Номера идут дальше тех, что выданы в любой из веток, а номер убранной ветки не вернулся.
    let more = window.send_in(MAIN, "mark", vec![mark(2.0)]).unwrap();
    let number = |receipt: &Receipt| match receipt.created[0].object {
        ObjectId::Marker(number) => number,
        ref other => panic!("{other:?}"),
    };
    assert!(number(&more) > number(&marked));
    assert_eq!(window.branch("next"), VariantId(5));
    // Работа из прошлого запуска принимается как ни в чём не бывало.
    window.accept("accept", &everything_of(bright)).unwrap();
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(15.0));
}

/// Открыть другой проект и потерять работу ветки без спроса нельзя, как и работу главной.
#[test]
fn work_in_a_branch_is_not_lost_silently() {
    let table = table();
    let made = table.ann.branch("bright");
    table.save();
    let commands = vec![fade(&table.clips[0], 40.0)];
    table.ann.send_in(made, "fade", commands).unwrap();
    let host = &table.desk.host;
    let open = |may_lose| host.open_losing(opened(film()), may_lose);
    assert_eq!(code(open(MayLose::Nothing)).1, reasons::PROJECT_UNSAVED);
    // Человека спросили об этой версии, а ветку тем временем поправили ещё.
    let asked = host.revision();
    assert_eq!(
        table.desk.session.view(table.desk.window).unwrap().latest,
        asked
    );
    let commands = vec![fade(&table.clips[0], 41.0)];
    table.ann.send_in(made, "again", commands).unwrap();
    let refused = code(open(MayLose::Version(asked)));
    assert_eq!(refused.1, reasons::PROJECT_UNSAVED);
    open(MayLose::Version(host.revision())).unwrap();
}

/// Ветку убрали, пока файл писали. Запись кончилась как обычно, а убранная не ожила.
#[test]
fn a_branch_may_go_while_the_file_is_written() {
    let table = table();
    let made = table.ann.branch("bright");
    let begin = table.begin();
    table.ann.drop_branch("drop", made).unwrap();
    assert!(table.desk.host.complete_save(begin.ticket, WRITTEN));
    assert_eq!(table.unsaved(), [(1, Some(false))]);
    // В файле она ещё есть, поэтому проект не сохранён.
    assert_eq!(table.file(), FileState::Unsaved);
    table.save();
    assert_eq!(table.file(), FileState::Saved);
    let view = table.desk.session.view(table.desk.window).unwrap();
    assert_eq!(view.file, SaveState::Saved);
}

/// На крайний случай берут весь проект с ветками, и записью это не считается.
#[test]
fn the_whole_project_can_be_copied_aside() {
    let table = table();
    let made = table.ann.branch("bright");
    let commands = vec![fade(&table.clips[0], 40.0)];
    table.ann.send_in(made, "fade", commands).unwrap();
    let was = table.file();
    let whole = table.desk.host.whole();
    assert_eq!(whole.variants.list.len(), 1);
    assert_eq!(whole.document, table.desk.document());
    assert_eq!(table.file(), was, "копия на крайний случай — не запись");
}
