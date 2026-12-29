//! Плитку несут из библиотеки на картинку настоящего окна: что подсвечено, куда всё встаёт и чем отменяется.
use super::{
    super::{
        editing_tests::{PRIMARY, Window, seconds},
        object_desk::tests::ready,
        tracking_desk::tests::{FRAMES, answer, objects, opened, sightings},
    },
    *,
};
use crate::test_support::DirectEdits;
use crate::{
    editor::EditorAction,
    library::{CreativeEntry, LibraryTab},
    model::{
        ids::MediaId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{Clip, FrameEdit, Material, Project, TrackKind},
        settings::{FrameAspectPreset, FrameSize},
    },
    state::aim::Target,
};
use egui::{Event, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::tracking::TrackingProgress;
use model_store::Presence;
use projection::Quad;

/// Лицо справа от середины: угол и размер в долях сторон картинки.
pub(in crate::app) const FACE: ([f32; 2], [f32; 2]) = ([0.6, 0.4], [0.1, 0.2]);
/// Его середина в пикселях проекта 1920×1080 от середины кадра.
pub(in crate::app) const ON_FACE: [f32; 2] = [0.15 * 1920.0, 0.0];
const LABEL: Quad = Quad([[-0.1, -0.06], [0.1, -0.03], [0.1, 0.05], [-0.1, 0.08]]);

/// Клип на экране, в кадре одно лицо, а вокруг середины — предмет и его часть.
pub(in crate::app) fn stage() -> Window {
    let (mut window, _) = ready();
    window.app().fake_faces.will_find(&[FACE]);
    window.app().state.library.select_tab(LibraryTab::Text);
    window.settle();
    window
}

fn button(window: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    window.harness.event(Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers,
    });
    window.harness.step();
}

fn move_to(window: &mut Window, pos: Pos2) {
    window.harness.event(Event::PointerMoved(pos));
    window.harness.step();
}

/// Где на экране точка кадра проекта. Кадр вписан в просмотр целиком.
fn on_screen(window: &mut Window, [x, y]: [f32; 2]) -> Pos2 {
    let middle = window.harness.get_by_label("Project frame").rect().center();
    // Масштаб узнаём у самого окна: рука в стороне от середины говорит, сколько это в кадре.
    let probe = middle + Vec2::new(50.0, 0.0);
    move_to(window, probe);
    let hand = window.app().state.aim.hand().expect("плитка над картинкой");
    middle + Vec2::new(x, y) * (50.0 / hand.at.x)
}

/// Берёт плитку и держит её над точкой кадра.
pub(in crate::app) fn carry(
    window: &mut Window,
    tile: &str,
    at: [f32; 2],
    keys: Modifiers,
) -> Pos2 {
    let tile = window.harness.get_all_by_label(tile);
    let tile = tile.min_by(|a, b| a.rect().left().total_cmp(&b.rect().left()));
    let from = tile.expect("плитка в библиотеке").rect().center();
    window.harness.event(Event::ModifiersChanged(keys));
    move_to(window, from);
    button(window, from, true, keys);
    move_to(window, from + Vec2::new(12.0, 0.0));
    let to = on_screen(window, at);
    move_to(window, to);
    window.settle();
    to
}

