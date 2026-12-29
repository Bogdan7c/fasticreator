//! Таблица цвета так, как ею пользуется человек: от файла .cube до кадра, инспектора и проекта.
use super::creative_actions::EffectDestination;
use super::editing_tests::{Window, seconds};
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::shelves::Shelves;
use crate::engine::{automation::SoundAutomation, build_timeline, plan::PlaybackPlan};
use crate::model::creative::EffectKind;
use crate::model::keyframe::KeyframeParameter;
use crate::model::lut::LutSettings;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed};
use crate::model::source_color::SourceColor;
use crate::model::time::{Time, TimeRange};
use crate::project_file::{decode, encode};
use crate::test_support::DirectEdits;
use crate::test_support::{TempDir, knob};
use color::{LutInput, Profile};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, media, read_pixels},
    timeline::PixelSize,
};
use std::collections::HashSet;

const SONY: SourceColor = SourceColor::Profile(Profile::SLog3Cine);

/// Таблица из двух точек по оси, где цвет каждого угла даёт `color`.
fn cube(color: impl Fn([u32; 3]) -> [u32; 3]) -> String {
    let corners = (0..8).map(|index| color([index & 1, index >> 1 & 1, index >> 2]));
    let lines = corners.map(|[red, green, blue]| format!("{red} {green} {blue}\n"));
    "LUT_3D_SIZE 2\n".to_owned() + &lines.collect::<String>()
}

/// Окно с выбранным клипом, снятым с профилем `source`, и таблицей `name` на нём.
fn with_table(name: &str, source: SourceColor) -> Window {
    let mut window = Window::new();
    let clip = window.video(0);
    let folder = TempDir::new("lut-window");
    let file = folder.path().join(name);
    std::fs::write(&file, cube(|corner| corner)).unwrap();
    let app = window.app();
    let sources = vec![app.document().media_sources()[0].id()];
    let color = EditorCommand::SetSourceColor {
        sources,
        color: source,
    };
    app.apply_actions(vec![EditorAction::Command(color)]);
    app.state.select_clip(clip);
    app.add_lut(EffectDestination::Clips(vec![clip]), file);
    app.follow_shelves();
    window.settle();
    window
}

fn settings(window: &mut Window) -> LutSettings {
    let clip = window.video(0);
    let clip = window.app().document().clip(clip).unwrap();
    match clip.effects().instances()[0].kind() {
        EffectKind::Lut(settings) => settings.clone(),
        other => panic!("{other:?}"),
    }
}

/// Меняет вход таблицы в инспекторе: в списке сейчас стоит `shown`.
fn choose_input(window: &mut Window, shown: &str, wanted: &str) {
    let list = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        // Такая же подпись бывает у профиля самого клипа, он выше.
        let list = lists.rfind(|node| node.accesskit_node().value().as_deref() == Some(shown));
        act(&list.unwrap_or_else(|| panic!("нет списка «{shown}»")));
    };
    list(window, |list| list.scroll_to_me());
    window.settle();
    list(window, |list| list.click());
    window.settle();
    window.harness.get_by_label(wanted).scroll_to_me();
    window.settle();
    window.click(wanted);
}

#[test]
fn a_developing_table_gets_log_from_a_developed_clip() {
    let mut window = with_table("SLog3SGamut3.CineToLC-709.cube", SONY);
    let log = LutInput::Log(Profile::SLog3Cine);
    assert_eq!(settings(&mut window).input(), log);
    let warning = |window: &Window| {
        let text = window.harness.query_by_label_contains("developed twice");
        text.is_some()
    };
    assert!(!warning(&window));

    choose_input(&mut window, "S-Log3 / S-Gamut3.Cine", "Picture as shown");
    assert_eq!(settings(&mut window).input(), LutInput::Screen);
    assert!(warning(&window), "двойную проявку надо назвать");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(settings(&mut window).input(), log);
    assert!(!warning(&window));
}

#[test]
fn a_look_or_an_undeveloped_file_keeps_the_picture_as_shown() {
    for (name, source) in [
        ("Teal and orange.cube", SONY),
        ("SLog3SGamut3.CineToLC-709.cube", SourceColor::AsRecorded),
    ] {
        let mut window = with_table(name, source);
        assert_eq!(settings(&mut window).input(), LutInput::Screen, "{name}");
        let warning = window.harness.query_by_label_contains("developed twice");
        assert!(warning.is_none(), "{name}");
    }
}

/// Файл .cube удалили, проект закрыли и открыли: таблица по-прежнему меняет кадр, а её сила
/// идёт по ключам.
#[test]
fn a_table_lives_in_the_project_without_its_file() {
    const FRAME: PixelSize = PixelSize {
        width: 640,
        height: 360,
    };
    let picture = media(
        "lut-orange.png",
        "-f lavfi -i color=0xff8000:s=640x360,format=rgb24 -frames:v 1",
    );
    let mut project = Project::new(Default::default());
    let path = picture.to_str().unwrap();
    let streams = MediaStreams {
        video: true,
        audio: false,
    };
    let spec = MediaSourceSpec::new("orange.png", streams, seconds(4.0)).with_path(path);
    let source = project.add_source(spec).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::media("orange.png", source, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(spec, place).unwrap();

    let mut app = super::EditorApp::for_tests(crate::config::AppConfig::default());
    app.replace_document(project, crate::editor::DocumentOrigin::New);
    let clip = app.document().tracks()[0].clips()[0].id();
    let folder = TempDir::new("lut-project");
    let file = folder.path().join("swap.cube");
    // Красный и синий меняются местами.
    std::fs::write(&file, cube(|[red, green, blue]| [blue, green, red])).unwrap();
    app.add_lut(EffectDestination::Clips(vec![clip]), file.clone());
    app.follow_shelves();
    std::fs::remove_file(&file).unwrap();
    let effect = app.document().clip(clip).unwrap().effects().instances()[0].id();
    let parameter = KeyframeParameter::Effect {
        effect,
        key: knob("strength"),
    };
    for (at, value) in [(1.0, 0.0), (3.0, 100.0)] {
        let key = EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at: seconds(at),
            value: value.into(),
        };
        app.apply_actions(vec![EditorAction::Command(key)]);
    }

    let reopened = decode(&encode(app.document()).unwrap()).unwrap();
    assert_eq!(&reopened, app.document());
    let plan = PlaybackPlan::snapshot(&reopened).unwrap();
    let shelf = Shelves::within("unused");
    let timeline = build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        &shelf,
        &Default::default(),
    );
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut color_at = |at: f64| {
        let at = crate::engine::to_media_time(seconds(at));
        let frame = renderer.render(&timeline, at, FRAME).unwrap();
        assert_eq!(frame.issues, []);
        read_pixels(&frame).at(0.5, 0.5)
    };
    for (at, expected) in [
        (0.5, [255, 128, 0]),
        (2.0, [128, 128, 128]),
        (3.5, [0, 128, 255]),
    ] {
        let actual = color_at(at);
        let gap = actual.iter().zip(expected).map(|(a, b)| a.abs_diff(b));
        assert!(gap.max() <= Some(2), "{at}: {actual:?} вместо {expected:?}");
    }
}
