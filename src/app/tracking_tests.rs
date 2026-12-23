//! Слежение за предметом в настоящем окне: рамка на кадре, ход поиска, привязка, отмена.
use super::super::editing_tests::{PRIMARY, Window, seconds};
use crate::{
    editor::DocumentOrigin,
    engine::to_media_time,
    model::{
        ids::{ClipId, ObjectId},
        mask::MaskParameter,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::{FrameSize, ProjectSettings},
        time::{Time, TimeRange},
        tracking::WhenHidden,
    },
};
use egui::{Event, Key, Modifiers, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::{
    error::EngineError,
    tracking::{Sighting, TrackingProgress, Trust},
};

/// Кадров в найденном пути: восемь секунд по тридцать.
const FRAMES: u32 = 240;

/// Окно с роликом на восемь секунд и титром над ним; инспектор виден целиком.
fn staged() -> (Window, ClipId, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let file = MediaSourceSpec::new("street.mp4", streams, seconds(20.0));
    let file = file
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
        .with_path("/tmp/street.mp4");
    let media = project.add_source(file).unwrap();
    let titles = project.add_track(TrackKind::Text, "T1");
    let video = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(seconds(0.0), seconds(8.0)).unwrap();
    let clip = ClipSpec::media("street.mp4", media, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(video, clip).unwrap();
    let title = ClipSpec::text("title", "Hello", range);
    let title = project.add_clip(titles, title).unwrap();
    window.app().replace_document(project, DocumentOrigin::New);
    window.settle();
    (window, clip, title)
}

fn opened() -> (Window, ClipId) {
    let (mut window, clip, _) = staged();
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

fn titled() -> (Window, ClipId) {
    let (mut window, _, title) = staged();
    window.app().state.select_clip(title);
    window.settle();
    (window, title)
}

fn drag(window: &mut Window, from: Pos2, by: Vec2) {
    let button = |window: &mut Window, pos, pressed| {
        window.harness.event(Event::PointerButton {
            pos,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        });
        window.harness.step();
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    button(window, from, true);
    for share in [0.3, 0.7, 1.0] {
        window.harness.event(Event::PointerMoved(from + by * share));
        window.harness.step();
    }
    button(window, from + by, false);
    window.settle();
}

const NOTHING: &str = "Nothing";

/// Открывает список, где сейчас стоит `shown`, и выбирает строку.
fn choose(window: &mut Window, shown: &str, row: &str) {
    let combo = By::new().role(Role::ComboBox).value(shown);
    window.harness.get(combo).click();
    window.settle();
    window.click(row);
}

/// Обводит предмет вокруг середины кадра.
fn draw_box(window: &mut Window) {
    let frame = window.harness.get_by_label("Object on the frame").rect();
    let size = Vec2::new(80.0, 40.0);
    drag(window, frame.center() - size / 2.0, size);
}

/// Предмет едет вправо на сотую долю картинки в секунду; на пятой секунде его не видно.
fn sightings(count: u32) -> Vec<Sighting> {
    let sighting = |frame| {
        let at = f64::from(frame) / 30.0;
        Sighting {
            from: to_media_time(seconds(at)),
            center: [0.01 * at, 0.0],
            scale: 1.0,
            rotation_degrees: 0.0,
            trust: if (4.0..5.0).contains(&at) {
                Trust::Hidden
            } else {
                Trust::Sure
            },
        }
    };
    (0..count).map(sighting).collect()
}

fn answer(window: &mut Window, progress: TrackingProgress) {
    {
        let mut state = window.app().fake_tracker.state();
        let number = *state.orders.keys().next().expect("заказ сделан");
        state.progress.insert(number, progress);
    }
    // Ход поиска окно спрашивает не каждый кадр.
    for _ in 0..12 {
        window.harness.step();
    }
}

fn finish(window: &mut Window) {
    let progress = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(window, progress);
}

fn objects(window: &Window) -> Vec<(ObjectId, String)> {
    let document = window.harness.state().document();
    let objects = document.tracked_objects().iter();
    objects.map(|it| (it.id(), it.name().to_owned())).collect()
}

fn title_x(window: &Window, title: ClipId, at: f64) -> f32 {
    let document = window.harness.state().document();
    let sights = document.sights_of(title);
    let title = document.clip(title).unwrap();
    title.shown_style_at(seconds(at), &sights).pos_x
}

#[test]
fn an_object_is_boxed_searched_and_becomes_one_undo() {
    let (mut window, clip) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    let order = {
        let state = window.app().fake_tracker.state();
        let mut orders = state.orders.values().cloned();
        orders.next().expect("рамка стала заказом")
    };
    let [x, y] = order.outline.center;
    assert!(
        x.abs() < 1e-3 && y.abs() < 1e-3,
        "рамку рисовали посередине"
    );
    assert!((order.outline.size[0] / order.outline.size[1] - 2.0).abs() < 1e-3);
    assert_eq!(order.span.end, to_media_time(seconds(8.0)));

    answer(
        &mut window,
        TrackingProgress {
            sightings: sightings(FRAMES / 2),
            share: 0.57,
            outcome: None,
        },
    );
    assert!(
        objects(&window).is_empty(),
        "до конца поиска документ прежний"
    );
    let progress = window.harness.get_all_by_label_contains("Tracking… 57%");
    assert_eq!(progress.count(), 1, "ход виден в инспекторе");
    window.harness.get_by_label("Track of Object 1");

    finish(&mut window);
    let found = objects(&window);
    assert_eq!(found.len(), 1);
    assert_eq!(
        window.app().state.track_tool.open_object(),
        Some(found[0].0)
    );
    assert!(window.app().fake_tracker.state().orders.is_empty());
    window.press(Modifiers::CTRL, Key::Z);
    assert!(objects(&window).is_empty());
    assert_eq!(window.app().state.track_tool.open_object(), None);
    assert!(window.harness.state().document().clip(clip).is_some());
}

#[test]
fn a_title_is_attached_to_an_object_boxed_on_the_video_under_it() {
    let (mut window, title) = titled();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    finish(&mut window);
    let document = window.harness.state().document();
    let follow = document.clip(title).unwrap().follow().copied();
    let follow = follow.expect("титр привязан");
    assert_eq!(follow.object, objects(&window)[0].0);
    let width = document.settings().frame_size().width() as f32;
    let (start, later) = (title_x(&window, title, 0.0), title_x(&window, title, 7.0));
    assert!(
        start.abs() < 0.5 && (later - 0.07 * width).abs() < 0.5,
        "{start} {later}"
    );

    // Титр тянут за тело в другом месте монтажа: он встаёт ровно под руку.
    window.seek(7.0);
    let frame = window.harness.get_by_label("Project frame").rect();
    drag(
        &mut window,
        frame.center() + Vec2::new(30.0, 20.0),
        Vec2::new(0.0, 50.0),
    );
    let moved = title_x(&window, title, 7.0);
    assert!(
        (moved - later).abs() < 0.5,
        "вбок не тянули: {moved} {later}"
    );
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    let document = window.harness.state().document();
    assert!(document.clip(title).unwrap().follow().is_none());
    assert!(
        objects(&window).is_empty(),
        "предмет и привязка — одна отмена"
    );
}

#[test]
fn the_follow_section_changes_what_is_taken_from_the_object() {
    let (mut window, title) = titled();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    finish(&mut window);
    let follow = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(title).unwrap().follow().copied()
    };
    window.click("Follow size");
    window.click("Wait");
    let changed = follow(&window).unwrap();
    assert!(changed.size && changed.position);
    assert_eq!(changed.when_hidden, WhenHidden::Wait);
    window.seek(6.0);
    let seen = title_x(&window, title, 6.0);
    choose(&mut window, "Object 1", NOTHING);
    assert_eq!(follow(&window), None);
    let stays = title_x(&window, title, 1.0);
    assert!(
        (stays - seen).abs() < 0.1,
        "отпущенный титр остаётся, где был"
    );
}

#[test]
fn a_search_is_cancelled_and_a_failure_is_explained() {
    let (mut window, _) = opened();
    window.click("Track an object");
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.app().state.track_tool.is_drawing());
    window.click("Track an object");
    draw_box(&mut window);
    window.settle();
    window.click("Stop tracking");
    assert!(window.app().fake_tracker.state().orders.is_empty());
    assert!(window.app().state.track_tool.searches.is_empty());

    window.click("Track an object");
    draw_box(&mut window);
    let failed = TrackingProgress {
        sightings: Vec::new(),
        share: 0.0,
        outcome: Some(Err(EngineError::NothingToTrack)),
    };
    answer(&mut window, failed);
    assert!(objects(&window).is_empty());
    assert!(window.app().state.last_notice.is_some());
    assert!(window.app().state.track_tool.searches.is_empty());
}

#[test]
fn a_found_object_is_named_and_removed() {
    let (mut window, _) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let field = window
        .harness
        .get(By::new().role(Role::TextInput).value("Object 1"));
    field.focus();
    window.settle();
    window.press(Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Text("Car".to_owned()));
    window.settle();
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(objects(&window)[0].1, "Car");
    window.click("Remove track");
    assert!(objects(&window).is_empty());
}

#[test]
fn a_mask_follows_an_object_of_its_own_clip() {
    let (mut window, clip) = opened();
    window.click("Add mask");
    window.click("Circle");
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    finish(&mut window);
    let shown_x = |at: f64| {
        let document = window.harness.state().document();
        let sights = document.sights_of(clip);
        let clip = document.clip(clip).unwrap();
        let (_, mask) = clip.all_masks().next().expect("маска на месте");
        assert!(mask.follow().is_some(), "маска привязана");
        let shown = clip.shown_mask_at(mask, seconds(at), &sights);
        shown.values.get(MaskParameter::PositionX)
    };
    let (start, later) = (shown_x(0.0), shown_x(7.0));
    assert!(later > start + 1.0, "маска едет вправо: {start} {later}");
}

#[test]
fn the_strip_under_the_clip_jumps_to_a_moment_and_cancels_a_search() {
    let (mut window, clip) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    window.settle();
    window.click("Cancel tracking");
    assert!(window.app().fake_tracker.state().orders.is_empty());
    assert!(window.app().state.track_tool.searches.is_empty());

    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    window.app().state.track_tool.close_object();
    window.settle();
    let object = objects(&window)[0].clone();
    let label = format!("Track of {}", object.1);
    let strip = window.harness.get_by_label(&label).rect();
    window.click_at(strip.center(), PRIMARY, Modifiers::NONE);
    assert_eq!(window.app().state.track_tool.open_object(), Some(object.0));
    assert!(
        window.app().state.player.playhead() > Time::ZERO,
        "встали на место щелчка"
    );

    // Полоска не остаётся под клипом, с которого сняли выделение.
    assert_eq!(window.app().state.timeline.lanes_owner(), Some(clip));
    window.press(Modifiers::NONE, Key::Escape);
    window.app().state.clear_selection();
    window.settle();
    assert!(window.harness.query_by_label(&label).is_none());
}
