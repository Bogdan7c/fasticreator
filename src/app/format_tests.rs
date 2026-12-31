//! Форматы кадра руками: кнопка нового, ряд над плеером, зона площадки, посадка клипа и экспорт.
use super::{
    editing_tests::{Window, seconds},
    random_edits_tests::drag,
    sound_tests,
};
use crate::{
    editor::EditorCommand,
    model::{
        clip_style::ClipStyle,
        ids::ClipId,
        keyframe::StyleParameter,
        project::{Clip, ClipSpec, FrameEdit, TrackKind},
        settings::FrameAspectPreset,
        time::{Time, TimeRange},
    },
    state::{key_desk::KeyframeSelection, last_choice::LastChoice},
    test_support::TempDir,
};
use egui_kittest::kittest::Queryable as _;

fn shows(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

fn window_with_title() -> (Window, ClipId) {
    let mut window = Window::new();
    // Высокое окно: все ручки видны без прокрутки.
    window.harness.set_size(egui::vec2(1360.0, 1900.0));
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let mut style = ClipStyle::default();
    style.pos_y = 400.0;
    let spec = ClipSpec::text("Name", "Anna", span).with_style(style);
    window
        .app()
        .apply_command(EditorCommand::ConnectClip { spec });
    window.settle();
    let title = window.clips(TrackKind::Text)[0].id();
    (window, title)
}

#[test]
fn a_new_format_is_shown_and_keeps_its_own_place() {
    let (mut window, title) = window_with_title();
    window.click("New format");
    window.click("9:16  ·  1080×1920");
    assert!(shows(&window, "16:9"));
    let size = |window: &mut Window| window.app().document().settings().frame_size().label();
    assert_eq!(size(&mut window), "1080×1920");

    window.app().state.select_clip(title);
    window.settle();
    assert!(shows(&window, "Show in 9:16") && !shows(&window, "Different in “9:16”"));
    window.click_control("Show in 9:16");
    assert!(shows(&window, "Different in “9:16”"));
    window.click_control("16:9");
    assert!(window.app().document().clip(title).unwrap().enabled());
    assert!(!shows(&window, "Show in 9:16"));
    window.click_control("9:16");
    window.click("Reset");
    assert!(!shows(&window, "Different in “9:16”"));
    assert!(window.app().document().clip(title).unwrap().enabled());
}

/// Ключи места у формата свои. Ключ выбрали в основном кадре и открыли 9:16: на том же времени стоит другой, и Delete его не стирает.
#[test]
fn a_key_chosen_in_one_format_is_not_chosen_in_another() {
    let (mut window, title) = window_with_title();
    let (parameter, at) = (StyleParameter::Rotation.into(), seconds(1.0));
    let set = |window: &mut Window, value: f32| {
        let value = value.into();
        window.app().apply_command(EditorCommand::SetClipKeyframe {
            clip: title,
            parameter,
            at,
            value,
        });
        window.settle();
    };
    set(&mut window, 10.0);
    window.click("New format");
    window.click("9:16  ·  1080×1920");
    set(&mut window, 50.0);
    window.click_control("16:9");
    window.app().state.toggle_key_panel();
    window.app().state.select_clip(title);
    let key = KeyframeSelection {
        clip: title,
        parameter,
        at,
    };
    window.app().state.choose_keys(vec![key]);
    window.settle();
    assert_eq!(window.app().state.last_choice(), LastChoice::Keys);
    window.click_control("9:16");
    window.press(egui::Modifiers::NONE, egui::Key::Delete);
    let clip = window.app().document().clip(title).unwrap();
    let track = clip.keyframe_track(parameter).unwrap();
    assert!(track.key_at(at).is_some(), "стёрт ключ другого формата");
}

/// Громкость крутят, глядя на вертикальный кадр: картинка основного от этого не сдвигается и не растёт.
#[test]
fn turning_the_volume_in_a_format_leaves_the_main_frame_alone() {
    let mut window = sound_tests::window();
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    window.app().apply_command(EditorCommand::Frames(add));
    window.settle();
    assert!(window.app().document().worn_format().is_some());
    let clips = |window: &mut Window| -> Vec<Clip> {
        let document = window.app().controller.confirmed_document();
        document.clips_everywhere().cloned().collect()
    };
    let before = clips(&mut window);
    let grip = sound_tests::on_line(&window, 1.0);
    let down = grip + egui::Vec2::Y * 6.0;
    drag(&mut window, grip, &[down], egui::Modifiers::NONE);

    let after = clips(&mut window);
    let quieter = after.iter().zip(&before).filter(|(now, was)| now != was);
    let quieter: Vec<_> = quieter.collect();
    let [(now, was)] = quieter[..] else {
        panic!("тронут не один клип: {}", quieter.len());
    };
    assert!(now.style().volume < was.style().volume);
    let mut same = now.style().clone();
    same.volume = was.style().volume;
    assert_eq!(same, *was.style());
    assert_eq!((now.enabled(), now.frames()), (true, was.frames()));
}

/// Прозрачность у форматов общая, поэтому и сбрасывают её к обычной, а место — к посчитанному.
#[test]
fn reset_in_a_format_returns_the_place_the_editor_chose() {
    let (mut window, title) = window_with_title();
    window.click("New format");
    window.click("9:16  ·  1080×1920");
    let auto = window.app().document().clip(title).unwrap().style().clone();
    let mut style = auto.clone();
    style.pos_y = -200.0;
    style.scale = 150.0;
    style.opacity = 30.0;
    let clip = title;
    window
        .app()
        .apply_command(EditorCommand::SetClipStyle { clip, style });
    window.app().state.select_clip(title);
    window.settle();
    window.click("Reset Scale");
    window.click("Reset Position");
    window.click("Reset Opacity");
    let now = window.app().document().clip(title).unwrap().style().clone();
    assert_eq!(now, auto);
    assert!(!shows(&window, "Different in “9:16”"));
}

#[test]
fn a_safe_zone_is_chosen_in_the_player() {
    let (mut window, title) = window_with_title();
    window.click("New format");
    window.click("9:16  ·  1080×1920");
    let place = |window: &mut Window| window.app().document().clip(title).unwrap().style().pos_y;
    let before = place(&mut window);
    window.click("Safe zone");
    window.click("Reels");
    let zone = window.app().document().shown_zone().unwrap().name.clone();
    assert_eq!(zone, "Reels");
    assert!(place(&mut window) < before - 300.0);
    // В основном кадре зона своя.
    window.click_control("16:9");
    assert!(window.app().document().shown_zone().is_none());
}

/// Один клик выводит все форматы: у каждого свой файл, свой размер и свой монтаж.
#[test]
fn chosen_formats_are_exported_together() {
    let (mut window, title) = window_with_title();
    window.app().gets_ready_to_export();
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    window.app().apply_command(EditorCommand::Frames(add));
    window.settle();
    let hide = EditorCommand::SetClipsEnabled {
        clips: vec![title],
        enabled: false,
        links: crate::model::project::LinkPolicy::IgnoreLinks,
    };
    window.app().apply_command(hide);
    let folder = TempDir::new("format-export");
    window.app().open_export();
    let file = folder.path().join("film.mp4");
    window.app().export_ui.set_output(&file);
    window.settle();
    // Открыт вертикальный: он и выбран. Добавляется основной.
    let chips = window.harness.get_all_by_label("16:9");
    chips.last().unwrap().click();
    window.settle();
    window.click("Export video");
    window.app().waits_for_exports();
    let jobs: Vec<_> = {
        let queue = window.app().exports.queue();
        let jobs = queue.jobs().iter();
        jobs.map(|job| {
            let snapshot = job.snapshot();
            let request = snapshot.request();
            let title = snapshot.project().clip(title).unwrap().enabled();
            let name = request.output.file_name().unwrap().to_string_lossy();
            let frame = snapshot.project().settings().frame_size();
            assert_eq!(frame, request.frame_size);
            (name.into_owned(), frame.label(), title)
        })
        .collect()
    };
    let expected = [
        ("film 16x9.mp4", "1920×1080", true),
        ("film 9x16.mp4", "1080×1920", false),
    ];
    let expected = expected.map(|(name, size, title)| (name.to_owned(), size.to_owned(), title));
    assert_eq!(jobs, expected);
}

/// Чему в узкой шапке не хватило места, то лежит в меню просмотра, а не под соседними кнопками.
#[test]
fn a_narrow_header_hides_nothing_under_its_buttons() {
    let (mut window, _) = window_with_title();
    let names = [
        "New format",
        "9:16",
        "Safe zone",
        "Original",
        "Compare",
        "Scopes",
    ];
    for with_format in [false, true] {
        if with_format {
            let add = FrameEdit::Add {
                size: FrameAspectPreset::Portrait.frame_size(),
                name: String::new(),
            };
            window.app().apply_command(EditorCommand::Frames(add));
        }
        for width in [1900.0, 1360.0, 1200.0, 1050.0, 960.0, 900.0] {
            window.harness.set_size(egui::vec2(width, 780.0));
            window.settle();
            let header = window.harness.get_by_label("Preview options").rect();
            let mut taken: Vec<egui::Rect> = names
                .iter()
                .flat_map(|name| window.harness.query_all_by_label(name))
                .map(|node| node.rect())
                .filter(|place| (place.center().y - header.center().y).abs() < 4.0)
                .collect();
            taken.sort_by(|one, other| one.left().total_cmp(&other.left()));
            for pair in taken.windows(2) {
                assert!(pair[0].right() <= pair[1].left(), "{width}: {pair:?}");
            }
        }
    }
    // Самое узкое окно: формат выбирают и заводят в меню.
    window.click("Preview options");
    window.click_control("16:9");
    assert!(window.app().document().worn_format().is_none());
    window.click("Preview options");
    window.click("1:1  ·  1080×1080");
    assert_eq!(window.app().document().formats().iter().count(), 2);
}
