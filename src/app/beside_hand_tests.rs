//! Правки, которые случаются сами, пока рука держит жест: разобранный файл, найденная замена. И
//! обратное: недоделанное рукой не попадает ни в файл проекта, ни в ролик.
use super::{editing_tests::Window, *};
use crate::{
    editor::EditorCommand,
    export::RunEvent,
    media::MediaPath,
    model::{
        clip_style::StyleEdit,
        ids::ClipId,
        keyframe::StyleParameter,
        project::{GapPolicy, LinkPolicy},
        table::TableSpec,
        time::Time,
    },
    project_file::{AtomicProjectWriter, load_document},
    state::{EditorInputZone, canvas::CanvasMode},
    test_support::TempDir,
};
use egui::{Key, Modifiers};
use std::time::{Duration, Instant};

const UNTOUCHED: f32 = 100.0;

fn opacity(window: &mut Window, clip: ClipId) -> f32 {
    window.app().document().clip(clip).unwrap().style().opacity
}

/// Рука ведёт ползунок непрозрачности.
fn fade(window: &mut Window, clip: ClipId, opacity: f32) {
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, opacity.into())];
    let command = EditorCommand::EditClipStyle { clip, edits };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
}

/// Обрезка открыта клавишей, и внутри неё кадр уже изменили.
fn cropping(window: &mut Window) -> ClipId {
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.press(Modifiers::SHIFT, Key::C);
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
    clip
}

fn has_file(window: &mut Window, name: &str) -> bool {
    let sources = window.app().document().media_sources();
    sources.iter().any(|source| source.name() == name)
}

fn wait_for_file(window: &mut Window, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !has_file(window, name) {
        assert!(Instant::now() < deadline, "файл {name} не разобрался");
        window.settle();
    }
}

fn import(window: &mut Window, name: &str) {
    let path = MediaPath::new(&format!("/tmp/{name}")).unwrap();
    window.app().enqueue_imports(&[path]);
    wait_for_file(window, name);
}

/// Раньше `Escape` уносил вместе с обрезкой и файл, который успел разобраться: строки импорта уже не
/// было, а окно сказало «готово».
#[test]
fn a_file_that_arrives_while_cropping_survives_escape() {
    for is_moved in [false, true] {
        let mut window = Window::new();
        let clip = cropping(&mut window);
        if is_moved {
            fade(&mut window, clip, 40.0);
        }
        import(&mut window, "late.mp4");
        assert_eq!(window.app().state.canvas.mode(), CanvasMode::Crop);
        let shown = if is_moved { 40.0 } else { UNTOUCHED };
        assert_eq!(opacity(&mut window, clip), shown, "обрезка продолжается");

        window.press(Modifiers::NONE, Key::Escape);
        assert_eq!(opacity(&mut window, clip), UNTOUCHED);
        assert!(has_file(&mut window, "late.mp4"), "{is_moved}");
        // Файл — отдельная правка, и отменяется он сам по себе.
        window.press(Modifiers::CTRL, Key::Z);
        assert!(!has_file(&mut window, "late.mp4"));
        assert!(!window.app().controller.can_undo());
    }
}

#[test]
fn an_accepted_crop_and_a_late_file_are_two_steps_of_undo() {
    let mut window = Window::new();
    let clip = cropping(&mut window);
    fade(&mut window, clip, 40.0);
    import(&mut window, "late.mp4");
    fade(&mut window, clip, 30.0);
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(opacity(&mut window, clip), 30.0);

    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
    assert!(has_file(&mut window, "late.mp4"));
    window.press(Modifiers::CTRL, Key::Z);
    assert!(!has_file(&mut window, "late.mp4"));
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(opacity(&mut window, clip), 30.0);
    assert!(has_file(&mut window, "late.mp4"));
}

/// Клип тянут, а файл приходит посреди движения: клип остаётся под рукой, `Escape` возвращает только его.
#[test]
fn a_file_that_arrives_under_a_moving_clip_stays() {
    let mut window = Window::new();
    let clip = window.video(0);
    let start = |window: &mut Window| window.app().document().clip(clip).unwrap().start();
    let to_track = window.app().document().tracks()[0].id();
    let moved_to = |seconds: i64| {
        EditorAction::Preview(EditorCommand::MoveClip {
            clip,
            to_track,
            start: Time::from_ticks(seconds * 35_280_000),
        })
    };
    let app = window.app();
    app.apply_actions(vec![EditorAction::BeginGesture, moved_to(3)]);
    let command = EditorCommand::AddMediaSource {
        spec: crate::model::media::MediaSourceSpec::new(
            "late.mp4",
            crate::model::media::MediaStreams {
                video: true,
                audio: false,
            },
            Time::from_ticks(35_280_000),
        ),
    };
    let place = app.controller.place();
    app.controller.apply_beside_gesture(place, command).unwrap();
    assert_eq!(start(&mut window), Time::from_ticks(3 * 35_280_000));
    window.app().apply_actions(vec![moved_to(5)]);
    assert_eq!(start(&mut window), Time::from_ticks(5 * 35_280_000));
    assert!(has_file(&mut window, "late.mp4"));
    window
        .app()
        .apply_actions(vec![EditorAction::CancelGesture]);
    assert_eq!(start(&mut window), Time::ZERO);
    assert!(has_file(&mut window, "late.mp4"));
}

