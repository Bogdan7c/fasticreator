//! Титры в живом окне: шрифт, стиль, выделенные буквы и анимация доходят до документа.
use crate::test_support::DirectEdits;
use crate::{
    app::EditorApp,
    config::AppConfig,
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    engine::area_on_frame,
    font_shelf::FontShelf,
    model::{
        clip_style::ClipStyle,
        ids::ClipId,
        project::{ClipSpec, Project, TrackKind},
        text::{
            Overflow, TextColor, TextEdit, TextInk, TextLayer, TextParameter, TextPresentation,
        },
        time::{Time, TimeRange},
    },
    shelves::ShelvesHome,
    test_support::TempDir,
    ui::inspector::{FontTarget, LivePreview, TitleRequest},
    workspace::SettingsHome,
};
use egui::{Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable as _};

/// Так доступность называет переключатель раздела.
const SWITCH: Role = Role::CheckBox;

pub(super) type Window = Harness<'static, EditorApp>;

pub(super) fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Окно выше обычного: весь инспектор титра виден без прокрутки.
pub(super) fn window(text: &str) -> (Window, ClipId) {
    window_over(EditorApp::for_tests(AppConfig::default()), text)
}

fn window_over(mut app: EditorApp, text: &str) -> (Window, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let frame = project.settings().frame_size();
    let spec = ClipSpec::text("title", text, range).with_text_fitted_to(frame);
    let clip = project.add_clip(track, spec).unwrap();
    app.replace_document(project, DocumentOrigin::New);
    app.state.select_clip(clip);
    let mut harness = Harness::builder()
        .with_size(Vec2::new(1500.0, 2200.0))
        .with_pixels_per_point(1.0)
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    crate::theme::fonts::install(&harness.ctx);
    harness.run_steps(8);
    (harness, clip)
}

pub(super) fn title(window: &Window, clip: ClipId) -> &TextPresentation {
    let clip = window.state().document().clip(clip).unwrap();
    clip.text_presentation().unwrap()
}

fn click(window: &mut Window, label: &str) {
    window.get_by_label(label).click();
    window.run_steps(6);
}

/// Щелчок по элементу, у которого есть подпись с тем же текстом.
pub(super) fn press(window: &mut Window, role: Role, label: &str) {
    window.get_by_role_and_label(role, label).click();
    window.run_steps(6);
}

/// Открывает список, который сейчас показывает `value`.
fn press_value(window: &mut Window, value: &str) {
    let combos = window.get_all_by_role(Role::ComboBox);
    let mut found = combos.filter(|combo| combo.value().as_deref() == Some(value));
    found.next().expect("список с таким значением").click();
    drop(found);
    window.run_steps(6);
}

pub(super) fn undo(window: &mut Window) {
    window.state_mut().apply_actions(vec![EditorAction::Undo]);
    window.run_steps(4);
}

#[test]
fn a_font_is_tried_on_by_hover_and_put_on_by_click() {
    let (mut window, clip) = window("Привет");
    let folder = TempDir::new("title-font");
    let file = folder.file("mono.ttf");
    std::fs::write(
        &file,
        include_bytes!("../theme/fonts/JetBrainsMono-Regular.ttf"),
    )
    .unwrap();
    let added = FontShelf::default()
        .add(&file, lettering::Fonts::shared())
        .unwrap();
    let family = added.families[0].as_str();

    press(&mut window, Role::ComboBox, "Font");
    window.event(egui::Event::Text(family.to_owned()));
    window.run_steps(6);
    let row = window.get_by_role_and_label(Role::Button, family).rect();
    window.hover_at(row.center());
    window.run_steps(4);
    let preview = window.state().preview.clone();
    assert!(
        matches!(preview, Some(LivePreview::Titles(_))),
        "{preview:?}"
    );
    assert_ne!(title(&window, clip).style().format.font.family, family);

    window.get_by_role_and_label(Role::Button, family).click();
    window.run_steps(6);
    assert_eq!(title(&window, clip).style().format.font.family, family);
    assert!(
        window.state().preview.is_none(),
        "показ под мышью закончился"
    );
    undo(&mut window);
    assert_ne!(title(&window, clip).style().format.font.family, family);
}

