//! Отчёт: проект того мига, ничего личного без галочки, и проверка, которой не нужен редактор.
use super::*;
use crate::{
    black_box::{
        ReportDraft, ReportNews, ReportRefusal, SettingFact,
        checking::{check_report, told},
        words,
    },
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, TrackKind},
        time::{Time, TimeRange},
    },
    test_support::{DirectEdits, TempDir},
};
use document::{
    editor::DocumentOrigin,
    project_file::{Variants, decode},
};
use kernel::{Host, Opened};
use recorder::{Cancel, Choice, FragmentId, FragmentState, Package, PieceKind, Sensitivity};
use std::{
    fs,
    path::Path,
    sync::{Arc, mpsc},
};

/// Чёрный ящик над настоящей сессией с проектом, где слова человека легко узнать.
struct Desk {
    black_box: BlackBox,
    writer: trace::Writer,
    host: Host,
    folder: TempDir,
}

fn film(folder: &Path) -> Project {
    let source = folder.join("zebra wedding.mov");
    fs::write(&source, vec![5_u8; 700_000]).unwrap();
    let mut project = Project::new(Default::default());
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("zebra wedding", streams, seconds(9.0));
    project
        .add_source(spec.with_path(source.to_str().unwrap()))
        .unwrap();
    let track = project.add_track(TrackKind::Text, "zebra track");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let title = ClipSpec::text("zebra title", "zebra says hello", range);
    project.add_clip(track, title).unwrap();
    project
}

fn desk() -> Desk {
    let folder = TempDir::new("reports");
    let settings = settings();
    let journal = Recorder::new(settings.rings()).unwrap();
    let writer = journal.writer(&WRITER).unwrap();
    let black_box = BlackBox::on(journal, settings);
    let opened = Opened {
        document: film(folder.path()),
        origin: DocumentOrigin::New,
        variants: Variants::NONE,
        untied: Vec::new(),
    };
    let host = crate::ports::tests::host_of(opened);
    black_box.watch_project(&host);
    let own = |name: &str, value: &str, is_private| SettingFact {
        name: name.to_owned(),
        value: value.to_owned(),
        is_private,
    };
    black_box.describe_settings(vec![
        own("matter.seconds", "7.0", false),
        own("storage.folder", "/home/zebra", true),
    ]);
    Desk {
        black_box,
        writer,
        host,
        folder,
    }
}

