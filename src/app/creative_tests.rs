//! Плитки каталога целиком: нажатие в библиотеке → команда → клип документа → движок.

use super::EditorApp;
use super::creative_actions::EffectDestination;
use super::tests::{raw_input, run_frame_output, run_headless_click, text_center};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::library::{EffectShelf, LibraryTab};
use crate::model::creative::EffectKind;
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::ClipId;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::motion::Edge;
use crate::model::project::{ClipSpec, LinkPolicy, MediaPlace, NewTrackPlace, Speed};
use crate::model::text::TextKind;
use crate::model::time::{Time, TimeRange};
use crate::test_support::DirectEdits;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::timeline::AudioEffect;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

pub(super) fn empty_app() -> EditorApp {
    let settings = crate::model::settings::ProjectSettings::default();
    let document = crate::model::project::Project::new(settings);
    EditorApp::for_tests_with_project(AppConfig::default(), document)
}

/// Видео со звуком, разрезанное посередине: две связанные пары клипов встык.
pub(super) fn cut_video_app() -> (EditorApp, Vec<ClipId>) {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let mut document =
        crate::model::project::Project::new(crate::model::settings::ProjectSettings::default());
    let media = document
        .add_source(
            MediaSourceSpec::new(
                "talk.mp4",
                MediaStreams {
                    video: true,
                    audio: true,
                },
                seconds(10.0),
            )
            .with_path("/tmp/talk.mp4"),
        )
        .unwrap();
    app.replace_document(document, crate::editor::DocumentOrigin::New);
    app.apply_actions(vec![EditorAction::Command(EditorCommand::InsertMedia {
        spec: ClipSpec::media(
            "talk.mp4",
            media,
            TimeRange::new(Time::ZERO, seconds(8.0)).unwrap(),
            Time::ZERO,
            Speed::NORMAL,
        ),
        place: MediaPlace::NewTrack(NewTrackPlace::Bottom),
    })]);
    let video = clips(&app, EffectTarget::Picture)[0];
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SplitClips {
        clips: vec![video],
        at: seconds(4.0),
        links: LinkPolicy::PreserveLinks,
    })]);
    let pictures = clips(&app, EffectTarget::Picture);
    assert_eq!(pictures.len(), 2);
    (app, pictures)
}

fn clips(app: &EditorApp, target: EffectTarget) -> Vec<ClipId> {
    app.document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|clip| clip.accepts_effects_on(target))
        .map(|clip| clip.id())
        .collect()
}

fn click_tile(app: &mut EditorApp, tab: LibraryTab, label: &str) {
    app.state.library.select_tab(tab);
    let context = Context::default();
    let frame = run_frame_output(&context, app, raw_input(Vec::new(), 0.0));
    let at = text_center(&frame.shapes, label).unwrap_or_else(|| panic!("no tile {label}"));
    run_headless_click(&context, app, at);
}

#[test]
fn title_and_subtitle_tiles_create_text_of_their_kind() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    for (tab, label, subtitle) in [
        (LibraryTab::Text, "Title", false),
        (LibraryTab::Subtitles, "Subtitle", true),
    ] {
        click_tile(&mut app, tab, label);
        let clip = app
            .state
            .selection()
            .primary()
            .expect("new text is selected");
        let kind = app
            .document()
            .clip(clip)
            .unwrap()
            .text_presentation()
            .unwrap()
            .kind();
        assert_eq!(matches!(kind, TextKind::Subtitle { .. }), subtitle);
    }
}

#[test]
fn picture_and_sound_effects_find_their_half_of_a_linked_pair_and_reach_the_engine() {
    let (mut app, pictures) = cut_video_app();
    app.state.select_clip(pictures[0]);
    click_tile(&mut app, LibraryTab::Effects, "Gaussian blur");
    app.state.select_clip(pictures[0]);
    app.add_effect_to_selection(EffectKind::from(BuiltInEffect::Compressor));
    let sound = app.document().linked_partners(pictures[0])[0];
    let kinds = |id| {
        app.document()
            .clip(id)
            .unwrap()
            .effects()
            .instances()
            .iter()
            .map(|effect| effect.kind().label().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(pictures[0]), ["Gaussian blur"]);
    assert_eq!(kinds(sound), ["Compressor"]);

    let timeline = app.fake_playback().state().timeline.clone();
    let clip = timeline.visual_clip(pictures[0].value()).unwrap();
    let start = clip.range.start;
    let shown = clip.effects.at(start);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        crate::test_support::engine_knob(&shown[0].effect, "radius"),
        20.0
    );
    let audio = timeline
        .audio_clips
        .iter()
        .find(|clip| clip.id == sound.value())
        .unwrap();
    assert_eq!(
        *audio.effects.at(audio.range.start),
        [AudioEffect::Compressor {
            threshold_db: -20.0,
            ratio: 4.0
        }]
    );
}

