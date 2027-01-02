//! Эффект из библиотеки на нескольких выделенных клипах: кто его получил, сколькими отменами он уходит, что сказано человеку и
//! что осталось выделено.
use super::*;
use crate::{
    app::{
        aim_desk::tests::{ON_FACE, drop_tile, stage},
        editing_tests::{PRIMARY, Window, seconds},
        save_tests::app_with_files,
    },
    editor::{DocumentOrigin, EditorAction},
    library::{CreativeEntry, LibraryTab},
    model::{
        effects::BuiltInEffect,
        ids::TrackId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind, TrackState},
        source_color::SourceColor,
        time::{Time, TimeRange},
    },
    test_support::{DirectEdits as _, knob},
    ui::timeline::CreativeDrop,
};
use color::{LutInput, Profile};
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;

const BLUR: &str = "Gaussian blur";

/// Три клипа картинки друг над другом, все под курсором: `[нижняя, средняя, верхняя]`.
pub(crate) fn three_clips(change: impl Fn(&mut Project, [TrackId; 3])) -> (Window, [ClipId; 3]) {
    let mut window = Window::new();
    window.harness.set_size(vec2(1360.0, 1100.0));
    let mut project = Project::new(Default::default());
    let tracks = ["V3", "V2", "V1"].map(|name| project.add_track(TrackKind::Video, name));
    let clips = tracks.map(|track| {
        // У каждого клипа свой файл: так им можно задать разный цвет.
        let name = format!("talk{}.mp4", track.value());
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new(&name, streams, seconds(20.0));
        let source = source.with_path(&format!("/tmp/{name}"));
        let media = project.add_source(source).unwrap();
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let video = MediaKind::Video;
        let speed = Speed::NORMAL;
        let spec = ClipSpec::media_stream("talk", media, video, range, Time::ZERO, speed);
        project.add_clip(track, spec).unwrap()
    });
    change(&mut project, tracks);
    window.app().replace_document(project, DocumentOrigin::New);
    window.app().state.library.select_tab(LibraryTab::Effects);
    window.settle();
    (window, clips)
}

pub(crate) fn select(window: &mut Window, clips: &[ClipId]) {
    window.app().state.set_selection(clips, false);
    window.settle();
}

pub(crate) fn selected(window: &Window) -> Vec<ClipId> {
    window.harness.state().state.selection().clips().to_vec()
}

/// Имена эффектов клипа по порядку.
fn effects(window: &Window, clip: ClipId) -> Vec<String> {
    let document = window.harness.state().document();
    let instances = document.clip(clip).unwrap().effects().instances().iter();
    instances
        .map(|effect| effect.kind().label().to_owned())
        .collect()
}

pub(crate) fn notice(window: &Window) -> Option<&str> {
    window.harness.state().state.last_notice.as_deref()
}

fn click_tile(window: &mut Window, name: &str) {
    let tile = window.harness.get_by_role_and_label(Role::Button, name);
    tile.click();
    window.settle();
}

fn drop_on(window: &mut Window, clip: ClipId) {
    let id = EffectKind::from(BuiltInEffect::GaussianBlur)
        .settings()
        .unwrap()
        .effect()
        .id();
    let target = EffectTarget::Picture;
    let entry = CreativeEntry::Effect { id, target };
    let at = Time::ZERO;
    window
        .app()
        .apply_creative_drop(CreativeDrop::OnClip { entry, clip, at });
    window.settle();
}

fn radius(window: &Window, clip: ClipId) -> f32 {
    let document = window.harness.state().document();
    let effect = &document.clip(clip).unwrap().effects().instances()[0];
    let value = effect.kind().settings().unwrap().value(knob("radius"));
    value.unwrap().number().unwrap()
}

fn has_row(window: &Window, label: &str) -> bool {
    window.harness.query_by_label(label).is_some()
}

#[test]
fn every_selected_clip_gets_the_effect_and_one_undo_takes_it_from_all() {
    let (mut window, [a, b, c]) = three_clips(|_, _| {});
    select(&mut window, &[b, c]);
    let before = window.app().document().clone();
    click_tile(&mut window, BLUR);
    assert_eq!(effects(&window, a), [""; 0]);
    assert_eq!(effects(&window, b), [BLUR]);
    assert_eq!(effects(&window, c), [BLUR]);
    assert_eq!(selected(&window), [b, c]);
    assert_eq!(notice(&window), None, "получили все, говорить не о чем");
    let after = window.app().document().clone();
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(*window.app().document(), before, "одна отмена на всех");
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(*window.app().document(), after);
}