impl Desk {
    fn trouble(&self) -> FragmentId {
        let mut event = self.writer.event(&media_engine::journal::FAILED);
        event.value(Value::code(6)).send();
        let deadline = Instant::now() + PATIENCE;
        loop {
            let fragments = self.black_box.status().unwrap().fragments;
            let ready = fragments
                .iter()
                .rfind(|own| own.state == FragmentState::Ready);
            if let Some(own) = ready {
                return own.id;
            }
            assert!(Instant::now() < deadline, "беду не закрепили");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn draft(&self, incident: FragmentId) -> ReportDraft {
        self.black_box.witness().prepare_report(incident).unwrap()
    }

    fn save(&self, draft: &ReportDraft, name: &str) -> std::path::PathBuf {
        let target = self.folder.path().join(name);
        draft.save(&target, &Cancel::new()).unwrap();
        target
    }
}

/// Всё, что лежит в папке отчёта, одной строкой.
fn everything(package: &Path) -> String {
    let files = fs::read_dir(package).unwrap().flatten();
    let read = files.map(|file| fs::read(file.path()).unwrap());
    read.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

fn file_of(package: &Path, kind: PieceKind, title: &str) -> Vec<u8> {
    let mut read = Package::open(&recorder::Folders, package).unwrap();
    let files = read.files().iter();
    let mut files = files.filter(|file| file.kind == kind && file.title.contains(title));
    let name = files.next().expect("куска нет").name.clone();
    read.read(&name).unwrap()
}

#[test]
fn a_report_holds_the_project_of_that_moment_and_not_a_later_one() {
    let desk = desk();
    let then = desk.host.whole_ago(Duration::ZERO);
    let incident = desk.trouble();
    // Проект успели сменить, пока человек шёл за отчётом.
    let other = Opened {
        document: Project::new(Default::default()),
        origin: DocumentOrigin::New,
        variants: Variants::NONE,
        untied: Vec::new(),
    };
    desk.host.open(other).unwrap();
    let mut draft = desk.draft(incident);
    let own = draft.items().find(|item| item.kind == PieceKind::Document);
    let own = own.unwrap().id;
    assert!(draft.choose(own, Choice::Include));
    let package = desk.save(&draft, "whole");
    let content = file_of(&package, PieceKind::Document, "");
    assert_eq!(decode(&content).unwrap(), then.whole.document);
    let inputs = file_of(&package, PieceKind::Inputs, "");
    let inputs: serde_json::Value = serde_json::from_slice(&inputs).unwrap();
    assert_eq!(inputs["is_of_that_moment"], true);
    assert_eq!(inputs["project_version"], serde_json::json!(then.revision));
    let file = &inputs["files"][0];
    assert_eq!(
        (&file["bytes"], &file["extension"]),
        (&700_000.into(), &"mov".into())
    );
    let prints = file_of(&package, PieceKind::Inputs, "Fingerprints");
    let prints: serde_json::Value = serde_json::from_slice(&prints).unwrap();
    assert_eq!(prints[0]["id"], file["id"]);
    assert_eq!(prints[0]["sha256_of_ends"].as_str().unwrap().len(), 64);
    assert!(file["changed_since"].is_null(), "файл записали до беды");
}

/// Исходник подменили каналом, в который никто не пишет: отчёт готов и без него и говорит, что прочесть файл нельзя. По ссылке же отчёт
/// ходит: так материал хранят многие.
#[cfg(unix)]
#[test]
fn a_source_replaced_by_a_pipe_does_not_hold_the_report() {
    let as_a_pipe = |place: &Path, _: &Path| {
        let made = std::process::Command::new("mkfifo").arg(place).status();
        assert!(made.unwrap().success(), "канал не завёлся");
    };
    let as_a_link = |place: &Path, moved: &Path| std::os::unix::fs::symlink(moved, place).unwrap();
    /// Кладёт на место исходника другое; второй путь — куда его убрали.
    type Replace = fn(&Path, &Path);
    let cases = [
        (as_a_pipe as Replace, "no_access", serde_json::Value::Null),
        (as_a_link, "here", 700_000.into()),
    ];
    for (replace, state, bytes) in cases {
        let desk = desk();
        let source = desk.folder.path().join("zebra wedding.mov");
        let moved = desk.folder.path().join("moved.mov");
        fs::rename(&source, &moved).unwrap();
        replace(&source, &moved);
        let incident = desk.trouble();
        let witness = desk.black_box.witness();
        let (ready, waited) = std::sync::mpsc::channel();
        thread::spawn(move || {
            // Проверка могла уже и не ждать.
            let _ = ready.send(witness.prepare_report(incident));
        });
        let draft = waited.recv_timeout(PATIENCE).expect("отчёт встал навсегда");
        let package = desk.save(&draft.unwrap(), "pipe");
        let inputs = file_of(&package, PieceKind::Inputs, "");
        let inputs: serde_json::Value = serde_json::from_slice(&inputs).unwrap();
        let file = &inputs["files"][0];
        assert_eq!((&file["state"], &file["bytes"]), (&state.into(), &bytes));
    }
}

/// Ни имени, ни пути, ни текста, пока человек не поставил галочку сам.
#[test]
fn nothing_personal_goes_out_by_itself() {
    let desk = desk();
    let incident = desk.trouble();
    let mut draft = desk.draft(incident);
    let package = desk.save(&draft, "plain");
    let told = everything(&package);
    assert!(!told.contains("zebra"), "{told}");
    assert!(
        told.contains("matter.seconds"),
        "открытые настройки на месте"
    );
    for kind in [
        PieceKind::Outline,
        PieceKind::Records,
        PieceKind::Build,
        PieceKind::Tools,
    ] {
        assert!(
            draft
                .items()
                .any(|item| item.kind == kind && item.is_included),
            "{kind:?}"
        );
    }
    // Скрытое названо видом содержимого, но не подписью.
    let checked = check_report(&package).unwrap();
    assert!(checked.is_good());
    let hidden = checked.check.hidden.iter();
    let hidden: Vec<_> = hidden
        .flat_map(|own| own.sensitivity.iter().copied())
        .collect();
    assert!(hidden.contains(&Sensitivity::FilePaths) && hidden.contains(&Sensitivity::ProjectText));
    // Галочка стоит — и кусок поехал.
    let ids: Vec<_> = draft.items().map(|item| item.id).collect();
    ids.iter()
        .for_each(|id| assert!(draft.choose(*id, Choice::Include)));
    let package = desk.save(&draft, "all");
    assert!(everything(&package).contains("zebra says hello"));
    draft.leave_out_the_personal();
    let package = desk.save(&draft, "again");
    assert!(!everything(&package).contains("zebra"));
}

#[test]
fn the_text_says_what_the_report_cannot_tell() {
    let desk = desk();
    let draft = desk.draft(desk.trouble());
    let package = desk.save(&draft, "plain");
    let text = file_of(&package, PieceKind::Log, "");
    let text = String::from_utf8(text).unwrap();
    for words in [
        "Draw exactly the same picture again (not here: project",
        "What was on the screen (not here: picture)",
        "Repeat a race between threads",
        env!("CARGO_PKG_VERSION"),
    ] {
        assert!(text.contains(words), "нет «{words}» в:\n{text}");
    }
    let refused = draft.save(&package, &Cancel::new()).unwrap_err();
    assert_eq!(refused, ReportRefusal::TargetIsTaken);
}

#[test]
fn a_damaged_or_unreadable_report_is_told_from_a_good_one() {
    let desk = desk();
    let draft = desk.draft(desk.trouble());
    let package = desk.save(&draft, "plain");
    let good = check_report(&package).unwrap();
    assert!(good.is_good());
    assert!(told(&good).contains("What this report cannot tell:"));
    let outline = good
        .files
        .iter()
        .find(|file| file.kind == PieceKind::Outline);
    let path = package.join(&outline.unwrap().name);
    let mut content = fs::read(&path).unwrap();
    content[10] ^= 1;
    fs::write(&path, &content).unwrap();
    let damaged = check_report(&package).unwrap();
    assert!(!damaged.is_good());
    assert!(told(&damaged).contains("The report is damaged."));
    // Пропавшие входные файлы — не порча, но о них сказано.
    fs::remove_file(desk.folder.path().join("zebra wedding.mov")).unwrap();
    let package = desk.save(&desk.draft(desk.trouble()), "without files");
    let checked = check_report(&package).unwrap();
    assert!(checked.is_good());
    let words = "Source files: kind, size and whether they were in place: it could not be read";
    assert!(told(&checked).contains(words));
}

/// По отпечатку узнают файл, который есть и у другого. Человек отдаёт его, если не снял галочку, и предупреждён словами, а программе
/// отпечатков не дают, хотя вид и размер файлов она видит.
#[test]
fn fingerprints_go_out_with_a_warning_and_never_to_a_program() {
    let desk = desk();
    let mut draft = desk.draft(desk.trouble());
    let is_of_prints =
        |item: &&recorder::Item| item.sensitivity.contains(&Sensitivity::Fingerprints);
    let is_ticked = draft.items().find(is_of_prints).unwrap().is_included;
    assert!(is_ticked, "строку не отмечают сами");
    assert!(words::is_personal(Sensitivity::Fingerprints));
    assert!(words::sensitivity(Sensitivity::Fingerprints).contains("can recognize it"));
    let by_person = everything(&desk.save(&draft, "by a person"));
    assert!(by_person.contains("sha256_of_ends"));
    draft.leave_out_the_personal();
    let by_program = everything(&desk.save(&draft, "by a program"));
    assert!(!by_program.contains("sha256_of_ends"));
    assert!(by_program.contains("700000"), "размер файла пропал");
}

/// Отчёт готовят в стороне, а окно спит. Будит его ответ, каким бы он ни был, и то, что отвечать стало некому: «готовлю» иначе стояло бы вечно.
#[test]
fn an_answer_about_a_report_wakes_the_one_who_waits() {
    let journal = Recorder::new(settings().rings()).unwrap();
    let mut black_box = BlackBox::on(journal, settings());
    let (wake, woken) = mpsc::channel();
    black_box.wakes(Arc::new(move || {
        // Ящик закрывают и после проверки.
        let _ = wake.send(());
    }));
    for is_gone in [false, true] {
        if is_gone {
            let live = black_box.live.as_mut().unwrap();
            live.desk.close(PATIENCE);
        }
        while woken.try_recv().is_ok() {}
        // Такого момента нет, и это тоже ответ.
        black_box.prepare_report(FragmentId(u64::MAX), String::new());
        assert!(black_box.is_busy_with_report());
        let news = loop {
            woken
                .recv_timeout(PATIENCE)
                .expect("ответ есть, а не разбудили");
            if let Some(news) = black_box.poll() {
                break news;
            }
        };
        let ReportNews::Refused(why, None) = news else {
            panic!("отчёта тут быть не может");
        };
        assert_eq!(matches!(why, ReportRefusal::Failed(_)), is_gone, "{why:?}");
        assert!(!black_box.is_busy_with_report());
    }
}

/// Поток, который пишет отчёты, упал: до просьбы или уже взявшись за неё. Тот, кто ждёт, узнаёт об этом один раз, а не ждёт вечно.
#[test]
fn a_report_nobody_will_write_is_refused() {
    let mut desk = desk();
    let live = desk.black_box.live.as_mut().unwrap();
    live.desk = crate::black_box::desk::Desk::fallen();
    assert!(desk.black_box.poll().is_none(), "ещё не просили");
    let target = desk.folder.path().join("report");
    desk.black_box.prepare_report(FragmentId(1), String::new());
    assert!(desk.black_box.is_busy_with_report());
    let Some(ReportNews::Refused(ReportRefusal::Failed(_), None)) = desk.black_box.poll() else {
        panic!("просьба повисла");
    };
    assert!(!desk.black_box.is_busy_with_report() && !target.exists());
    assert!(desk.black_box.poll().is_none(), "сказали дважды");
}