/// Добавленный эффект сразу на виду: инспектор открывает его вкладку и прокручивает к нему.
/// Выбранную потом вкладку он обратно не переключает.
#[test]
fn an_added_effect_is_brought_into_view() {
    let (mut app, pictures) = cut_video_app();
    let sound = app.document().linked_partners(pictures[0])[0];
    app.state.set_selection(&[pictures[0], sound], false);
    let size = egui::vec2(1360.0, 780.0);
    let mut window = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    window.step();
    for effect in [BuiltInEffect::Compressor, BuiltInEffect::Vignette] {
        let kind = EffectKind::from(effect);
        let label = kind.label().to_owned();
        assert_eq!(window.query_all_by_label(&label).count(), 0);
        window.state_mut().add_effect_to_selection(kind);
        // Прокрутка в egui плавная: ей нужно время.
        for _ in 0..60 {
            window.step();
        }
        let shown = window
            .query_all_by_label(&label)
            .any(|node| node.rect().min.y > 40.0 && node.rect().max.y < size.y - 60.0);
        assert!(shown, "{label} не видно");
    }
    // Первая такая кнопка — вкладка библиотеки, вторая — вкладка инспектора.
    window
        .query_all_by_role_and_label(egui::accesskit::Role::Button, "Audio")
        .max_by(|left, right| left.rect().min.x.total_cmp(&right.rect().min.x))
        .unwrap()
        // Вкладки прокручены за край панели, мышью туда не попасть.
        .click_accesskit();
    window.step();
    window.step();
    assert!(window.query_all_by_label("Compressor").count() > 0);
}

#[test]
fn effect_without_a_suitable_clip_explains_itself() {
    let mut app = empty_app();
    app.state.clear_selection();
    let before = app.document().clone();
    let effect = |effect| EffectKind::from(effect);
    app.add_effect_to_selection(effect(BuiltInEffect::Tint));
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("An effect layer changes what is beneath it. Add a clip to the timeline first.")
    );
    click_tile(&mut app, LibraryTab::Text, "Title");
    let with_title = app.document().clone();
    app.add_effect_to_selection(effect(BuiltInEffect::Equalizer));
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("This clip has no sound.")
    );
    assert_ne!(before, with_title);
    assert_eq!(app.document(), &with_title);
}

#[test]
fn transition_joins_picture_and_sound_and_choosing_another_replaces_it() {
    let (mut app, pictures) = cut_video_app();
    // Выделен один клип: склейку приложение находит само.
    app.state.select_clip(pictures[1]);
    app.state.library.effect_shelf = EffectShelf::Transitions;
    click_tile(&mut app, LibraryTab::Effects, "Slide");
    assert_eq!(app.document().transitions().len(), 2, "картинка и её звук");

    app.state.select_clip(pictures[0]);
    app.add_library_transition(crate::test_support::knob("wipe"));
    assert_eq!(app.document().transitions().len(), 2);
    let timeline = app.fake_playback().state().timeline.clone();
    let shown: Vec<_> = timeline
        .visual_tracks
        .iter()
        .flat_map(|track| &track.transitions)
        .collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].settings.effect().id().as_str(), "wipe");
    assert_eq!(shown[0].range.start.as_secs_f64(), 3.5);
    assert_eq!(shown[0].range.end.as_secs_f64(), 4.5);
    app.apply_actions(vec![EditorAction::Undo, EditorAction::Undo]);
    assert!(app.document().transitions().is_empty());
}

fn window(app: EditorApp) -> Harness<'static, EditorApp> {
    let mut window = Harness::builder()
        .with_size(Vec2::new(1360.0, 780.0))
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    window.step();
    window.step();
    window
}

pub(super) fn drag(window: &mut Harness<'_, EditorApp>, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(from.lerp(to, 0.5)),
        Event::PointerMoved(to),
        button(to, false),
    ] {
        window.event(event);
        window.step();
    }
    window.step();
}

