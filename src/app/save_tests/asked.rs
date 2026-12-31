//! Вопрос о потере работы отвечают по тому, что в нём прочитали. Пока человек читал, работу поправила чужая программа:
//! нажатое по прежнему вопросу не засчитывается, а вопрос обновляется и говорит об этом.
use super::{left_over::homeless, *};
use crate::{
    app::{
        editing_tests::Window,
        variant_panel_tests::{
            edit, fading, is_shown, make, neighbour_of, open_menu, style, wait, work,
        },
    },
    model::keyframe::StyleParameter,
    ui::notices,
};
use egui::Pos2;

/// Чужая программа ставит метку. Кадра окна после этого ещё не было.
fn another_marks(app: &mut EditorApp, seconds: f64) {
    let (session, link) = neighbour_of(app);
    let at = Time::try_from_secs_f64(seconds).unwrap();
    work((&session, link), EditorCommand::AddMarker { at });
}

/// Рисует вопрос и отдаёт подписи кадра и место кнопки.
fn drawn(context: &Context, app: &mut EditorApp, button: &str) -> (Vec<String>, Pos2) {
    // Первый кадр окно вопроса только измеряет.
    let _ = run_frame_output(context, app, raw_input(Vec::new(), 1.0));
    let texts = run_frame(context, app, Vec::new(), 1.1);
    let output = run_frame_output(context, app, raw_input(Vec::new(), 1.2));
    let at = text_center(&output.shapes, button).unwrap_or_else(|| {
        panic!(
            "у вопроса есть такая кнопка: {texts:?} / {:?}",
            run_frame(context, app, Vec::new(), 1.3)
        )
    });
    (texts, at)
}

fn says_it_changed(texts: &[String]) -> bool {
    let mut texts = texts.iter();
    texts.any(|text| text.contains(notices::CHANGED_WHILE_ASKED))
}

#[test]
fn dont_save_does_not_lose_what_came_while_the_question_was_read() {
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::New);
    let context = Context::default();
    let (texts, discard) = drawn(&context, &mut app, notices::UNSAVED_DISCARD);
    assert!(!says_it_changed(&texts), "{texts:?}");

    another_marks(&mut app, 2.0);
    run_headless_click(&context, &mut app, discard);

    assert_eq!(app.document().markers().len(), 2, "чужая правка пропала");
    assert_eq!(app.save.question(), Some(PendingIntent::NewProject));
    let (texts, discard) = drawn(&context, &mut app, notices::UNSAVED_DISCARD);
    assert!(says_it_changed(&texts), "{texts:?}");
    // Прочитанное заново отвечается как обычно.
    run_headless_click(&context, &mut app, discard);
    assert_eq!(app.save.question(), None);
    assert_eq!(app.document().markers().len(), 0);
}

#[test]
fn closing_without_saving_does_not_lose_what_came_while_the_question_was_read() {
    let folder = TempDir::new("asked-homeless");
    let mut app = homeless(&folder);
    let context = Context::default();
    let button = "Close without saving";
    let (_, close) = drawn(&context, &mut app, button);

    another_marks(&mut app, 2.0);
    run_headless_click(&context, &mut app, close);

    assert!(
        !app.close_is_confirmed(),
        "окно закрылось вместе с чужой правкой"
    );
    let (texts, _) = drawn(&context, &mut app, button);
    assert!(says_it_changed(&texts), "{texts:?}");
    assert!(!app.close_is_confirmed());
    assert_eq!(app.document().markers().len(), 2);
}

#[test]
fn a_branch_edited_while_the_question_is_read_is_not_removed() {
    let mut window = Window::new();
    let clip = window.video(0);
    let made = make(&mut window, "Bright");
    edit(&mut window, fading(clip, 40.0));
    wait(&mut window);
    open_menu(&mut window);
    window.click("More about Bright");
    window.click("Remove…");
    assert!(is_shown(&window, "1 change in it is not taken"));
    assert!(!is_shown(&window, notices::CHANGED_WHILE_ASKED));

    let (session, link) = neighbour_of(window.app());
    session.choose_variant(link, made).unwrap();
    work(
        (&session, link),
        style(clip, StyleParameter::Rotation, 15.0),
    );
    // Кадра с этой правкой ещё не было: человек нажимает по тому, что видит.
    window.click("Remove");

    assert_eq!(
        window.app().controller.variants().len(),
        2,
        "правка пропала"
    );
    wait(&mut window);
    assert!(is_shown(&window, notices::CHANGED_WHILE_ASKED));
    assert!(is_shown(&window, "2 changes in it are not taken"));
    window.click("Remove");
    assert_eq!(window.app().controller.variants().len(), 1);
}