#[test]
fn an_imported_font_reaches_the_titles_that_asked_for_it() {
    let folder = TempDir::new("title-import");
    let settings = SettingsHome::in_memory();
    let shelves = ShelvesHome::in_folder(folder.path());
    let app = EditorApp::for_tests_with_homes(AppConfig::default(), settings, shelves);
    let (mut window, clip) = window_over(app, "Привет");
    let file = folder.file("mono.ttf");
    std::fs::write(
        &file,
        include_bytes!("../theme/fonts/JetBrainsMono-Regular.ttf"),
    )
    .unwrap();
    let app = window.state_mut();
    let target = |part| FontTarget {
        clips: vec![clip],
        part,
    };
    app.import_font(target(Some(0.."При".len())), &file);
    app.follow_shelves();
    let parts = title(&window, clip).parts().as_slice().to_vec();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].range, 0..6);
    assert!(folder.file("data").join("fonts/mono.ttf").exists());

    let app = window.state_mut();
    app.import_font(target(None), &file);
    app.follow_shelves();
    let family = title(&window, clip).style().format.font.family.clone();
    assert_eq!(parts[0].style.family.as_deref(), Some(family.as_str()));

    // Не шрифт: причина названа, титр прежний.
    let wrong = folder.file("notes.ttf");
    std::fs::write(&wrong, b"plain").unwrap();
    let app = window.state_mut();
    app.import_font(target(None), &wrong);
    app.follow_shelves();
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("notes.ttf is not a font"), "{notice}");
    assert_eq!(title(&window, clip).style().format.font.family, family);
}

#[test]
fn a_style_tile_dresses_the_title_and_can_be_undone_at_once() {
    let (mut window, clip) = window("Привет");
    let size = title(&window, clip).style().format.size;
    click(&mut window, "Neon");
    let look = title(&window, clip).style().look;
    assert!(look.is_on(TextLayer::Glow) && look.is_on(TextLayer::Outline));
    assert_eq!(title(&window, clip).style().format.size, size);
    undo(&mut window);
    assert!(!title(&window, clip).style().look.is_on(TextLayer::Glow));
}

#[test]
fn an_own_style_is_saved_shown_as_a_tile_and_deleted() {
    let (mut window, clip) = window("Привет");
    click(&mut window, "All styles");
    click(&mut window, "Sunset");
    click(&mut window, "Save this look as a style");
    window.event(egui::Event::Text("Моё".to_owned()));
    window.run_steps(2);
    window.key_press(Key::Enter);
    window.run_steps(6);
    assert_eq!(window.state().state.title_styles.saved().len(), 1);
    click(&mut window, "Plain");
    click(&mut window, "Моё");
    assert!(title(&window, clip).style().look.is_on(TextLayer::Gradient));
    let request = TitleRequest::ForgetStyle("Моё".to_owned());
    window.state_mut().follow_title_request(request);
    window.run_steps(6);
    assert!(window.query_by_label("Моё").is_none());
}

#[test]
fn selected_letters_get_their_own_look_and_the_rest_stays() {
    let (mut window, clip) = window("Раз два");
    let field = window.get_by_role(Role::MultilineTextInput);
    field.focus();
    window.run_steps(3);
    // Последнее слово: от конца строки влево.
    window.key_press(Key::End);
    window.run_steps(2);
    for _ in 0..3 {
        window.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        window.run_steps(1);
    }
    window.run_steps(3);
    assert!(window.query_by_label("Styling “два”").is_some());
    // Начертание достаётся только слову, хотя поле ввода уже не в фокусе.
    let style = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some("Regular");
    window
        .get_all_by_role(Role::ComboBox)
        .find(style)
        .expect("список начертаний")
        .click();
    window.run_steps(6);
    click(&mut window, "Semi Bold");
    let parts = title(&window, clip).parts().as_slice().to_vec();
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(
        (parts[0].range.clone(), parts[0].style.weight),
        (7..13, Some(600))
    );
    assert_eq!(title(&window, clip).style().format.font.weight, 400);
    click(&mut window, "Match the rest of the text");
    assert!(title(&window, clip).parts().as_slice().is_empty());
    click(&mut window, "Style the whole text");
    assert!(window.query_by_label("Styling “два”").is_none());
}