pub(in crate::app) fn drop_tile(window: &mut Window, tile: &str, at: [f32; 2], keys: Modifiers) {
    let to = carry(window, tile, at, keys);
    button(window, to, false, keys);
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

pub(in crate::app) fn finish(window: &mut Window) {
    let found = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(window, found);
}

pub(in crate::app) fn order_count(window: &mut Window) -> usize {
    window.app().fake_tracker.state().orders.len()
}

/// Титр, которого не было: в сцене уже лежит «Hello».
fn dropped(window: &Window) -> Option<Clip> {
    let titles = window.clips(TrackKind::Text).into_iter();
    let mut new = titles.filter(|clip| clip.name() != "title");
    new.next().cloned()
}

/// Где середина букв титра в кадре.
fn letters(window: &Window, clip: &Clip) -> MaskVector {
    let document = window.harness.state().document();
    let frame = document.settings().frame_size();
    let area = crate::engine::titles::letters_area(clip, clip.start(), frame).unwrap();
    let style = clip.style();
    MaskVector::new(area.center.x + style.pos_x, area.center.y + style.pos_y)
}

pub(in crate::app) fn undo(window: &mut Window) {
    window.app().apply_actions(vec![EditorAction::Undo]);
    window.settle();
}

#[test]
fn a_title_dropped_on_a_face_stands_above_it_and_follows_it_in_one_undo() {
    let mut window = stage();
    let before = window.harness.state().document().clone();
    let to = carry(&mut window, "Title", ON_FACE, Modifiers::NONE);
    assert!(matches!(
        window.app().state.aim.target(),
        Some(Target::Face(_))
    ));
    {
        let state = window.app().fake_faces.state();
        let order = state.order.as_ref().expect("лица ищут, пока несут");
        assert!(order.file.ends_with("street.mp4"));
        assert_eq!(order.at, to_media_time(seconds(4.0)));
    }
    button(&mut window, to, false, Modifiers::NONE);
    window.settle();
    let title = dropped(&window).expect("титр стоит сразу");
    assert_eq!(title.start(), seconds(4.0));
    let place = letters(&window, &title);
    assert!((place.x - ON_FACE[0]).abs() < 2.0, "{place:?}");
    // Верх лица — на сотню пикселей выше середины кадра, и титр ещё выше.
    assert!(place.y < -108.0, "{place:?}");
    let outline = {
        let state = window.app().fake_tracker.state();
        state.orders.values().next().expect("путь ищут").outline
    };
    assert!((outline.center[0] - 0.15).abs() < 1e-3, "{outline:?}");
    assert!((outline.size[0] - 0.1).abs() < 1e-3, "{outline:?}");
    finish(&mut window);
    assert_eq!(objects(&window)[0].1, "Face 1");
    let title = dropped(&window).unwrap();
    assert_eq!(title.follow().unwrap().object, objects(&window)[0].0);
    let after = window.harness.state().document().clone();
    undo(&mut window);
    assert_eq!(window.harness.state().document().tracks(), before.tracks());
    assert!(objects(&window).is_empty(), "титр и путь отменились вместе");
    window.app().apply_actions(vec![EditorAction::Redo]);
    assert_eq!(window.harness.state().document(), &after);
}

/// Фигурой лицо обводят и закрывают: она остаётся под рукой и едет за ним.
#[test]
fn a_shape_dropped_on_a_face_stays_on_it() {
    let mut window = stage();
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    drop_tile(&mut window, "Ellipse", ON_FACE, Modifiers::NONE);
    finish(&mut window);
    let shape = dropped(&window).unwrap();
    assert_eq!(shape.follow().unwrap().object, objects(&window)[0].0);
    let place = shape.style().middle();
    let away = place.minus(MaskVector::new(ON_FACE[0], ON_FACE[1]));
    assert!(away.length() < 2.0, "{place:?}");
}

#[test]
fn on_an_object_the_title_stays_under_the_hand() {
    let mut window = stage();
    let place = [-200.0, 60.0];
    drop_tile(&mut window, "Title", place, Modifiers::NONE);
    let title = dropped(&window).unwrap();
    let seen = letters(&window, &title);
    assert!(
        (seen.x - place[0]).abs() < 2.0 && (seen.y - place[1]).abs() < 2.0,
        "{seen:?}"
    );
    let outline = {
        let state = window.app().fake_tracker.state();
        state.orders.values().next().expect("путь ищут").outline
    };
    // Предмет — квадрат в 0,6 сторон кадра.
    assert!((outline.size[0] - 0.6).abs() < 0.05, "{outline:?}");
    finish(&mut window);
    assert_eq!(objects(&window)[0].1, "Object 1");
    assert!(dropped(&window).unwrap().follow().is_some());
}

#[test]
fn shift_lays_the_title_on_a_surface() {
    let mut window = stage();
    window.app().fake_models.put("da3-base", Presence::Ready);
    window.app().fake_surfaces.will_find(&[LABEL], 0);
    let to = carry(&mut window, "Title", [0.0, 0.0], Modifiers::SHIFT);
    assert!(matches!(
        window.app().state.aim.target(),
        Some(Target::Surface(_))
    ));
    button(&mut window, to, false, Modifiers::SHIFT);
    window.settle();
    assert_eq!(order_count(&mut window), 1);
    finish(&mut window);
    let follow = *dropped(&window).unwrap().follow().unwrap();
    assert!(follow.surface);
    undo(&mut window);
    assert!(dropped(&window).is_none() && objects(&window).is_empty());
}

#[test]
fn past_any_target_or_with_alt_it_is_an_ordinary_title_at_that_place() {
    for (place, keys) in [([700.0, 400.0], Modifiers::NONE), (ON_FACE, Modifiers::ALT)] {
        let mut window = stage();
        window.app().fake_objects.will_find(&[], 0);
        drop_tile(&mut window, "Title", place, keys);
        let title = dropped(&window).unwrap();
        let seen = letters(&window, &title);
        assert!(
            (seen.x - place[0]).abs() < 2.0 && (seen.y - place[1]).abs() < 2.0,
            "{seen:?}"
        );
        assert_eq!(order_count(&mut window), 0);
        assert!(!window.app().is_aiming(), "ждать больше нечего");
        undo(&mut window);
        assert!(dropped(&window).is_none(), "место и титр — одна правка");
    }
}

/// Сеть предметов не скачана: лица работают всё равно, а подсказка говорит, чего не хватает.
#[test]
fn faces_need_no_download() {
    let (mut window, _) = opened();
    window.app().fake_faces.will_find(&[FACE]);
    window.app().state.library.select_tab(LibraryTab::Text);
    window.settle();
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    assert_eq!(order_count(&mut window), 1);
    assert_eq!(window.app().state.aim.objects.phase, SurfacePhase::Off);
}

#[test]
fn a_drop_waits_for_a_slow_answer_and_foreign_edits_keep_their_own_undo() {
    let mut window = stage();
    window.app().fake_faces.state().is_slow = true;
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    let title = dropped(&window)
        .expect("титр стоит, хотя лиц ещё не нашли")
        .id();
    assert_eq!(order_count(&mut window), 0);
    window.app().fake_faces.state().is_slow = false;
    window.settle();
    assert_eq!(order_count(&mut window), 1);
    // Пока ищут путь, человек правит другое.
    let video = window.video(0);
    let mut style = window
        .harness
        .state()
        .document()
        .clip(video)
        .unwrap()
        .style()
        .clone();
    style.opacity = 50.0;
    let command = EditorCommand::SetClipStyle { clip: video, style };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    finish(&mut window);
    let follows = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(title).map(|clip| clip.follow().is_some())
    };
    assert_eq!(follows(&window), Some(true));
    undo(&mut window);
    assert_eq!(follows(&window), Some(false), "сначала отменяется привязка");
    let opacity = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(video).unwrap().style().opacity
    };
    assert!((opacity(&window) - 50.0).abs() < 1e-3, "чужая правка цела");
    undo(&mut window);
    assert!((opacity(&window) - 100.0).abs() < 1e-3);
    assert_eq!(follows(&window), Some(false));
    undo(&mut window);
    assert_eq!(follows(&window), None);
}

