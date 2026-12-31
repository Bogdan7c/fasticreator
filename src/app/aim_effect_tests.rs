//! Плитку эффекта бросают на картинку настоящего окна: чем он ограничен и чем отменяется.
use super::{
    super::{
        aim_desk::tests::{FACE, ON_FACE, drop_tile, finish, order_count, stage, undo},
        editing_tests::{Window, seconds},
        tracking_desk::tests::objects,
    },
    *,
};
use crate::test_support::DirectEdits;
use crate::{
    library::{CardKey, LibraryTab},
    model::{
        mask::{MaskLook, MaskVector},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Speed, TrackKind},
        settings::FrameSize,
        time::{Time, TimeRange},
    },
    state::last_choice::LastChoice,
    workspace::TrackingSettings,
};
use egui::{Key, Modifiers};

const TILE: &str = "Pixelate";

fn effects() -> Window {
    let mut window = stage();
    window.app().state.library.select_tab(LibraryTab::Effects);
    window.settle();
    window
}

/// Маски единственного эффекта клипа.
fn effect_masks(window: &Window, clip: ClipId) -> Vec<MaskShape> {
    let document = window.harness.state().document();
    let effects = document.clip(clip).unwrap().effects().instances();
    let [effect] = effects else {
        panic!("эффект один: {}", effects.len())
    };
    let masks = effect.masks().masks().iter();
    masks.map(|mask| mask.shape()).collect()
}

fn mask_at(window: &Window, clip: ClipId, at: f64) -> MaskLook {
    let document = &window.harness.state().controller.known();
    let clip = document.clip(clip).unwrap();
    let mask = &clip.effects().instances()[0].masks().masks()[0];
    clip.shown_mask_at(
        mask,
        seconds(at),
        &document.sights_of(clip.id(), document.knowledge()),
    )
}

fn is_bare(window: &Window, clip: ClipId) -> bool {
    let document = window.harness.state().document();
    let clip = document.clip(clip).unwrap();
    clip.effects().instances().is_empty()
}

#[test]
fn an_effect_dropped_on_a_face_covers_it_and_follows_it_in_one_undo() {
    let mut window = effects();
    let clip = window.video(0);
    drop_tile(&mut window, TILE, ON_FACE, Modifiers::NONE);
    assert_eq!(effect_masks(&window, clip), [MaskShape::Ellipse]);
    let look = mask_at(&window, clip, 4.0);
    let value = |parameter| look.values.get(parameter);
    assert!((value(MaskParameter::PositionX) - ON_FACE[0]).abs() < 1.0);
    assert!(value(MaskParameter::PositionY).abs() < 1.0);
    // Овал больше рамки лица 192×216.
    assert!((value(MaskParameter::Width) - 192.0 * 1.35).abs() < 2.0);
    assert!((value(MaskParameter::Height) - 216.0 * 1.35).abs() < 2.0);
    assert!(!window.app().state.mask_tool.is_open());
    assert_eq!(window.app().state.selection().clips(), [clip]);
    {
        // Лицо прячут на всём клипе, а не с места броска.
        let state = window.app().fake_tracker.state();
        let order = state.orders.values().next().expect("путь ищут");
        assert_eq!(order.span.start, crate::engine::to_media_time(Time::ZERO));
        assert!((order.outline.center[0] - 0.15).abs() < 1e-3);
    }
    finish(&mut window);
    assert_eq!(objects(&window)[0].1, "Face 1");
    let place = |at| {
        let look = mask_at(&window, clip, at);
        look.values.get(MaskParameter::PositionX)
    };
    // Предмет едет вправо на сотую долю картинки в секунду.
    assert!((place(7.0) - place(4.0) - 0.03 * 1920.0).abs() < 4.0);
    let follow = {
        let document = window.harness.state().document();
        let effect = &document.clip(clip).unwrap().effects().instances()[0];
        *effect.masks().masks()[0].follow().unwrap()
    };
    assert_eq!(follow.when_hidden, WhenHidden::Continue);
    assert!(follow.size && follow.rotation);
    undo(&mut window);
    assert!(is_bare(&window, clip) && objects(&window).is_empty());
}