#[test]
fn transition_edge_changes_its_length_and_the_middle_does_not() {
    let (mut app, pictures) = cut_video_app();
    app.state.select_clip(pictures[0]);
    app.add_library_transition(crate::test_support::knob("circle_open"));
    let before = app.document().transitions()[0].duration();
    let mut window = window(app);
    let bar = window
        .get_all_by_label("Transition: Circle open")
        .next()
        .unwrap()
        .rect();
    let duration =
        |window: &Harness<'_, EditorApp>| window.state().document().transitions()[0].duration();

    drag(
        &mut window,
        bar.center(),
        bar.center() + Vec2::new(60.0, 0.0),
    );
    assert_eq!(
        duration(&window),
        before,
        "середина полоски длину не меняет"
    );

    let edge = bar.right_center() - Vec2::new(1.0, 0.0);
    drag(&mut window, edge, edge + Vec2::new(bar.width() / 2.0, 0.0));
    let longer = duration(&window);
    let growth = longer.as_secs_f64() / before.as_secs_f64();
    assert!((1.8..2.2).contains(&growth), "выросло в {growth} раз");

    let sound = window.state().document().transitions()[1].duration();
    assert_eq!(sound, longer, "звук сводится той же длительностью");

    window.state_mut().apply_actions(vec![EditorAction::Undo]);
    assert_eq!(duration(&window), before, "весь жест — одна отмена");
}

/// Delete по выделенному переходу убирает переход, а клипы остаются на месте.
#[test]
fn clicked_transition_is_deleted_without_its_clips() {
    let (mut app, pictures) = cut_video_app();
    app.state.select_clip(pictures[0]);
    app.add_library_transition(crate::test_support::knob("circle_open"));
    app.state.select_clip(pictures[0]);
    let clips = app.document().clip_count();
    let mut window = window(app);
    let bar = window
        .get_all_by_label("Transition: Circle open")
        .next()
        .unwrap()
        .rect();
    drag(&mut window, bar.center(), bar.center());
    assert!(window.state().state.selection().clips().is_empty());
    assert!(window.state().state.selection().transition().is_some());
    // Плитка библиотеки меняет вид именно этого перехода.
    let wipe = crate::test_support::transition("wipe");
    window
        .state_mut()
        .add_library_transition(crate::test_support::knob("wipe"));
    assert_eq!(*window.state().document().transitions()[0].kind(), wipe);

    window.key_press(egui::Key::Delete);
    window.step();
    window.step();
    let app = window.state();
    assert!(app.document().transitions().is_empty());
    assert_eq!(app.document().clip_count(), clips);
    assert_eq!(app.state.selection().transition(), None);
}

#[test]
fn linked_video_and_sound_are_edited_on_their_own_inspector_tabs() {
    let (mut app, pictures) = cut_video_app();
    let sound = app.document().linked_partners(pictures[0])[0];
    app.state.set_selection(&[pictures[0], sound], false);
    let subject = app.document().sole_subject(&[pictures[0], sound]).unwrap();
    assert_eq!(subject.id(), pictures[0], "пара отвечает своей картинкой");
    assert!(app.document().sole_subject(&pictures).is_none());
    let strangers = [pictures[1], sound];
    assert!(
        app.document().sole_subject(&strangers).is_none(),
        "звук чужой"
    );

    let mut window = window(app);
    window.get_by_label("Reset Position & Size");
    // Вкладка библиотеки тоже зовётся Audio, вкладка инспектора правее всех.
    let tab = window
        .get_all_by_label("Audio")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .unwrap();
    tab.click();
    window.step();
    window.step();
    assert!(window.query_by_label("Reset Position & Size").is_none());
}

/// Плашка клипа на дорожке: сверху вниз, слева направо.
pub(super) fn chips(window: &Harness<'_, EditorApp>, name: &str) -> Vec<egui::Rect> {
    let mut chips: Vec<_> = window
        .get_all_by_label_contains(name)
        .map(|node| node.rect())
        // Имя файла есть и в библиотеке, и в инспекторе — они в верхней половине окна.
        .filter(|rect| rect.top() > 440.0)
        .collect();
    chips.sort_by_key(|rect| (rect.top() as i32, rect.left() as i32));
    chips
}

pub(super) fn window_on_tab(app: EditorApp, tab: LibraryTab) -> Harness<'static, EditorApp> {
    let mut app = app;
    app.state.library.tab = tab;
    window(app)
}

#[test]
fn effect_dragged_from_the_library_lands_on_the_clip_under_the_pointer() {
    let (app, pictures) = cut_video_app();
    let mut window = window_on_tab(app, LibraryTab::Effects);
    let tile = window.get_by_label("Vignette").rect().center();
    let second = chips(&window, "talk.mp4")[1].center();
    drag(&mut window, tile, second);
    let effects = |window: &Harness<'_, EditorApp>, clip| {
        let clip = window.state().document().clip(clip).unwrap();
        clip.effects().instances().len()
    };
    assert_eq!(effects(&window, pictures[1]), 1);
    assert_eq!(effects(&window, pictures[0]), 0);

    // Мимо клипов эффект ложится слоем, а клипы остаются как были.
    let clips = window.state().document().clip_count();
    drag(&mut window, tile, second + Vec2::new(0.0, 160.0));
    assert_eq!(effects(&window, pictures[1]), 1);
    assert_eq!(window.state().document().clip_count(), clips + 1);
}