/// Титр бросили на лицо в основном кадре и, пока лицо искали, а потом следили за ним, открыли вертикальный формат. Встаёт
/// титр там же и едет за тем же предметом, как если бы человек никуда не уходил.
#[test]
fn a_late_answer_belongs_to_the_frame_it_was_asked_about() {
    let dropped_and = |leaves: [bool; 2]| {
        let mut window = stage();
        window.app().fake_faces.state().is_slow = true;
        let add = FrameEdit::Add {
            size: FrameAspectPreset::Portrait.frame_size(),
            name: String::new(),
        };
        window.app().apply_command(EditorCommand::Frames(add));
        let vertical = window.app().document().worn_format().unwrap().id();
        window.app().wear_format(None);
        window.settle();
        drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
        let title = dropped(&window).expect("титр стоит сразу").id();
        let go = |window: &mut Window, leaves: bool| {
            window.app().wear_format(leaves.then_some(vertical));
            window.settle();
        };
        go(&mut window, leaves[0]);
        window.app().fake_faces.state().is_slow = false;
        window.settle();
        assert_eq!(order_count(&mut window), 1);
        go(&mut window, leaves[1]);
        finish(&mut window);
        let document = window.app().controller.confirmed_document();
        let clip = document.clip(title).unwrap();
        assert!(clip.frames().own(vertical).is_none(), "{leaves:?}");
        let object = document.tracked_objects().iter().next().unwrap();
        let place = (clip.style().clone(), clip.follow().copied().unwrap());
        (place, *object.outline())
    };
    let stayed = dropped_and([false, false]);
    assert!(stayed.0.0.pos_y < -108.0, "титр над лицом: {stayed:?}");
    for leaves in [[true, true], [true, false], [false, true]] {
        assert_eq!(dropped_and(leaves), stayed, "{leaves:?}");
    }
}

#[test]
fn an_undone_drop_stops_the_search() {
    let mut window = stage();
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    assert_eq!(order_count(&mut window), 1);
    undo(&mut window);
    window.settle();
    assert!(dropped(&window).is_none());
    assert_eq!(order_count(&mut window), 0, "искать больше не для кого");
    assert!(objects(&window).is_empty());
}

