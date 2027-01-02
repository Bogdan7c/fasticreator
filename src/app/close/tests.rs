//! Закрытие свёрнутого окна: кадров система ему не даёт, и здесь их нет ни одного, пока окно не позвало человека.
use super::{CloseState, Closing};
use crate::{
    app::{
        EditorApp,
        creative_actions::EffectDestination,
        editing_tests::{PATIENCE, Window},
    },
    model::{creative::EffectKind, project::Project},
    project_file::{AtomicProjectWriter, load_document, save_document},
    saving::Autosaving,
    session::project::PendingIntent,
    test_support::TempDir,
    ui::notices,
};
use egui_kittest::kittest::Queryable as _;
use media_engine::recording::{OfShown, leave_unfinished, restore, sign_of};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

/// Окно с проектом, который уже лежит в файле и сохраняет себя сам: вопросов о правках оно не задаёт.
pub(in crate::app) fn opened(folder: &TempDir) -> (Window, PathBuf) {
    let film = folder.file("film.fcreator");
    let empty = Project::new(Default::default());
    save_document(&empty, &film, &AtomicProjectWriter::new()).unwrap();
    let mut window = Window::new();
    let app = window.app();
    // В окне стенда стоит свой монтаж, и он не записан: сперва расстаются с ним.
    app.replace_document(empty, crate::editor::DocumentOrigin::New);
    app.save.save_itself(Autosaving {
        is_on: true,
        ..app.controller.home().autosaving()
    });
    app.save
        .request_open_file(film.clone(), &mut app.controller, &mut app.save_events);
    window.wait_until("проекта", |window| {
        window.app().save.location() == Some(&*film)
    });
    (window, film)
}

/// Ведёт закрытие, как цикл событий, которому система не даёт кадров.
pub(in crate::app) fn closes_unseen(app: &mut EditorApp) {
    waits_unseen(app, Closing::Done);
    assert!(app.close_is_confirmed());
}

pub(in crate::app) fn waits_unseen(app: &mut EditorApp, wanted: Closing) {
    let deadline = Instant::now() + PATIENCE;
    while app.follow_closing() != wanted {
        assert!(Instant::now() < deadline, "так и нет: {wanted:?}");
        std::thread::sleep(app.config.background.poll_interval);
    }
}

fn sound_in(folder: &TempDir) -> PathBuf {
    let cut_off = leave_unfinished(&folder.file("sounds"), 1);
    match restore(&cut_off, &sign_of(&cut_off)).unwrap() {
        OfShown::Done(restored) => restored,
        OfShown::AnotherIsThere => unreachable!("её и показывали"),
    }
}

fn sounds(document: &Project) -> usize {
    let sources = document.media_sources().iter();
    sources
        .filter(|own| own.name().starts_with("Voice"))
        .count()
}

fn sounds_in(film: &Path) -> usize {
    sounds(&load_document(film).unwrap().document)
}

#[test]
fn a_minimized_window_closes_without_a_single_frame() {
    let folder = TempDir::new("close-unseen");
    let (mut window, film) = opened(&folder);
    let app = window.app();
    // Терять нечего: окно закрывается в ответ на саму просьбу.
    assert_eq!(app.close_is_asked(), Closing::Done);
    assert_eq!(app.close_is_asked(), Closing::Done, "просьба повторилась");

    // Правку автосохранение допишет, и человека для этого звать незачем.
    let (mut window, _) = opened(&folder);
    let app = window.app();
    app.import_files(&[sound_in(&folder)]);
    window.wait_for_files();
    let app = window.app();
    assert_eq!(sounds(app.document()), 1);
    assert_ne!(app.close_is_asked(), Closing::PersonDecides);
    closes_unseen(app);
    assert_eq!(sounds_in(&film), 1);
}

/// Спросить есть о чём — зовут человека. Ответил и снова свернул: кадров опять нет, а сохранённый проект закрывается.
#[test]
fn a_question_calls_the_person_and_the_answer_needs_no_frames() {
    let folder = TempDir::new("close-question-unseen");
    let (mut window, film) = opened(&folder);
    let app = window.app();
    app.save.save_itself(Autosaving {
        is_on: false,
        ..app.controller.home().autosaving()
    });
    app.import_files(&[sound_in(&folder)]);
    window.wait_for_files();
    let app = window.app();
    assert_eq!(app.close_is_asked(), Closing::PersonDecides);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    window.settle();
    window.click("Cancel");
    assert_eq!(window.app().follow_closing(), Closing::NotAsked);

    assert_eq!(window.app().close_is_asked(), Closing::PersonDecides);
    window.settle();
    window.click("Save");
    closes_unseen(window.app());
    assert_eq!(sounds_in(&film), 1);
}