#[test]
fn an_effect_on_an_object_is_cut_by_its_silhouette() {
    let mut window = effects();
    let clip = window.video(0);
    drop_tile(&mut window, TILE, [-200.0, 60.0], Modifiers::NONE);
    assert_eq!(effect_masks(&window, clip), [MaskShape::Object]);
    let object = {
        let document = window.harness.state().document();
        let effect = &document.clip(clip).unwrap().effects().instances()[0];
        effect.masks().masks()[0].object().unwrap().clone()
    };
    assert_eq!(object.shown_at, seconds(4.0));
    assert!((object.clues[0].at[0] - (0.5 - 200.0 / 1920.0)).abs() < 2e-3);
    assert!(object.reading.is_some(), "взят тот предмет, что светился");
    assert_eq!(
        order_count(&mut window),
        0,
        "силуэт ищет вырезание, а не трекер"
    );
    undo(&mut window);
    assert!(is_bare(&window, clip));
}

#[test]
fn past_a_target_or_with_alt_the_effect_takes_the_whole_clip() {
    for (place, keys) in [
        ([-700.0, -400.0], Modifiers::NONE),
        (ON_FACE, Modifiers::ALT),
    ] {
        let mut window = effects();
        window.app().fake_objects.will_find(&[], 0);
        let clip = window.video(0);
        drop_tile(&mut window, TILE, place, keys);
        assert!(effect_masks(&window, clip).is_empty());
        assert_eq!(order_count(&mut window), 0);
        assert!(!window.app().is_aiming());
    }
}

/// На увеличенном и сдвинутом клипе маска всё равно стоит на лице: лицо найдено на картинке файла.
#[test]
fn on_a_zoomed_clip_the_oval_still_sits_on_the_face() {
    let mut window = effects();
    let clip = window.video(0);
    let document = window.harness.state().document();
    let mut style = document.clip(clip).unwrap().style().clone();
    style.set_scale_axes(200.0, 200.0);
    (style.pos_x, style.pos_y, style.rotation) = (-500.0, 40.0, 0.0);
    let command = EditorCommand::SetClipStyle { clip, style };
    window
        .app()
        .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
    window.settle();
    // Лицо стоит на 288 точках картинки: 288 · 2 − 500.
    drop_tile(&mut window, TILE, [76.0, 40.0], Modifiers::NONE);
    let look = mask_at(&window, clip, 4.0);
    let value = |parameter| look.values.get(parameter);
    assert!((value(MaskParameter::PositionX) - ON_FACE[0]).abs() < 1.0);
    assert!(value(MaskParameter::PositionY).abs() < 1.0);
    let width = FACE.1[0] * 1920.0 * 1.35;
    assert!((value(MaskParameter::Width) - width).abs() < 2.0);
}

/// Эффект достаётся тому клипу, который под рукой, а не нижнему и не верхнему вообще.
#[test]
fn the_clip_under_the_hand_gets_the_effect() {
    let mut window = effects();
    let below = window.video(0);
    let mut document = window.harness.state().document().clone();
    let streams = MediaStreams::only(MediaKind::Video);
    let file = MediaSourceSpec::new("over.mp4", streams, seconds(8.0))
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
        .with_path("/tmp/over.mp4");
    let media = document.add_source(file).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
    let spec = ClipSpec::media("over.mp4", media, range, Time::ZERO, Speed::NORMAL);
    let top = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    document.insert_media(spec, top).unwrap();
    let above = |window: &Window| {
        let clips = window.clips(TrackKind::Video).into_iter();
        let mut over = clips.filter(|clip| clip.name() == "over.mp4");
        over.next().unwrap().id()
    };
    window
        .app()
        .replace_document(document, crate::editor::DocumentOrigin::New);
    window.seek(4.0);
    let over = above(&window);
    // Верхний ряд в списке дорожек первый: уменьшаем тот клип, что закрывает другой.
    let document = &window.harness.state().controller.known();
    let first = document.picture_under(
        seconds(4.0),
        MaskVector::new(0.0, 0.0),
        document.knowledge(),
    );
    let (first, second) = if first == Some(over) {
        (over, below)
    } else {
        (below, over)
    };
    let mut style = document.clip(first).unwrap().style().clone();
    style.set_scale_axes(20.0, 20.0);
    style.pos_x = 700.0;
    let command = EditorCommand::SetClipStyle { clip: first, style };
    window
        .app()
        .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
    window.settle();
    drop_tile(&mut window, TILE, [700.0, 0.0], Modifiers::ALT);
    assert!(!is_bare(&window, first) && is_bare(&window, second));
    drop_tile(&mut window, TILE, [-300.0, 0.0], Modifiers::ALT);
    assert!(!is_bare(&window, second));
}