#[test]
fn a_layer_switch_opens_its_rows() {
    let (mut window, clip) = window("Привет");
    assert!(window.query_by_label("Roundness").is_none());
    press(&mut window, SWITCH, "Background");
    assert!(title(&window, clip).style().look.is_on(TextLayer::Plate));
    assert!(window.query_all_by_label("Roundness").next().is_some());
    click(&mut window, "Words");
}

/// Как выделять произносимое слово, выбирают в строке, которая появляется вместе с самим выделением.
#[test]
fn the_shape_of_a_spoken_word_is_chosen() {
    use crate::model::text::SpokenShape;
    let (mut window, clip) = window("Привет");
    press(&mut window, SWITCH, "Spoken word");
    let shape = |window: &Window| title(window, clip).style().look.spoken.shape;
    let before = shape(&window);
    let other = SpokenShape::ALL.into_iter().find(|own| *own != before);
    let other = other.expect("видов выделения больше одного");
    press(&mut window, Role::ComboBox, "Highlight");
    click(&mut window, other.label());
    assert_eq!(shape(&window), other);
}

#[test]
fn a_project_with_an_absent_font_names_it() {
    let (mut window, clip) = window("Привет");
    let edit = crate::model::text::TextEdit::Font(crate::model::text::FontChange::Family(
        "Нет такого".to_owned(),
    ));
    window.state_mut().apply_actions(vec![EditorAction::Command(
        crate::editor::EditorCommand::EditClipText { clip, edit },
    )]);
    window.run_steps(4);
    assert_eq!(
        super::missing_fonts(window.state().document()),
        ["Нет такого"]
    );
    let warning = "“Нет такого” is not on this computer, so another font is shown.";
    assert!(window.query_by_label(warning).is_some());
}

/// Строка сообщений одна: о пропавших видео она обязана сказать вместе со шрифтом.
#[test]
fn an_absent_font_does_not_hide_absent_files() {
    use crate::{
        model::ids::MediaId,
        session::project::{ProjectFile, SaveEvent},
    };
    let (mut window, clip) = window("Привет");
    let edit = crate::model::text::TextEdit::Font(crate::model::text::FontChange::Family(
        "Нет такого".to_owned(),
    ));
    let app = window.state_mut();
    app.apply_actions(vec![EditorAction::Command(
        crate::editor::EditorCommand::EditClipText { clip, edit },
    )]);
    let document = app.document().clone().into();
    let parting = app.controller.host().parting_with_all();
    app.apply_save_events(&mut vec![SaveEvent::ProjectOpened {
        file: Box::new(ProjectFile {
            path: "film.fcreator".into(),
            place: crate::project_file::OwnFile::at("film.fcreator".as_ref(), &Default::default())
                .into(),
            copy: None,
            document,
            identity: None,
            view: Default::default(),
            written_at: None,
            lost: vec![crate::project_file::LostFile {
                media: MediaId::from_value(7),
                path: None,
            }],
            seen: None,
            marks: Default::default(),
            is_older_than_its_file: false,
            untied: vec![clip],
            physics_left_at: Vec::new(),
        }),
        leaving: parting.into(),
    }]);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(
        notice.contains("1 source file is unavailable") && notice.contains("Нет такого"),
        "{notice}"
    );
    // Связь по кругу файл не сохранит, и об этом сказано там же.
    assert!(
        notice.contains("was tied to itself through other clips"),
        "{notice}"
    );
}