/// Пока клип тянут, чужая правка его убрала. Окно говорит об этом, и ни дальнейшее движение мыши, ни отпускание кнопки
/// клип не возвращают. Следующая правка идёт как обычно.
#[test]
fn a_clip_that_left_from_under_the_hand_is_told_about() {
    let mut window = Window::new();
    let clip = window.video(0);
    let faded = |to: f64| {
        let edits = vec![StyleEdit::Number(StyleParameter::Opacity, to)];
        EditorCommand::EditClipStyle { clip, edits }
    };
    let app = window.app();
    app.apply_actions(vec![
        EditorAction::BeginGesture,
        EditorAction::Preview(faded(70.0)),
    ]);
    let delete = EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    };
    let place = app.controller.place();
    app.controller.apply_beside_gesture(place, delete).unwrap();
    let left = app.controller.confirmed_document().clone();
    assert!(left.clip(clip).is_none());

    app.state.last_notice = None;
    app.apply_actions(vec![EditorAction::Preview(faded(40.0))]);
    assert!(app.state.last_notice.take().is_some());
    app.apply_actions(vec![EditorAction::CommitGesture]);
    assert!(app.state.last_notice.is_some(), "жест снят без объяснения");
    assert!(!app.controller.gesture_active());
    assert_eq!(*app.controller.confirmed_document(), left);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(opacity(&mut window, clip), UNTOUCHED);
}

/// Кнопка Export в шапке не проходила мимо обрезки, как клавиша, и ролик уходил с непринятой.
#[test]
fn the_export_button_accepts_the_open_crop_first() {
    let folder = TempDir::new("export-crop");
    let mut window = Window::new();
    let clip = cropping(&mut window);
    fade(&mut window, clip, 40.0);
    window.click("Export");
    assert_eq!(window.app().state.canvas.mode(), CanvasMode::Transform);
    assert!(!window.app().controller.gesture_active());
    assert!(window.app().controller.can_undo(), "обрезка — своя правка");
    let app = window.app();
    app.export_ui.set_output(&folder.path().join("film.mp4"));
    app.export_ui.accept();
    window.click("Export video");
    window.app().fake_exports.send(RunEvent::Progress(0.1));
    let montage = window.app().document().clone();
    let exports = &window.app().fake_exports;
    assert_eq!(*exports.0.borrow().started[0].project(), montage);
}

/// Ctrl+S посреди движения пишет законченное, а не вещь на полпути, и честно остаётся несохранённым.
#[test]
fn saving_under_a_moving_hand_writes_what_is_settled() {
    let folder = TempDir::new("save-under-hand");
    let path = folder.file("project.fcreator");
    let mut window = Window::new();
    let clip = window.video(0);
    let settled = window.app().document().clone();
    window.app().apply_actions(vec![EditorAction::BeginGesture]);
    fade(&mut window, clip, 40.0);
    let begin = window
        .app()
        .controller
        .begin_save(crate::editor::SaveTarget::OwnFile)
        .unwrap();
    let writer = AtomicProjectWriter::new();
    crate::project_file::save_document(begin.snapshot.as_ref(), &path, &writer).unwrap();
    window
        .app()
        .controller
        .complete_save(begin.ticket, std::time::SystemTime::UNIX_EPOCH);
    assert_eq!(load_document(&path).unwrap().document, settled);
    let state = window.app().controller.save_state();
    assert_eq!(state, crate::editor::SaveState::Dirty);
}

fn cities() -> TableSpec {
    TableSpec {
        name: "Cities".to_owned(),
        sheet: sheets::Sheet::default(),
        file: None,
        mark: None,
    }
}

/// Delete на карточке таблицы отвечал «Select a clip first.», пока не выделен какой-нибудь клип.
#[test]
fn delete_removes_the_chosen_table_without_a_clip() {
    let mut window = Window::new();
    let table = window.app().add_table(cities()).unwrap();
    let app = window.app();
    app.state.clear_selection();
    app.state.library.select_card(CardKey::Table(table));
    app.state.activate_input_zone(EditorInputZone::Library);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.app().document().tables().iter().count(), 0);
}

/// Номера таблиц в каждом проекте свои: открытая таблица прежнего показала бы чужую.
#[test]
fn another_project_opens_on_its_own_timeline() {
    let mut window = Window::new();
    let table = window.app().add_table(cities()).unwrap();
    window.app().open_table(table);
    let same_numbers = window.app().document().clone();
    window
        .app()
        .replace_document(same_numbers, DocumentOrigin::New);
    window.settle();
    assert_eq!(window.app().state.tables.open_table(), None);
}
