//! `Open recent`: путь человека от записанного проекта до открытого из меню.

use super::*;
use crate::app::tests::pointer_events;

/// Окно без окна: часы кадра только идут вперёд.
#[derive(Default)]
struct Window {
    context: Context,
    time: f64,
}

impl Window {
    fn frame(&mut self, app: &mut EditorApp, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.05;
        run_frame_output(&self.context, app, raw_input(events, self.time))
    }

    fn shown(&mut self, app: &mut EditorApp, label: &str) -> Option<egui::Pos2> {
        // Два кадра: всплывающее меню получает место на первом.
        self.frame(app, Vec::new());
        text_center(&self.frame(app, Vec::new()).shapes, label)
    }

    /// Щёлкает по пути меню, пункт за пунктом.
    fn click(&mut self, app: &mut EditorApp, labels: &[&str]) {
        for label in labels {
            let at = self.shown(app, label);
            let at = at.unwrap_or_else(|| panic!("нет «{label}»"));
            self.frame(app, pointer_events(at, true));
            self.frame(app, pointer_events(at, false));
        }
    }
}

/// Приложение, которое уже записало `first`, а потом `second`.
fn app_with_two_projects(first: &std::path::Path, second: &std::path::Path) -> EditorApp {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    let picker = ScriptedPicker {
        open: None,
        save: Some(second.to_owned()),
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    };
    app.save.use_picker(Box::new(picker));
    edit_document(&mut app, 1.0);
    let document = app.document().clone();
    crate::project_file::save_document(&document, first, &AtomicProjectWriter::new())
        .expect("первый проект пишется");
    edit_document(&mut app, 2.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    app.workspace.remember_project(first);
    app.workspace.remember_project(second);
    app
}

#[test]
fn a_recent_project_is_opened_from_the_menu_with_the_unsaved_question() {
    let directory = TempDir::new("open-recent");
    let (first, second) = (
        directory.file("alpha.fcreator"),
        directory.file("beta.fcreator"),
    );
    let mut app = app_with_two_projects(&first, &second);
    let in_first = crate::project_file::load_document(&first).expect("первый проект читается");
    assert_eq!(
        app.workspace.recent_projects(),
        [second.clone(), first.clone()]
    );
    edit_document(&mut app, 3.0);
    let mut window = Window::default();

    window.click(&mut app, &["File", "Open recent", "alpha"]);

    assert_eq!(app.save_flow().question(), Some(PendingIntent::OpenProject));
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    app.wait_for_opening();
    window.frame(&mut app, Vec::new());
    assert_eq!(app.save_flow().location(), Some(first.as_path()));
    assert_eq!(
        app.document().markers().len(),
        in_first.document.markers().len()
    );
    // Открытый проект встаёт первым.
    assert_eq!(app.workspace.recent_projects(), [first, second]);
}

/// Ждёт, пока меню `Open recent` перестанет показывать этот проект. Диск отвечает не кадру окна, а наблюдателю, и тесту остаётся дождаться его ответа.
fn wait_until_not_offered(app: &mut EditorApp, window: &mut Window, label: &str) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while window.shown(app, label).is_some() {
        assert!(std::time::Instant::now() < until, "«{label}» так и висит");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Диск о файле молчит — проект в меню виден: «не ответили» не значит «нет». Ответил, что файла нет, — пропадает.
#[test]
fn a_project_the_disk_is_silent_about_stays_in_the_menu() {
    let directory = TempDir::new("recent-silent");
    let (first, second) = (
        directory.file("alpha.fcreator"),
        directory.file("beta.fcreator"),
    );
    let mut app = app_with_two_projects(&first, &second);
    app.workspace.clear_recent_projects();
    // Каждый взгляд на диск отныне висит, пока его не отпустят.
    let silence = Arc::new((std::sync::Mutex::new(true), std::sync::Condvar::new()));
    let held = Arc::clone(&silence);
    app.workspace.recent_watch().before_look(move |_| {
        let (is_silent, woken) = &*held;
        let is_silent = is_silent.lock().unwrap();
        drop(woken.wait_while(is_silent, |is_silent| *is_silent).unwrap());
    });
    fs::remove_file(&first).expect("файл удаляется");
    app.workspace.remember_project(&first);
    app.workspace.remember_project(&second);
    let mut window = Window::default();

    window.click(&mut app, &["File", "Open recent"]);
    assert!(window.shown(&mut app, "alpha").is_some());

    *silence.0.lock().unwrap() = false;
    silence.1.notify_all();
    wait_until_not_offered(&mut app, &mut window, "alpha");
}

#[test]
fn missing_files_are_not_offered_and_the_list_can_be_cleared() {
    let directory = TempDir::new("recent-missing");
    let (first, second) = (
        directory.file("alpha.fcreator"),
        directory.file("beta.fcreator"),
    );
    let mut app = app_with_two_projects(&first, &second);
    fs::remove_file(&first).expect("файл удаляется");
    let third = directory.file("gamma.fcreator");
    crate::project_file::save_document(app.document(), &third, &AtomicProjectWriter::new())
        .expect("третий проект пишется");
    app.workspace.remember_project(&third);
    let mut window = Window::default();

    window.click(&mut app, &["File", "Open recent"]);
    assert!(window.shown(&mut app, "gamma").is_some());
    wait_until_not_offered(&mut app, &mut window, "alpha");
    // Имя открытого проекта стоит в шапке, а в списке его нет: открывать его ещё раз незачем.
    let output = window.frame(&mut app, Vec::new());
    let shown = output.shapes.iter().filter(
        |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "beta"),
    );
    assert_eq!(shown.count(), 1);

    window.click(&mut app, &["Clear list"]);
    assert!(app.workspace.recent_projects().is_empty());
    window.click(&mut app, &["File"]);
    assert!(window.shown(&mut app, "Open recent").is_none());
}

#[test]
fn a_cancelled_recent_choice_does_not_leak_into_open() {
    let directory = TempDir::new("recent-cancel");
    let (first, second) = (
        directory.file("alpha.fcreator"),
        directory.file("beta.fcreator"),
    );
    let mut app = app_with_two_projects(&first, &second);
    edit_document(&mut app, 3.0);
    app.apply_file_choice(FileMenuChoice::OpenRecent(first));
    app.wait_for_opening();
    app.apply_unsaved_answer(UnsavedAnswer::Cancel);
    app.apply_file_choice(FileMenuChoice::Open);
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    app.wait_for_opening();
    // Подставной диалог Open отказывается выбирать: проект остаётся прежним.
    assert_eq!(app.save_flow().location(), Some(second.as_path()));
}