/// У разных титров начертание меняется сразу у всех.
#[test]
fn titles_with_different_fonts_get_one_weight() {
    use crate::model::text::{FontChange, TextEdit};
    let (mut window, first) = window("Привет");
    let app = window.state_mut();
    let track = app.document().tracks()[0].id();
    let mut project = app.document().clone();
    let range = TimeRange::new(seconds(5.0), seconds(8.0)).unwrap();
    let second = project
        .add_clip(track, ClipSpec::text("title", "Пока", range))
        .unwrap();
    app.replace_document(project, DocumentOrigin::New);
    app.apply_actions(vec![EditorAction::Command(
        crate::editor::EditorCommand::EditClipText {
            clip: first,
            edit: TextEdit::Font(FontChange::Weight(900)),
        },
    )]);
    app.state.set_selection(&[first, second], false);
    window.run_steps(4);
    window
        .get_all_by_role(Role::ComboBox)
        .rfind(|list| list.value().as_deref() == Some("Mixed"))
        .expect("список начертаний стоит под списком шрифтов")
        .click();
    window.run_steps(6);
    click(&mut window, "Bold Italic");
    for clip in [first, second] {
        let font = &title(&window, clip).style().format.font;
        assert_eq!((font.weight, font.italic), (700, true));
    }
}

/// Картинка всего инспектора: смотрит человек.
#[test]
#[ignore = "пишет картинку в FASTICREATOR_GALLERY"]
fn title_inspector_picture() {
    let folder = std::env::var("FASTICREATOR_GALLERY").expect("папка для картинки");
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let frame = project.settings().frame_size();
    let template = &crate::model::text::ready_templates()[12];
    let spec = ClipSpec::text("title", "Fasticreator", range)
        .with_text_fitted_to(frame)
        .with_text_template(template);
    let clip = project.add_clip(track, spec).unwrap();
    let mut app = EditorApp::for_tests(AppConfig::default());
    app.replace_document(project, DocumentOrigin::New);
    app.state.select_clip(clip);
    app.state.library.tab = crate::library::LibraryTab::Text;
    let mut harness = Harness::builder()
        .renderer(crate::painter::snapshots::renderer())
        .with_size(Vec2::new(1500.0, 3000.0))
        .with_pixels_per_point(1.0)
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    crate::theme::fonts::install(&harness.ctx);
    harness.run_steps(16);
    let folder = folder.as_str();
    let shot = |harness: &mut Window, name: &str| {
        harness
            .render()
            .unwrap()
            .save(format!("{folder}/{name}.png"))
            .unwrap();
    };
    shot(&mut harness, "plain");
    for layer in ["Background", "Shadow"] {
        press(&mut harness, SWITCH, layer);
    }
    harness
        .render()
        .unwrap()
        .save(format!("{folder}/inspector.png"))
        .unwrap();
    press(&mut harness, Role::ComboBox, "Font");
    harness.run_steps(6);
    harness
        .render()
        .unwrap()
        .save(format!("{folder}/fonts.png"))
        .unwrap();
}

/// Строки титра сбрасываются по одной к обычному титру.
#[test]
fn title_rows_return_to_the_plain_title() {
    let (mut window, clip) = window("Hello");
    // Размер нового титра подобран под кадр: сбрасывать его некуда.
    assert!(window.query_by_label("Reset Size").is_none());
    let edits = [
        TextEdit::Values(vec![(TextParameter::LetterSpacing, 30.0)]),
        TextEdit::Ink {
            ink: TextInk::Fill,
            color: TextColor::BLACK,
        },
    ];
    for edit in edits {
        let command = EditorCommand::EditClipText { clip, edit };
        window.state_mut().controller.apply(command).unwrap();
    }
    window.run_steps(3);
    click(&mut window, "Reset Letter spacing");
    let style = title(&window, clip).style().clone();
    assert_eq!(style.format.letter_spacing, 0.0);
    assert_eq!(style.look.color, TextColor::BLACK, "только своё");
    click(&mut window, "Reset Color");
    assert_eq!(title(&window, clip).style().look.color, TextColor::WHITE);
}