/// Заказали и тут же закрыли свёрнутое окно. Сделанное ложится в проект и в файл раньше, чем окно исчезнет.
#[test]
fn what_was_ordered_is_done_before_the_window_closes() {
    let folder = TempDir::new("close-works");
    let (mut window, film) = opened(&folder);
    let app = window.app();
    app.controller.holds_works(true);
    app.import_files(&[sound_in(&folder)]);
    assert_eq!(app.close_is_asked(), Closing::Underway);
    assert_eq!(
        app.close_is_asked(),
        Closing::Underway,
        "просьба повторилась"
    );
    app.controller.holds_works(false);
    closes_unseen(app);
    assert_eq!(sounds_in(&film), 1);
}

/// Дело затянулось: окно зовёт человека и называет его. Остаться — дело идёт дальше; закрыть — его нет, а проект цел.
#[test]
fn a_long_work_is_named_and_the_person_decides() {
    for closes in [false, true] {
        let folder = TempDir::new("close-long-work");
        let (mut window, film) = opened(&folder);
        let app = window.app();
        app.controller.holds_works(true);
        app.import_files(&[sound_in(&folder)]);
        assert_eq!(app.close_is_asked(), Closing::Underway);
        waits_unseen(app, Closing::PersonDecides);
        window.settle();
        window.harness.get_by_label_contains("Adding files.");
        window.click(match closes {
            true => notices::WORKS_CLOSE_STOP,
            false => notices::WORKS_CLOSE_KEEP,
        });
        window.app().controller.holds_works(false);
        if closes {
            closes_unseen(window.app());
            assert_eq!(sounds_in(&film), 0);
        } else {
            assert_eq!(window.app().follow_closing(), Closing::NotAsked);
            window.wait_for_files();
            assert_eq!(sounds(window.app().document()), 1);
            assert_eq!(window.app().close, CloseState::Open);
        }
    }
}

/// То, чего ждали, сорвалось. Закрыть молча — значит скрыть это: окно остаётся и говорит, что вышло.
#[test]
fn a_work_that_fails_calls_the_closing_off() {
    let folder = TempDir::new("close-failed-work");
    let (mut window, _) = opened(&folder);
    let app = window.app();
    app.controller.holds_works(true);
    app.save_subtitles(&folder.file("nowhere/words.srt"), None);
    assert_eq!(app.close_is_asked(), Closing::Underway);
    app.controller.holds_works(false);
    waits_unseen(app, Closing::PersonDecides);
    assert_eq!(app.follow_closing(), Closing::NotAsked);
    assert_eq!(app.close, CloseState::Open);
    window.settle();
    let told = window.app().state.last_notice.clone().unwrap();
    assert!(told.contains("ubtitles"), "{told}");
    // Терять больше нечего.
    assert_eq!(window.app().close_is_asked(), Closing::Done);
}

/// Держит окно только то, что оборванным пропало бы целиком. Расшифровка, скачивание и кадры впрок кладут готовое на диск по частям и в другой раз продолжают.
#[test]
fn only_what_would_be_lost_whole_holds_the_window() {
    let mut window = Window::new();
    let works = window.app().engine_ports.works();
    for action in [
        "color.match",
        "media.import",
        "tracking.object.search",
        "captions.export",
        "voice.set_aside",
        "physics.keep",
    ] {
        assert!(works.is_all_or_nothing(action), "{action}");
    }
    for action in [
        "speech.transcribe",
        "models.fetch",
        "cache.prepare",
        "masks.cut_out",
        "voice.find_unfinished",
        // Об экспорте окно спрашивает отдельно.
        "export.video",
    ] {
        assert!(!works.is_all_or_nothing(action), "{action}");
    }
}

/// Таблицу цвета читает хозяин полок, а на клип её кладёт окно: и это до закрытия успевают.
#[test]
fn a_table_asked_for_a_clip_is_on_it_before_the_window_closes() {
    const TABLE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let folder = TempDir::new("close-shelf");
    let file = folder.file("Warm.cube");
    std::fs::write(&file, TABLE).unwrap();
    let mut window = Window::new();
    let clip = window.video(0);
    let app = window.app();
    app.add_lut(EffectDestination::Clips(vec![clip]), file);
    // Проект в файле не лежит, и вопрос о нём задают уже о монтаже с таблицей.
    assert_eq!(app.close_is_asked(), Closing::PersonDecides);
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    let effects = app.document().clip(clip).unwrap().effects();
    let mut kinds = effects.instances().iter().map(|own| own.kind());
    assert!(kinds.any(|kind| matches!(kind, EffectKind::Lut(_))));
}