#[test]
fn settings_choose_the_place_at_a_face_and_what_shift_means() {
    let mut window = stage();
    let settings = TrackingSettings {
        title_on_face: DropPlace::Below,
        ..TrackingSettings::default()
    };
    window.app().change_settings(|own| own.tracking = settings);
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    let title = dropped(&window).unwrap();
    assert!(letters(&window, &title).y > 108.0);

    let mut window = stage();
    window.app().fake_models.put("da3-base", Presence::Ready);
    window.app().fake_surfaces.will_find(&[LABEL], 0);
    let settings = TrackingSettings {
        prefers_surfaces: true,
        ..TrackingSettings::default()
    };
    window.app().change_settings(|own| own.tracking = settings);
    carry(&mut window, "Title", [0.0, 0.0], Modifiers::NONE);
    assert!(matches!(
        window.app().state.aim.target(),
        Some(Target::Surface(_))
    ));
}

fn photo(window: &mut Window) -> MediaId {
    let streams = MediaStreams::only(MediaKind::Video);
    let photo = MediaSourceSpec::new("mask.mp4", streams, seconds(3.0))
        .with_video_frame_size(FrameSize::new(1000, 1000).unwrap())
        .with_path("/tmp/mask.mp4");
    let mut document = window.harness.state().document().clone();
    let photo = document.add_source(photo).unwrap();
    window
        .app()
        .replace_document(document, crate::editor::DocumentOrigin::New);
    window.seek(4.0);
    photo
}

/// Картинка поверх лица закрывает его, а поверх предмета ложится под руку.
#[test]
fn a_picture_covers_the_face_it_is_dropped_on() {
    let mut window = stage();
    let photo = photo(&mut window);
    let hand = Hand {
        cargo: Cargo::Picture(Material::Media(photo)),
        at: MaskVector::new(ON_FACE[0], ON_FACE[1]),
        aim: Aim::Things,
    };
    window.app().state.aim.release(hand);
    window.settle();
    let clip = window.clips(TrackKind::Video);
    let clip = clip.iter().find(|clip| clip.media_source() == Some(photo));
    let style = clip.expect("клип поверх").style().clone();
    assert!(
        (style.pos_x - ON_FACE[0]).abs() < 2.0 && (-60.0..0.0).contains(&style.pos_y),
        "{style:?}"
    );
    // Лицо 192×216, а лоб сеть в него не включает: середина чуть выше. , квадрат 1080 должен накрыть его с запасом.
    let side = 1080.0 * style.scale / 100.0;
    assert!((216.0..450.0).contains(&side), "{side}");
    assert_eq!(order_count(&mut window), 1);
    finish(&mut window);
    assert!(objects(&window)[0].1.starts_with("Face"));
    undo(&mut window);
    let clips = window.clips(TrackKind::Video);
    assert!(clips.iter().all(|clip| clip.media_source() != Some(photo)));
}

#[test]
fn carried_effects_and_an_empty_hand_do_not_disturb_the_picture() {
    let mut window = stage();
    move_to(&mut window, Pos2::new(600.0, 200.0));
    assert!(window.app().state.aim.hand().is_none());
    assert!(window.app().fake_faces.state().order.is_none());
    // Бросок субтитра ставит субтитр, а не титр.
    let hand = Hand {
        cargo: Cargo::Text(CreativeEntry::Subtitle),
        at: MaskVector::new(0.0, 300.0),
        aim: Aim::Nothing,
    };
    window.app().state.aim.release(hand);
    window.settle();
    let title = dropped(&window).unwrap();
    let kind = title.text_presentation().unwrap().kind();
    assert!(matches!(
        kind,
        crate::model::text::TextKind::Subtitle { .. }
    ));
}

/// Первый материал — это сам монтаж: он ложится на главную дорожку во весь кадр, а не картинкой поверх.
#[test]
fn the_first_clip_dropped_on_an_empty_picture_starts_the_montage() {
    let mut window = stage();
    let streams = MediaStreams::only(MediaKind::Video);
    let file = MediaSourceSpec::new("first.mp4", streams, seconds(3.0))
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
        .with_path("/tmp/first.mp4");
    let mut document = Project::new(Default::default());
    let file = document.add_source(file).unwrap();
    window
        .app()
        .replace_document(document, crate::editor::DocumentOrigin::New);
    window.settle();
    let hand = Hand {
        cargo: Cargo::Picture(Material::Media(file)),
        at: MaskVector::new(300.0, 100.0),
        aim: Aim::Things,
    };
    window.app().state.aim.release(hand);
    window.settle();
    let clips = window.clips(TrackKind::Video);
    let [clip] = clips[..] else {
        panic!("клип один: {}", clips.len())
    };
    assert_eq!(clip.start(), Time::ZERO);
    let style = clip.style();
    assert!((style.scale - 100.0).abs() < 1e-3 && style.pos_x.abs() < 1e-3);
    assert_eq!(order_count(&mut window), 0);
}
