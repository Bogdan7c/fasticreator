//! Плитку несут из библиотеки на картинку настоящего окна: что подсвечено, куда всё встаёт и чем отменяется.
use super::{
    super::{
        editing_tests::{PRIMARY, Window, seconds},
        object_desk::tests::ready,
        tracking_desk::tests::{
            FRAMES, answer, objects, opened, order_count, ordered, sightings, wait_for_orders,
        },
    },
    *,
};
use crate::test_support::DirectEdits;
use crate::{
    editor::EditorAction,
    engine::object_tracking::fake::TrackingProgress,
    library::{CreativeEntry, LibraryTab},
    model::{
        ids::MediaId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{Clip, ClipEdge, FrameEdit, Material, Project, TrackKind},
        settings::{FrameAspectPreset, FrameSize},
    },
    state::aim::Target,
    workspace::{DropPlace, TrackingSettings},
};
use egui::{Event, Key, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
use model_store::Presence;
use projection::Quad;

/// Лицо справа от середины: угол и размер в долях сторон картинки.
pub(in crate::app) const FACE: ([f32; 2], [f32; 2]) = ([0.6, 0.4], [0.1, 0.2]);
/// Его середина в пикселях проекта 1920×1080 от середины кадра.
pub(in crate::app) const ON_FACE: [f32; 2] = [0.15 * 1920.0, 0.0];
/// Что говорят, когда брошенное разрезали раньше, чем для него нашли путь.
const WAS_CUT: &str = "The clip was cut while its target was being tracked, so nothing follows it now. Select a part and use Track an object.";
const LABEL: Quad = Quad([[-0.1, -0.06], [0.1, -0.03], [0.1, 0.05], [-0.1, 0.08]]);

/// Клип на экране, в кадре одно лицо, а вокруг середины — предмет и его часть.
pub(in crate::app) fn stage() -> Window {
    let (mut window, _) = ready();
    window.app().fake_faces.will_find(&[FACE]);
    window.app().state.library.select_tab(LibraryTab::Text);
    window.settle();
    window
}

pub(in crate::app) fn button(window: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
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
    window.catch_up();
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
    let is_slow = window.app().fake_faces.state().is_slow;
    if !is_slow {
        wait_for_place(window);
    }
}

/// Место брошенному нашли, и путь, если он нужен, уже ищут. Делает это служба в своих потоках, и кадрам окна об этом неизвестно.
pub(in crate::app) fn wait_for_place(window: &mut Window) {
    window.wait_until("брошенное устроено", |window| {
        window.app().aim.is_settled()
    });
    window.settle();
}

/// Лица, которых не могли разглядеть, разглядели.
pub(in crate::app) fn faces_are_seen(window: &mut Window) {
    window.app().fake_faces.state().is_slow = false;
    wait_for_place(window);
}

pub(in crate::app) fn finish(window: &mut Window) {
    let found = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(window, found);
}

/// Самый ранний из поисков кончился, остальные идут.
fn finish_first(window: &mut Window) {
    let before = window.app().state.track_tool.searches.len();
    ordered(window);
    {
        let mut state = window.app().fake_tracker.state();
        let number = *state.orders.keys().next().expect("ищут");
        let found = TrackingProgress {
            sightings: sightings(FRAMES),
            share: 1.0,
            outcome: Some(Ok(())),
        };
        state.progress.insert(number, found);
    }
    window.wait_until("первый поиск кончился", |window| {
        window.app().state.track_tool.searches.len() < before
    });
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
    wait_for_place(&mut window);
    let title = dropped(&window).expect("титр стоит сразу");
    assert_eq!(title.start(), seconds(4.0));
    let place = letters(&window, &title);
    assert!((place.x - ON_FACE[0]).abs() < 2.0, "{place:?}");
    // Верх лица — на сотню пикселей выше середины кадра, и титр ещё выше.
    assert!(place.y < -108.0, "{place:?}");
    let outline = ordered(&mut window).outline;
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

/// Добавление брошенного титра отменили и тут же свернули окно: поиск пути для него остановлен тем же кадром.
#[test]
fn a_drop_undone_by_the_last_frame_stops_its_search() {
    let mut window = stage();
    // Ролик лежит на диске, и служба взвешивает его сама, даже у свёрнутого окна. Подставной помощник без приказа молчит, и взвешивание не кончилось бы никогда.
    window.app().fake_cache_maker.state().always = Some(Ok(()));
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    // Незаконченной бывает и чужая работа, поэтому спрашивают того, кто ищет.
    ordered(&mut window);
    window.minimizes_to_wait();
    window.press(Modifiers::CTRL, Key::Z);
    assert!(dropped(&window).is_none());
    window.wait_while_minimized("поиск остановлен", |app| {
        app.controller.unfinished_works().is_empty()
    });
    assert!(window.app().fake_tracker.state().orders.is_empty());
}

/// Тот же миг монтажа показывает кадр ролика на полсекунды позже.
fn shows_a_later_frame(window: &mut Window) {
    let video = window.video(0);
    let half = Time::try_from_secs_f64(0.5).unwrap();
    let to_track = window.app().document().track_of_clip(video).unwrap().id();
    let start = window.app().document().clip(video).unwrap().start();
    for command in [
        EditorCommand::TrimClip {
            clip: video,
            edge: ClipEdge::Start,
            at: start.checked_add(half).unwrap(),
        },
        EditorCommand::MoveClip {
            clip: video,
            to_track,
            start,
        },
    ] {
        window.app().apply_command(command);
    }
}

/// Лицо под рукой светилось, а под точкой оказался другой кадр: прямо перед тем, как титр отпустили, или сразу после, пока он ждал места. Лицо там в другом месте, и титр встаёт у него, а не там, где
/// оно было.
#[test]
fn a_title_stands_at_the_face_of_the_picture_that_is_there_now() {
    let moved_to = ([0.55, 0.2], [0.2, 0.6]);
    let stands = |window: &Window| letters(window, &dropped(window).unwrap());
    let changes = |window: &mut Window| {
        window.app().fake_faces.will_find(&[moved_to]);
        shows_a_later_frame(window);
    };
    let mut afresh = stage();
    changes(&mut afresh);
    drop_tile(&mut afresh, "Title", ON_FACE, Modifiers::NONE);
    let expected = stands(&afresh);
    for is_dropped in [false, true] {
        let mut window = stage();
        let host = window.app().controller.host().clone();
        let to = carry(&mut window, "Title", ON_FACE, Modifiers::NONE);
        if !is_dropped {
            changes(&mut window);
        }
        host.refuse_edits(kernel::NoEdits::Ending);
        button(&mut window, to, false, Modifiers::NONE);
        assert!(!window.app().aim.is_settled(), "место ещё ищут");
        if is_dropped {
            changes(&mut window);
        }
        host.accept_edits(kernel::NoEdits::Ending);
        wait_for_place(&mut window);
        let own = stands(&window);
        let is_there = own.minus(expected).length() < 1.0;
        assert!(is_there, "отпустили: {is_dropped}: {own:?} {expected:?}");
    }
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
    let outline = ordered(&mut window).outline;
    // Предмет — квадрат в 0,6 сторон кадра.
    assert!((outline.size[0] - 0.6).abs() < 0.05, "{outline:?}");
    finish(&mut window);
    assert_eq!(objects(&window)[0].1, "Object 1");
    assert!(dropped(&window).unwrap().follow().is_some());
}

#[test]
fn shift_lays_the_title_on_a_surface() {
    let mut window = stage();
    window.app().puts_model("da3-base", Presence::Ready);
    window.app().fake_surfaces.will_find(&[LABEL], 0);
    let to = carry(&mut window, "Title", [0.0, 0.0], Modifiers::SHIFT);
    assert!(matches!(
        window.app().state.aim.target(),
        Some(Target::Surface(_))
    ));
    button(&mut window, to, false, Modifiers::SHIFT);
    wait_for_place(&mut window);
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
        assert!(!window.app().is_aiming());
        assert!(window.app().aim.is_settled(), "ждать больше нечего");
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
    faces_are_seen(&mut window);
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
        faces_are_seen(&mut window);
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

/// Лицо разглядели, и путь его уже ищут, а окно за это время не сделало ни кадра.
fn sought_without_frames(window: &mut Window) {
    window.app().fake_faces.state().is_slow = false;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while window.app().fake_tracker.state().orders.is_empty() {
        assert!(std::time::Instant::now() < until, "путь ждёт кадра окна");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Окно свернули сразу после броска, и кадров у него больше нет. Лицо находят, и путь его ищут всё равно.
#[test]
fn a_window_without_frames_does_not_hold_the_path() {
    let mut window = stage();
    window.app().fake_faces.state().is_slow = true;
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    sought_without_frames(&mut window);
    // Вернулись к окну: титр уже над лицом, и поедет он за ним той же правкой.
    wait_for_place(&mut window);
    finish(&mut window);
    assert!(dropped(&window).unwrap().follow().is_some());
    undo(&mut window);
    assert!(dropped(&window).is_none());
}

/// Титр разрезали, когда место ему уже нашли, а окно об этом ещё не слышало. Сказано об этом и тогда, и путь не ищут.
#[test]
fn a_cut_before_the_window_hears_is_noticed_too() {
    let mut window = stage();
    window.app().fake_faces.state().is_slow = true;
    drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    sought_without_frames(&mut window);
    Fate::Cut.befalls(&mut window);
    wait_for_place(&mut window);
    wait_for_orders(&mut window, 0);
    assert_eq!(window.app().state.last_notice.as_deref(), Some(WAS_CUT));
    let titles = window.clips(TrackKind::Text);
    assert!(titles.iter().all(|clip| clip.follow().is_none()));
}

/// Ещё не разглядели первое, а бросили второе. Каждое встаёт и едет само по себе.
#[test]
fn several_drops_wait_together() {
    let mut window = stage();
    window.app().fake_faces.state().is_slow = true;
    for _ in 0..2 {
        drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
    }
    faces_are_seen(&mut window);
    // Сеть одна, и ищут по очереди, а ждут оба.
    assert_eq!(window.app().state.track_tool.searches.len(), 2);
    for _ in 0..2 {
        finish_first(&mut window);
    }
    let titles = window.clips(TrackKind::Text).into_iter();
    let following = titles.filter(|clip| clip.follow().is_some());
    assert_eq!(following.count(), 2);
}

/// Что стало с брошенным титром, пока к нему шли место или путь.
#[derive(Clone, Copy, Debug)]
enum Fate {
    Cut,
    Trimmed,
    Deleted,
}

impl Fate {
    fn befalls(self, window: &mut Window) {
        let clip = dropped(window).expect("титр стоит").id();
        let at = seconds(5.5);
        let links = LinkPolicy::IgnoreLinks;
        let command = match self {
            Self::Cut => EditorCommand::SplitClips {
                clips: vec![clip],
                at,
                links,
            },
            Self::Trimmed => EditorCommand::TrimClip {
                clip,
                edge: crate::model::project::ClipEdge::End,
                at,
            },
            Self::Deleted => EditorCommand::DeleteClips {
                clips: vec![clip],
                gap: crate::model::project::GapPolicy::Keep,
                links,
            },
        };
        window.app().state.last_notice = None;
        window
            .app()
            .apply_actions(vec![EditorAction::Command(command)]);
    }
}

/// Разрезанному титру путь не достаётся, и человеку об этом говорят. Удалённому — тоже, но молча. А подрезанный едет за лицом как ни в чём не бывало.
#[test]
fn a_cut_clip_gets_no_path_and_the_person_is_told() {
    for (fate, is_told, follows) in [
        (Fate::Cut, true, false),
        (Fate::Deleted, false, false),
        (Fate::Trimmed, false, true),
    ] {
        for is_found in [false, true] {
            let mut window = stage();
            window.app().fake_faces.state().is_slow = !is_found;
            drop_tile(&mut window, "Title", ON_FACE, Modifiers::NONE);
            if is_found {
                assert_eq!(order_count(&mut window), 1);
            }
            fate.befalls(&mut window);
            faces_are_seen(&mut window);
            wait_for_orders(&mut window, usize::from(follows));
            if follows {
                finish(&mut window);
            }
            let titles = window.clips(TrackKind::Text);
            assert_eq!(titles.iter().any(|clip| clip.follow().is_some()), follows);
            let said = window.app().state.last_notice.as_deref() == Some(WAS_CUT);
            assert_eq!(said, is_told, "{fate:?}, нашли: {is_found}");
        }
    }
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
    window.app().puts_model("da3-base", Presence::Ready);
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
    wait_for_place(&mut window);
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
    wait_for_place(&mut window);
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
    wait_for_place(&mut window);
    let clips = window.clips(TrackKind::Video);
    let [clip] = clips[..] else {
        panic!("клип один: {}", clips.len())
    };
    assert_eq!(clip.start(), Time::ZERO);
    let style = clip.style();
    assert!((style.scale - 100.0).abs() < 1e-3 && style.pos_x.abs() < 1e-3);
    assert_eq!(order_count(&mut window), 0);
}