#[test]
fn transition_dragged_to_a_cut_joins_picture_and_sound() {
    let (mut app, _) = cut_video_app();
    app.state.library.effect_shelf = EffectShelf::Transitions;
    let mut window = window_on_tab(app, LibraryTab::Effects);
    let tile = window.get_by_label("Wipe").rect().center();
    let first = chips(&window, "talk.mp4")[0];
    drag(
        &mut window,
        tile,
        first.right_center() - Vec2::new(12.0, 0.0),
    );
    let transitions = window.state().document().transitions();
    assert_eq!(transitions.len(), 2, "картинка и её звук");
    let wipe = crate::test_support::transition("wipe");
    assert!(transitions.iter().all(|item| *item.kind() == wipe));
}

#[test]
fn title_dragged_from_the_library_starts_where_it_was_dropped() {
    let (app, _) = cut_video_app();
    let mut window = window_on_tab(app, LibraryTab::Text);
    let tile = window.get_by_label("Title").rect().center();
    let second = chips(&window, "talk.mp4")[1];
    drag(
        &mut window,
        tile,
        second.left_center() + Vec2::new(1.0, 0.0),
    );
    let top = &window.state().document().tracks()[0];
    let start = top.clips()[0].start().as_secs_f64();
    assert_eq!(top.kind(), crate::model::project::TrackKind::Text);
    assert!((start - 4.0).abs() < 0.1, "титр встал на {start}");
}

#[test]
fn fade_handles_shape_the_clip_by_mouse_in_one_undo_step() {
    let (app, pictures) = cut_video_app();
    let mut window = window(app);
    let chip = chips(&window, "talk.mp4")[0];
    let per_second = chip.width() / 4.0;
    window.event(Event::PointerMoved(chip.center()));
    window.step();
    window.step();
    let fades = |window: &Harness<'_, EditorApp>| {
        let clip = window.state().document().clip(pictures[0]).unwrap();
        Edge::BOTH.map(|edge| clip.edge_motion(edge).as_secs_f64())
    };
    let handle = window
        .get_by_role_and_label(egui::accesskit::Role::Button, "Fade in")
        .rect()
        .center();
    drag(&mut window, handle, handle + Vec2::new(per_second, 0.0));
    let [fade_in, fade_out] = fades(&window);
    assert!((fade_in - 1.0).abs() < 0.05, "нарастание {fade_in}");
    assert_eq!(fade_out, 0.0);

    // Длиннее клипа затухание не станет и на нарастание не зайдёт.
    let handle = window
        .get_by_role_and_label(egui::accesskit::Role::Button, "Fade out")
        .rect()
        .center();
    drag(
        &mut window,
        handle,
        handle - Vec2::new(per_second * 3.8, 0.0),
    );
    let [kept, fade_out] = fades(&window);
    assert_eq!(kept, fade_in);
    assert!((fade_out - (4.0 - fade_in)).abs() < 1e-6);
    let spans = window.state().document().clip(pictures[0]).unwrap();
    assert_eq!(spans.duration(), seconds(4.0), "клип подрезался");

    window.state_mut().apply_actions(vec![EditorAction::Undo]);
    assert_eq!(fades(&window), [fade_in, 0.0], "весь жест — одна отмена");
}

/// Негодная таблица цвета не попадает в монтаж, а пользователь видит причину.
#[test]
fn a_file_that_is_not_a_color_table_is_refused() {
    let (mut app, pictures) = cut_video_app();
    let folder = crate::test_support::TempDir::new("lut");
    let file = folder.path().join("notes.cube");
    std::fs::write(&file, "hello").unwrap();
    app.add_lut(EffectDestination::Clips(vec![pictures[0]]), file.clone());
    app.follow_shelves();
    let clip = app.document().clip(pictures[0]).unwrap();
    assert!(clip.effects().instances().is_empty());
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("notes.cube is not a color lookup table.")
    );

    std::fs::write(&file, "LUT_3D_SIZE 2\n".to_owned() + &"0 0 0\n".repeat(8)).unwrap();
    app.add_lut(EffectDestination::Clips(vec![pictures[0]]), file);
    app.follow_shelves();
    let clip = app.document().clip(pictures[0]).unwrap();
    assert_eq!(clip.effects().instances().len(), 1);
}