#[test]
fn the_knobs_opened_after_a_drop_change_only_the_clip_under_the_pointer() {
    let (mut window, [a, b, c]) = three_clips(|_, _| {});
    select(&mut window, &[a, b, c]);
    drop_on(&mut window, b);
    for clip in [a, b, c] {
        assert_eq!(effects(&window, clip), [BLUR]);
    }
    assert_eq!(selected(&window), [a, b, c], "бросок не сбивает выделение");
    assert!(has_row(&window, "All 3 selected"));
    let usual = radius(&window, b);
    let slider = window.harness.get_by_role_and_label(Role::Slider, "Radius");
    let slider = slider.rect();
    let at = slider.center() + vec2(slider.width() * 0.2, 0.0);
    window.click_at(at, PRIMARY, Modifiers::NONE);
    window.settle();
    assert!((radius(&window, b) - usual).abs() > 0.5);
    for other in [a, c] {
        assert!((radius(&window, other) - usual).abs() < f32::EPSILON);
    }
    window.click("All 3 selected");
    assert!(!has_row(&window, "All 3 selected"));
    assert_eq!(selected(&window), [a, b, c]);
}

#[test]
fn a_drop_past_the_selection_reaches_only_its_clip() {
    let (mut window, [a, b, c]) = three_clips(|_, _| {});
    select(&mut window, &[a, b]);
    drop_on(&mut window, c);
    assert_eq!(effects(&window, a), [""; 0]);
    assert_eq!(effects(&window, b), [""; 0]);
    assert_eq!(effects(&window, c), [BLUR]);
    assert_eq!(selected(&window), [a, b]);
}