#[test]
fn an_undone_effect_stops_the_search_and_settings_choose_what_a_hidden_face_does() {
    let mut window = effects();
    let settings = TrackingSettings {
        effect_on_hidden_face: HiddenFace::Fade,
        face_cover: 200,
        ..TrackingSettings::default()
    };
    window.app().change_settings(|own| own.tracking = settings);
    let clip = window.video(0);
    drop_tile(&mut window, TILE, ON_FACE, Modifiers::NONE);
    let width = mask_at(&window, clip, 4.0).values.get(MaskParameter::Width);
    assert!((width - 384.0).abs() < 2.0);
    undo(&mut window);
    window.settle();
    assert_eq!(order_count(&mut window), 0);

    drop_tile(&mut window, TILE, ON_FACE, Modifiers::NONE);
    finish(&mut window);
    let document = window.harness.state().document();
    let effect = &document.clip(clip).unwrap().effects().instances()[0];
    let follow = effect.masks().masks()[0].follow().unwrap();
    assert_eq!(follow.when_hidden, WhenHidden::Fade);
}

/// Пока искали, чем ограничить эффект, человек выбрал карточку. Маска встаёт, но Delete по-прежнему о карточке. Не выбирал ничего — у лица
/// выбран сам эффект, а у предмета маска, которую открыли поправить.
#[test]
fn a_late_mask_does_not_take_the_choice_away() {
    let places = [
        (ON_FACE, MaskShape::Ellipse),
        ([-200.0, 60.0], MaskShape::Object),
    ];
    for (place, shape) in places {
        for chooses in [false, true] {
            let mut window = effects();
            let clip = window.video(0);
            // Ищут медленно: пока лица не нашли, о предмете тоже не решают.
            window.app().fake_faces.state().is_slow = true;
            drop_tile(&mut window, TILE, place, Modifiers::NONE);
            let last = window.app().state.last_choice();
            assert!(matches!(last, LastChoice::Effect { .. }), "{last:?}");
            assert_eq!(effect_masks(&window, clip), []);
            let source = window.app().document().media_sources()[0].id();
            let card = CardKey::Source(source);
            if chooses {
                window.app().state.library.select_tab(LibraryTab::Media);
                window.app().state.choose_card(card);
            }
            window.app().fake_faces.state().is_slow = false;
            window.settle();
            assert_eq!(effect_masks(&window, clip), [shape], "маска не встала");
            let last = window.app().state.last_choice();
            if chooses {
                assert_eq!(last, LastChoice::Card(card), "{shape:?}");
                assert!(!window.app().state.mask_tool.is_open());
                continue;
            }
            match shape {
                MaskShape::Ellipse => assert!(matches!(last, LastChoice::Effect { .. })),
                _ => assert!(matches!(last, LastChoice::Mask(_)), "{last:?}"),
            }
            window.press(Modifiers::NONE, Key::Delete);
            assert!(window.app().document().clip(clip).is_some(), "стёрт клип");
            assert_eq!(is_bare(&window, clip), shape == MaskShape::Ellipse);
        }
    }
}