/// Место текста: ручки появляются тогда, когда они нужны, и правка доходит до документа.
#[test]
fn a_long_title_can_shrink_instead_of_wrapping() {
    let (mut window, clip) = window("A very long name of a very important person");
    assert!(window.query_all_by_label("Not below").count() == 0);
    click(&mut window, "Shrink");
    assert_eq!(title(&window, clip).style().room.overflow, Overflow::Shrink);
    assert!(window.query_all_by_label("Not below").count() > 0);
    click(&mut window, "Let it be");
    assert_eq!(title(&window, clip).style().room.overflow, Overflow::Free);
    assert!(window.query_all_by_label("Longest line").count() == 0);
    undo(&mut window);
    assert_eq!(title(&window, clip).style().room.overflow, Overflow::Shrink);
}

/// Выровняли влево — титр остался на месте, а новые буквы растут от его левого края.
#[test]
fn a_left_aligned_title_grows_to_the_right() {
    let (mut window, clip) = window("Anna");
    let side = |window: &Window, across: f32| {
        let area = area_on_frame(
            window.state().document(),
            &[clip],
            Time::ZERO,
            window.state().controller.knowledge(),
        )
        .unwrap();
        area.center.x + area.size.x * across
    };
    let mut turned = ClipStyle::default();
    turned.rotation = 30.0;
    turned.pos_x = -200.0;
    let style = EditorCommand::SetClipStyle {
        clip,
        style: turned,
    };
    window.state_mut().apply_command(style);
    let before = (side(&window, -0.5), side(&window, 0.5));
    press(&mut window, Role::Button, "Left");
    let after = (side(&window, -0.5), side(&window, 0.5));
    assert!((before.0 - after.0).abs() < 0.5 && (before.1 - after.1).abs() < 0.5);
    let document = window.state().document();
    let mut style = document.clip(clip).unwrap().style().clone();
    style.rotation = 0.0;
    let still = EditorCommand::SetClipStyle { clip, style };
    window.state_mut().apply_command(still);
    let before = (side(&window, -0.5), side(&window, 0.5));
    let longer = TextEdit::Write("Anna Petrovskaya".to_owned());
    let edit = EditorCommand::EditClipText { clip, edit: longer };
    window.state_mut().apply_command(edit);
    let after = (side(&window, -0.5), side(&window, 0.5));
    assert!((before.0 - after.0).abs() < 1.0, "{before:?} и {after:?}");
    assert!(after.1 > before.1 + 100.0);
    // Держать можно и за другой край: на месте теперь правый.
    // Точку показывает сам список: по его значению его и находят.
    press_value(&mut window, "Auto");
    press(&mut window, Role::Button, "Hold: Right");
    let shorter = TextEdit::Write("Anna".to_owned());
    let edit = EditorCommand::EditClipText {
        clip,
        edit: shorter,
    };
    window.state_mut().apply_command(edit);
    assert!((side(&window, 0.5) - after.1).abs() < 1.0);
}

/// Счёт включают одной кнопкой: число сразу бежит от нуля, а выключенный не оставляет следов.
#[test]
fn a_number_counts_up_by_one_switch() {
    let (mut window, clip) = window("12 500");
    window.state_mut().follow_motion_settings();
    let switch = |window: &mut Window| {
        press(window, Role::CheckBox, "Count up");
    };
    let before = title(&window, clip).clone();
    switch(&mut window);
    let counting = title(&window, clip);
    assert!(counting.style().counter.enabled);
    let keys = counting.keyframes().track(TextParameter::Counted).unwrap();
    let keys: Vec<_> = keys.keys().iter().map(|key| (key.at, key.value)).collect();
    assert_eq!(keys, [(Time::ZERO, 0.0), (seconds(1.5), 100.0)]);
    assert!(window.query_all_by_label("From").next().is_some());
    switch(&mut window);
    assert_eq!(title(&window, clip), &before);
    // Без числа считать нечего.
    let (window, _) = self::window("Hello");
    assert!(window.query_all_by_label("Count up").next().is_none());
}