#[test]
fn a_locked_clip_is_passed_over_and_the_person_is_told() {
    let (mut window, [a, b, c]) = three_clips(|project, [first, _, _]| {
        project
            .set_track_state(first, TrackState::Lock(true))
            .unwrap();
    });
    select(&mut window, &[a, b, c]);
    let before = window.app().document().clone();
    drop_on(&mut window, a);
    assert_eq!(effects(&window, a), [""; 0]);
    assert_eq!(effects(&window, b), [BLUR]);
    assert_eq!(effects(&window, c), [BLUR]);
    assert_eq!(
        notice(&window),
        Some("Added to 2 clips. 1 is on a locked track.")
    );
    assert_eq!(selected(&window), [a, b, c]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(*window.app().document(), before);
}

#[test]
fn nothing_changes_when_every_selected_clip_is_locked() {
    let (mut window, clips) = three_clips(|project, tracks| {
        for track in tracks {
            project
                .set_track_state(track, TrackState::Lock(true))
                .unwrap();
        }
    });
    select(&mut window, &clips);
    let before = window.app().document().clone();
    click_tile(&mut window, BLUR);
    assert_eq!(*window.app().document(), before);
    assert!(!window.app().controller.can_undo());
    assert_eq!(
        notice(&window),
        Some("Nothing was added. 3 are on locked tracks.")
    );
    assert_eq!(selected(&window), clips);
}

#[test]
fn a_picture_with_its_sound_counts_as_one_clip() {
    let mut window = Window::new();
    window.seek(4.0);
    let whole = window.video(0);
    window.app().state.select_clip(whole);
    window.press(Modifiers::CTRL, Key::B);
    let pictures = [window.video(0), window.video(1)];
    let sounds: Vec<_> = window.clips(TrackKind::Audio);
    let sounds = [sounds[0].id(), sounds[1].id()];
    let all = [pictures[0], sounds[0], pictures[1], sounds[1]];
    select(&mut window, &all);
    window.app().state.library.select_tab(LibraryTab::Effects);
    // Слова о разрезе к делу не относятся: дальше проверяется, что о пропущенных не говорят ничего.
    window.app().state.last_notice = None;
    window.settle();
    click_tile(&mut window, BLUR);
    window
        .app()
        .add_effect_to_selection(EffectKind::from(BuiltInEffect::Compressor));
    window.settle();
    for picture in pictures {
        assert_eq!(effects(&window, picture), [BLUR]);
    }
    for sound in sounds {
        assert_eq!(effects(&window, sound).len(), 1);
        assert_ne!(effects(&window, sound), [BLUR]);
    }
    assert_eq!(notice(&window), None);
    assert_eq!(selected(&window), all);
}

#[test]
fn a_clip_without_a_picture_is_named() {
    let (mut window, [a, _, _]) = three_clips(|project, _| {
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new("music.wav", streams, seconds(8.0));
        let media = project.add_source(source).unwrap();
        let track = project.add_track(TrackKind::Audio, "A1");
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let audio = MediaKind::Audio;
        let speed = Speed::NORMAL;
        let spec = ClipSpec::media_stream("music", media, audio, range, Time::ZERO, speed);
        project.add_clip(track, spec).unwrap();
    });
    let music = window.clips(TrackKind::Audio)[0].id();
    select(&mut window, &[a, music]);
    click_tile(&mut window, BLUR);
    assert_eq!(effects(&window, a), [BLUR]);
    assert_eq!(effects(&window, music), [""; 0]);
    assert_eq!(notice(&window), Some("Added to 1 clip. 1 has no picture."));
}

#[test]
fn an_effect_dropped_on_a_face_reaches_all_selected_and_follows_only_that_face() {
    let mut window = stage();
    window.app().state.library.select_tab(LibraryTab::Effects);
    window.seek(6.0);
    let whole = window.video(0);
    window.app().state.select_clip(whole);
    window.press(Modifiers::CTRL, Key::B);
    let [under, other] = [window.video(0), window.video(1)];
    select(&mut window, &[other, under]);
    window.seek(1.0);
    let before = window.app().document().clone();
    drop_tile(&mut window, "Pixelate", ON_FACE, Modifiers::NONE);
    let masks = |window: &Window, clip| {
        let document = window.harness.state().document();
        let effects = document.clip(clip).unwrap().effects().instances();
        assert_eq!(effects.len(), 1);
        effects[0].masks().masks().len()
    };
    assert_eq!(masks(&window, under), 1, "лицо закрыто на клипе под рукой");
    assert_eq!(masks(&window, other), 0);
    assert_eq!(selected(&window), [other, under]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(*window.app().document(), before);
}

#[test]
fn a_color_table_gets_the_input_of_each_clip_it_lands_on() {
    let (mut window, [a, b, _]) = three_clips(|_, _| {});
    // Средний клип — другой камеры: его файл не проявлен.
    let document = window.app().document();
    let other = document.clip(b).unwrap().media_source().unwrap();
    let color = EditorCommand::SetSourceColor {
        sources: vec![other],
        color: SourceColor::Profile(Profile::SLog3Cine),
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(color)]);
    window.settle();
    let folder = crate::test_support::TempDir::new("several-lut");
    let file = folder.path().join("SLog3SGamut3.CineToLC-709.cube");
    let table = "LUT_3D_SIZE 2\n".to_owned() + &"0 0 0\n".repeat(8);
    std::fs::write(&file, table).unwrap();
    select(&mut window, &[a, b]);
    window
        .app()
        .add_lut(EffectDestination::Clips(vec![a, b]), file);
    window.app().follow_shelves();
    let input = |window: &Window, clip| {
        let document = window.harness.state().document();
        let effect = &document.clip(clip).unwrap().effects().instances()[0];
        let EffectKind::Lut(settings) = effect.kind() else {
            panic!("таблица")
        };
        settings.input()
    };
    assert_eq!(input(&window, a), LutInput::Screen);
    assert_eq!(input(&window, b), LutInput::Log(Profile::SLog3Cine));
}

/// Файла одного из выделенных нет на диске: остальные эффект получают, а про него сказано.
#[test]
fn a_clip_whose_file_is_gone_is_passed_over() {
    let folder = crate::test_support::TempDir::new("several-lost");
    let mut project = Project::new(Default::default());
    let [there, gone] = ["there.mp4", "gone.mp4"].map(|name| {
        let file = folder.path().join(name);
        std::fs::write(&file, b"synthetic").unwrap();
        file
    });
    let clips = [&there, &gone].map(|file| {
        let path = file.to_str().unwrap();
        let streams = MediaStreams::only(MediaKind::Video);
        let source = MediaSourceSpec::new(path, streams, seconds(8.0)).with_path(path);
        let media = project.add_source(source).unwrap();
        let track = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let video = MediaKind::Video;
        let speed = Speed::NORMAL;
        let spec = ClipSpec::media_stream("clip", media, video, range, Time::ZERO, speed);
        project.add_clip(track, spec).unwrap()
    });
    let saved = folder.path().join("project.fcreator");
    crate::project_file::save_document(
        &project,
        &saved,
        &crate::project_file::AtomicProjectWriter::new(),
    )
    .unwrap();
    std::fs::remove_file(&gone).unwrap();
    let mut app = app_with_files(
        Some(saved),
        None,
        Box::new(crate::project_file::AtomicProjectWriter::new()),
    );
    app.apply_file_choice(crate::ui::file_menu::FileMenuChoice::Open);
    app.wait_for_opening();
    assert_eq!(app.save_flow().unresolved_sources().len(), 1);
    app.state.set_selection(&clips, false);
    app.add_effect_to_selection(EffectKind::from(BuiltInEffect::GaussianBlur));
    let count = |clip| {
        let clip = app.document().clip(clip).unwrap();
        clip.effects().instances().len()
    };
    assert_eq!(clips.map(count), [1, 0]);
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("Added to 1 clip. 1 has a missing file.")
    );
}

/// Таблицу читает другой поток. Пока он читает, дорожку заперли и выбрали другое: кому класть, решается тогда, когда таблица
/// пришла, а выбор человека остаётся его.
#[test]
fn a_table_read_late_looks_at_the_clips_as_they_are_by_then() {
    let (mut window, [a, b, c]) = three_clips(|_, _| {});
    select(&mut window, &[a, b]);
    let folder = crate::test_support::TempDir::new("several-late-lut");
    let file = folder.path().join("look.cube");
    let table = "LUT_3D_SIZE 2\n".to_owned() + &"0 0 0\n".repeat(8);
    std::fs::write(&file, table).unwrap();
    window
        .app()
        .add_lut(EffectDestination::Clips(vec![a, b]), file);
    let document = window.app().document();
    let mut tracks = document.tracks().iter();
    let track = tracks.find(|track| track.clips().iter().any(|clip| clip.id() == a));
    let lock = EditorCommand::SetTrackState {
        track: track.unwrap().id(),
        state: TrackState::Lock(true),
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(lock)]);
    window.app().state.select_clip(c);
    window.app().follow_shelves();
    window.settle();
    assert_eq!(effects(&window, a), [""; 0]);
    assert_eq!(effects(&window, b).len(), 1);
    assert_eq!(effects(&window, c), [""; 0]);
    assert_eq!(selected(&window), [c]);
    assert_eq!(
        notice(&window),
        Some("Added to 1 clip. 1 is on a locked track.")
    );
}

/// Двух клипов с замком хватало, чтобы ручки эффекта на свободном клипе были серыми: о замке спрашивали всё выделение.
#[test]
fn the_narrowed_clip_is_locked_by_its_own_track_only() {
    let (mut window, [a, b, c]) = three_clips(|project, [first, second, _]| {
        for track in [first, second] {
            project
                .set_track_state(track, TrackState::Lock(true))
                .unwrap();
        }
    });
    select(&mut window, &[a, b, c]);
    click_tile(&mut window, BLUR);
    assert_eq!(effects(&window, c), [BLUR]);
    let locked = "Unlock every selected track before editing.";
    assert!(window.harness.query_by_label(locked).is_none());

    let usual = radius(&window, c);
    turn_radius(&mut window, 0.2);
    let turned = radius(&window, c);
    assert!((turned - usual).abs() > 0.5, "ручка живая");
    for other in [a, b] {
        assert_eq!(effects(&window, other), [""; 0]);
    }

    let mut tracks = window.app().document().tracks().iter();
    let track = tracks.find(|track| track.clips().iter().any(|clip| clip.id() == c));
    let lock = EditorCommand::SetTrackState {
        track: track.unwrap().id(),
        state: TrackState::Lock(true),
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(lock)]);
    window.settle();
    assert!(window.harness.query_by_label(locked).is_some());
    turn_radius(&mut window, -0.2);
    assert!((radius(&window, c) - turned).abs() < f32::EPSILON);

    window.click("All 3 selected");
    assert!(window.harness.query_by_label(locked).is_some());
}

/// Щелчок по дорожке ползунка радиуса: `shift` — доля его ширины от середины.
fn turn_radius(window: &mut Window, shift: f32) {
    let slider = window.harness.get_by_role_and_label(Role::Slider, "Radius");
    let slider = slider.rect();
    let at = slider.center() + vec2(slider.width() * shift, 0.0);
    window.click_at(at, PRIMARY, Modifiers::NONE);
    window.settle();
}
