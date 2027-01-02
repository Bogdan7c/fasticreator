//! Слежение за предметом в настоящем окне: рамка на кадре, ход поиска, привязка, отмена.
use super::super::editing_tests::{PRIMARY, Window, seconds};
use crate::test_support::DirectEdits;
use crate::{
    editor::{DocumentOrigin, EditorAction},
    engine::{object_tracking::fake::TrackingProgress, to_media_time},
    model::{
        self,
        ids::{ClipId, ObjectId},
        mask::MaskParameter,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind, TrackingEdit},
        settings::{FrameSize, ProjectSettings},
        time::{Time, TimeRange},
        tracking::{MotionPath, WhenHidden},
    },
    session::works::fake::film_without_frames,
    state::{last_choice::LastChoice, track_tool::SearchStage},
    ui::inspector::{LivePreview, TrackRequest},
};
use document::file_stamp::ContentMark;
use egui::{Event, Key, Modifiers, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::{
    error::EngineError,
    tracking::{Sighting, TrackOrder, Trust},
};
use projection::Quad;
use std::path::Path;

/// Кадров в найденном пути: восемь секунд по тридцать.
pub(in crate::app) const FRAMES: u32 = 240;

/// Окно с роликом на восемь секунд и титром над ним; инспектор виден целиком.
fn staged(window: Window) -> (Window, ClipId, ClipId) {
    staged_over(window, &film_without_frames())
}

/// То же, а файл ролика проект ищет здесь.
fn staged_over(mut window: Window, film: &Path) -> (Window, ClipId, ClipId) {
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let file = MediaSourceSpec::new("street.mp4", streams, seconds(20.0));
    let file = file
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
        .with_path(film.to_str().unwrap())
        .with_mark(ContentMark::at(film));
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

pub(in crate::app) fn opened() -> (Window, ClipId) {
    opened_in(Window::new())
}

/// То же в этом окне.
pub(in crate::app) fn opened_in(window: Window) -> (Window, ClipId) {
    let (mut window, clip, _) = staged(window);
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

/// То же, но файла на диске нет, и спрашивать о нём некому: иначе его взялись бы слушать и взвешивать.
pub(in crate::app) fn opened_off_disk() -> (Window, ClipId) {
    let (mut window, clip, _) = staged_over(Window::new(), Path::new("/nowhere/street.mp4"));
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

pub(in crate::app) fn titled() -> (Window, ClipId) {
    let (mut window, _, title) = staged(Window::new());
    window.app().state.select_clip(title);
    window.settle();
    (window, title)
}

pub(in crate::app) fn drag(window: &mut Window, from: Pos2, by: Vec2) {
    drag_and_minimize(window, from, by);
    window.settle();
}

/// То же перетаскивание, но последний его кадр — тот, где отпустили кнопку.
fn drag_and_minimize(window: &mut Window, from: Pos2, by: Vec2) {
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
}

pub(in crate::app) const NOTHING: &str = "Nothing";

/// Открывает список, где сейчас стоит `shown`, и выбирает строку.
pub(in crate::app) fn choose(window: &mut Window, shown: &str, row: &str) {
    let combo = By::new().role(Role::ComboBox).value(shown);
    window.harness.get(combo).click();
    window.settle();
    window.click(row);
}

/// Обводит предмет вокруг середины кадра.
pub(in crate::app) fn draw_box(window: &mut Window) {
    let frame = window.harness.get_by_label("Object on the frame").rect();
    let size = Vec2::new(80.0, 40.0);
    drag(window, frame.center() - size / 2.0, size);
}

/// Углы рамки, которая не наклонена к камере.
pub(in crate::app) fn box_around(center: [f64; 2]) -> Quad {
    Quad::upright(center, [0.1, 0.05])
}

/// Предмет едет вправо на сотую долю картинки в секунду; на пятой секунде его не видно.
pub(in crate::app) fn sightings(count: u32) -> Vec<Sighting> {
    let sighting = |frame| {
        let at = f64::from(frame) / 30.0;
        Sighting {
            from: to_media_time(seconds(at)),
            center: [0.01 * at, 0.0],
            scale: 1.0,
            rotation_degrees: 0.0,
            surface: box_around([0.01 * at, 0.0]),
            is_surface_sure: true,
            trust: if (4.0..5.0).contains(&at) {
                Trust::Hidden
            } else {
                Trust::Sure
            },
        }
    };
    (0..count).map(sighting).collect()
}

/// Заказ, который дошёл до трекера. Несёт его туда служба в своём потоке, и кадрам окна об этом неизвестно.
pub(in crate::app) fn ordered(window: &mut Window) -> TrackOrder {
    window.wait_until("заказ сделан", |window| {
        !window.app().fake_tracker.state().orders.is_empty()
    });
    let state = window.app().fake_tracker.state();
    let order = state.orders.values().next_back();
    order.expect("заказ сделан").clone()
}

/// Сколько предметов ищут: столько видно человеку, столько же дошло и до трекера.
pub(in crate::app) fn order_count(window: &mut Window) -> usize {
    window.settle();
    window.wait_until("трекер занят ровно этим", |window| {
        let app = window.app();
        let wanted = app.state.track_tool.searches.len();
        // Поиск, который вот-вот повторят или бросят, — ещё не поиск.
        app.is_looking_for_all() && app.fake_tracker.state().orders.len() == wanted
    });
    window.app().state.track_tool.searches.len()
}

/// Ждёт, пока ищут ровно столько: о перемене монтажа служба узнаёт в своём потоке, и брошенный поиск виден ещё миг.
pub(in crate::app) fn wait_for_orders(window: &mut Window, count: usize) {
    window.wait_until(
        "поисков столько, сколько нужно",
        |window| {
            let app = window.app();
            app.is_looking_for_all()
                && app.state.track_tool.searches.len() == count
                && app.fake_tracker.state().orders.len() == count
        },
    );
}

/// Ждёт, пока трекер отпустит всё, что искал.
pub(in crate::app) fn wait_for_rest(window: &mut Window) {
    window.wait_until("поиск брошен", |window| {
        window.app().fake_tracker.state().orders.is_empty()
    });
}

/// Трекер ответил, и окно это показало.
pub(in crate::app) fn answer(window: &mut Window, progress: TrackingProgress) {
    ordered(window);
    let (share, is_over) = (progress.share, progress.outcome.is_some());
    {
        let mut state = window.app().fake_tracker.state();
        let number = *state.orders.keys().next().expect("заказ сделан");
        state.progress.insert(number, progress);
    }
    window.wait_until("окно увидело ответ", |window| {
        let app = window.app();
        let searches = &app.state.track_tool.searches;
        if is_over {
            searches.is_empty() && app.fake_tracker.state().orders.is_empty()
        } else {
            searches
                .iter()
                .any(|search| search.stage == SearchStage::Looking(share) && search.path.is_some())
        }
    });
}

pub(in crate::app) fn finish(window: &mut Window) {
    let progress = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(window, progress);
}

pub(in crate::app) fn objects(window: &Window) -> Vec<(ObjectId, String)> {
    let document = window.harness.state().document();
    let objects = document.tracked_objects().iter();
    objects.map(|it| (it.id(), it.name().to_owned())).collect()
}

fn title_x(window: &Window, title: ClipId, at: f64) -> f32 {
    let document = &window.harness.state().controller.known();
    let sights = document.sights_of(title, document.knowledge());
    let title = document.clip(title).unwrap();
    title.shown_style_at(seconds(at), &sights).pos_x
}

/// Рамку отпустили и тут же свернули окно: поиск заказан тем же кадром.
#[test]
fn a_box_drawn_by_the_last_frame_is_searched() {
    let (mut window, _) = opened();
    window.click("Track an object");
    let frame = window.harness.get_by_label("Object on the frame").rect();
    let size = Vec2::new(80.0, 40.0);
    drag_and_minimize(&mut window, frame.center() - size / 2.0, size);
    window.wait_while_minimized("заказа поиска", |app| {
        !app.fake_tracker.state().orders.is_empty()
    });
}

#[test]
fn an_object_is_boxed_searched_and_becomes_one_undo() {
    let (mut window, clip) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    let order = ordered(&mut window);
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

/// Пока искали предмет для титра, титр разрезали. Одной половине путь не отдают, иначе другая молча осталась бы стоять: предмет найден, не едет ни одна, и человеку сказано, что делать.
#[test]
fn a_title_cut_during_the_search_is_not_half_attached() {
    let (mut window, title) = titled();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    window
        .app()
        .apply_command(crate::editor::EditorCommand::SplitClips {
            clips: vec![title],
            at: seconds(3.0),
            links: crate::model::project::LinkPolicy::IgnoreLinks,
        });
    finish(&mut window);
    assert_eq!(objects(&window).len(), 1);
    let titles = window.clips(TrackKind::Text);
    assert_eq!(titles.len(), 2);
    assert!(titles.iter().all(|clip| clip.follow().is_none()));
    let said = window.app().state.last_notice.clone().unwrap();
    assert!(said.contains("the clip was cut meanwhile"), "{said}");
    // Показывали на видео под титром: за этой его копией и поедут.
    let video = window.video(0);
    let object = objects(&window)[0].0;
    let objects = window.app().document().tracked_objects();
    assert_eq!(objects.get(object).unwrap().shown_on(), Some(video));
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
    wait_for_rest(&mut window);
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

/// Сколько масок у клипа на картинке плеера.
fn masks_on_screen(window: &Window, clip: ClipId) -> usize {
    let app = window.harness.state();
    let shown = app.picture_for_tracking();
    let controller = &app.controller;
    let (stored, knowledge) = (controller.stored_document(), controller.knowledge());
    let shown = shown.map_or_else(
        || controller.document().clone(),
        |preview| preview.applied_to(stored, controller.place(), knowledge),
    );
    shown.clip(clip).unwrap().masks().masks().len()
}

#[test]
fn the_picture_is_whole_while_the_object_is_boxed_or_put_back() {
    let (mut window, clip) = opened();
    window.click("Add mask");
    window.click("Circle");
    assert_eq!(masks_on_screen(&window, clip), 1);
    let before = window.app().document().clone();
    choose(&mut window, NOTHING, "Track an object…");
    assert_eq!(
        masks_on_screen(&window, clip),
        0,
        "видно и то, что за маской"
    );
    assert_eq!(*window.app().document(), before, "сам документ не тронут");
    draw_box(&mut window);
    assert_eq!(masks_on_screen(&window, clip), 1, "рамка готова");
    finish(&mut window);
    let object = objects(&window)[0].0;
    window.app().follow_track_request(TrackRequest::Fix(object));
    window.settle();
    assert_eq!(masks_on_screen(&window, clip), 0, "рамку поправляют");
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(masks_on_screen(&window, clip), 1);
}

#[test]
fn a_title_is_boxed_on_the_picture_the_viewer_sees() {
    let (mut window, clip, title) = staged(Window::new());
    window.app().state.select_clip(clip);
    window.settle();
    window.click("Add mask");
    window.click("Circle");
    window.app().state.select_clip(title);
    window.settle();
    choose(&mut window, NOTHING, "Track an object…");
    assert!(window.app().state.track_tool.is_drawing());
    assert_eq!(masks_on_screen(&window, clip), 1);
    let hidden = Some(title);
    let expected = LivePreview::ForTracking {
        unmasked: Vec::new(),
        hidden,
    };
    assert_eq!(window.app().picture_for_tracking(), Some(expected));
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
        let document = &window.harness.state().controller.known();
        let sights = document.sights_of(clip, document.knowledge());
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
    wait_for_rest(&mut window);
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

/// Окно с найденным предметом, который с четвёртой по пятую секунду не видно; плеер стоит там же.
fn lost_for_a_second() -> (Window, ObjectId) {
    let (mut window, _) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let object = objects(&window)[0].0;
    window.seek(4.5);
    window.app().follow_track_request(TrackRequest::Fix(object));
    window.settle();
    (window, object)
}

fn trust_at(window: &Window, object: ObjectId, at: f64) -> Option<model::tracking::Trust> {
    let objects = window.harness.state().document().tracked_objects();
    objects.get(object).unwrap().path().trust_at(seconds(at))
}

fn place_at(window: &Window, object: ObjectId, at: f64) -> f32 {
    let objects = window.harness.state().document().tracked_objects();
    let path = objects.get(object).unwrap().path();
    path.pose_at(seconds(at)).place.x
}

/// Кадры, которые движок нашёл бы по заказу: предмет стоит на месте рамки.
fn found_for(order: &TrackOrder) -> Vec<Sighting> {
    let frames = sightings(FRAMES).into_iter();
    let frames = frames.filter(|it| order.span.start <= it.from && it.from < order.span.end);
    frames
        .map(|sighting| Sighting {
            center: order.outline.center,
            surface: box_around(order.outline.center),
            trust: Trust::Sure,
            ..sighting
        })
        .collect()
}

#[test]
fn a_bad_part_is_tracked_again_from_the_box_put_back() {
    let (mut window, object) = lost_for_a_second();
    let frame = window.harness.get_by_label("Box to put back").rect();
    // Предмет ушёл на 0,045 ширины вправо от середины; рамку ведут вниз.
    let on_box = frame.center() + Vec2::new(20.0, 0.0);
    drag(&mut window, on_box, Vec2::new(0.0, 60.0));
    window.click("Track again");
    let order = ordered(&mut window);
    assert!((order.outline.center[0] - 0.045).abs() < 2e-3);
    assert!(order.outline.center[1] > 0.02, "рамку опустили");
    assert_eq!(order.at, to_media_time(seconds(4.5)));
    assert!(order.span.start < to_media_time(seconds(4.0)));
    assert!(order.span.start > to_media_time(seconds(3.9)));
    assert!(order.span.end > to_media_time(seconds(5.0)));
    assert!(order.span.end < to_media_time(seconds(5.1)));
    assert!(
        window.harness.query_by_label("Track again").is_none(),
        "вторую починку поверх первой не просят"
    );
    let before = place_at(&window, object, 7.0);
    let progress = TrackingProgress {
        sightings: found_for(&order),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(&mut window, progress);
    let sure = Some(model::tracking::Trust::Sure);
    assert_eq!(trust_at(&window, object, 4.5), sure);
    assert_eq!(
        place_at(&window, object, 7.0),
        before,
        "остальное не тронуто"
    );
    assert_eq!(objects(&window).len(), 1);
    window.press(Modifiers::CTRL, Key::Z);
    let hidden = Some(model::tracking::Trust::Hidden);
    assert_eq!(trust_at(&window, object, 4.5), hidden, "одна отмена");
}

/// Пока чинили, путь под рамкой поправили в другом месте. Окно не повторяет просьбу за человека: говорит об этом, рамка стоит, где он её поставил, и кнопка на месте.
#[test]
fn a_path_changed_meanwhile_is_left_alone_and_the_button_is_back() {
    let (mut window, object) = lost_for_a_second();
    let frame = window.harness.get_by_label("Box to put back").rect();
    let on_box = frame.center() + Vec2::new(20.0, 0.0);
    drag(&mut window, on_box, Vec2::new(0.0, 60.0));
    window.click("Track again");
    ordered(&mut window);
    let moved = window.app().state.track_tool.moved_box(seconds(4.5));
    assert!(moved.is_some());
    let document = window.app().document().clone();
    let path = document.tracked_objects().get(object).unwrap().path();
    let mut points = path.points().to_vec();
    let by_hand = points.iter_mut().find(|own| own.from >= seconds(4.7));
    by_hand.unwrap().pose.place.y = 0.2;
    window.app().edit_tracking(TrackingEdit::Mend {
        object,
        path: MotionPath::new(points).unwrap(),
        checked: None,
    });
    wait_for_rest(&mut window);
    window.wait_until(
        "окно узнало, что путь другой",
        |window| window.app().state.track_tool.searches.is_empty(),
    );
    window.settle();
    assert!(window.app().fake_tracker.state().orders.is_empty());
    let notice = window.app().state.last_notice.clone().unwrap();
    assert!(notice.contains("changed meanwhile"), "{notice}");
    let still = window.app().state.track_tool.moved_box(seconds(4.5));
    assert_eq!(still, moved, "рамку не сбили");
    window.click("Track again");
    let order = ordered(&mut window);
    assert!(order.outline.center[1] > 0.02, "ищут от той же рамки");
}

/// Починка идёт в одной ветке, а человек ушёл в другую и поправляет там рамку. Чужого хода здесь не видно, чинить тот же предмет можно, а конец чужой починки его рамки не
/// касается.
#[test]
fn a_repair_in_another_variant_does_not_touch_the_box_in_hand() {
    let (mut window, object) = lost_for_a_second();
    let aside = window.app().controller.make_variant("Aside").unwrap();
    window.click("Track again");
    let order = ordered(&mut window);

    assert!(window.app().show_variant(aside));
    window.settle();
    window.seek(4.5);
    window.app().follow_track_request(TrackRequest::Fix(object));
    window.settle();
    assert!(window.app().state.track_tool.searches.is_empty());
    let frame = window.harness.get_by_label("Box to put back").rect();
    let on_box = frame.center() + Vec2::new(20.0, 0.0);
    drag(&mut window, on_box, Vec2::new(0.0, 60.0));
    let moved = window.app().state.track_tool.moved_box(seconds(4.5));
    assert!(moved.is_some());
    answer(
        &mut window,
        TrackingProgress {
            sightings: found_for(&order),
            share: 1.0,
            outcome: Some(Ok(())),
        },
    );
    wait_for_rest(&mut window);
    let still = window.app().state.track_tool.moved_box(seconds(4.5));
    assert_eq!(still, moved, "чужая починка рамки не касается");
    let hidden = Some(model::tracking::Trust::Hidden);
    assert_eq!(trust_at(&window, object, 4.5), hidden, "эта ветка прежняя");
    assert!(window.app().show_variant(protocol::VariantId::MAIN));
    // Трекер своё отдал раньше, чем путь лёг в проект: между ними ещё сдача работы.
    window.wait_until("в той починено", |window| {
        trust_at(window, object, 4.5) == Some(model::tracking::Trust::Sure)
    });
}

#[test]
fn the_next_problem_is_one_click_away_until_a_human_decides() {
    let (mut window, _) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let object = objects(&window)[0].0;
    window.click("Next problem of Object 1");
    let playhead = window.app().state.player.playhead();
    let away = (playhead.as_secs_f64() - 4.0).abs();
    assert!(away < 0.04, "встали на начало плохого места: {playhead:?}");
    assert_eq!(window.app().state.track_tool.fixed_object(), Some(object));
    // Предмета тут и правда не видно: человек так и сказал, и больше сюда не зовут.
    window.click("Leave hidden");
    assert!(
        window
            .harness
            .query_by_label("Next problem of Object 1")
            .is_none()
    );
    window.press(Modifiers::CTRL, Key::Z);
    window.harness.get_by_label("Next problem of Object 1");
}

#[test]
fn a_bad_part_is_glided_across_and_a_good_one_can_be_redone_from_here() {
    let (mut window, object) = lost_for_a_second();
    window.click("Glide across");
    let sure = Some(model::tracking::Trust::Sure);
    assert_eq!(trust_at(&window, object, 4.5), sure);
    // Кадр стал хорошим: теперь с него можно только пересчитать остаток.
    window.click("Track from here");
    let span = ordered(&mut window).span;
    assert_eq!(span.start, to_media_time(seconds(4.5)));
    assert_eq!(span.end, to_media_time(seconds(8.0)));
    // Предмет убрали, пока его чинили: находка молча пропадает.
    let remove = TrackingEdit::Remove { object };
    window.app().edit_tracking(remove);
    wait_for_rest(&mut window);
    window.wait_until(
        "окно узнало, что искать нечего",
        |window| window.app().state.track_tool.searches.is_empty(),
    );
    assert!(window.app().state.last_notice.is_none());
    assert!(objects(&window).is_empty());
}

#[test]
fn fixing_is_left_by_the_button_escape_or_another_selection() {
    let (mut window, object) = lost_for_a_second();
    let fixed = |window: &mut Window| window.app().state.track_tool.fixed_object();
    // Мимо кнопки: под полоской предмета клипов нет, и поправка не должна пропасть.
    let button = window.harness.get_by_label("Track again").rect();
    let beside = button.left_center() - Vec2::new(30.0, 0.0);
    window.click_at(beside, PRIMARY, Modifiers::NONE);
    assert_eq!(fixed(&mut window), Some(object));
    window.click("Finish fixing the track");
    assert_eq!(fixed(&mut window), None);
    assert!(window.harness.query_by_label("Track again").is_none());
    window.app().follow_track_request(TrackRequest::Fix(object));
    window.settle();
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(fixed(&mut window), None);
    window.app().follow_track_request(TrackRequest::Fix(object));
    window.app().state.clear_selection();
    window.settle();
    assert_eq!(fixed(&mut window), None);
}

#[test]
fn the_box_on_the_frame_belongs_to_what_is_selected() {
    let (mut window, clip, title) = staged(Window::new());
    window.app().state.select_clip(title);
    window.settle();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    finish(&mut window);
    window.app().state.select_clip(clip);
    window.settle();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let [(followed, _), (other, _)] = objects(&window)[..] else {
        panic!("предметов должно быть два");
    };
    let mut fix_with_title = |object| {
        window.app().state.select_clip(clip);
        window.app().follow_track_request(TrackRequest::Fix(object));
        window.settle();
        assert_eq!(window.app().state.track_tool.fixed_object(), Some(object));
        window.app().state.select_clip(title);
        window.settle();
        window.app().state.track_tool.fixed_object()
    };
    assert_eq!(fix_with_title(followed), Some(followed), "титр едет за ним");
    assert_eq!(fix_with_title(other), None, "титр о нём не знает");
}

/// Пока искали второй предмет, снова взялись за первый: на кадре и под Delete остаётся он. Не выбирали ничего — виден найденный.
#[test]
fn an_object_found_late_does_not_replace_the_one_chosen_since() {
    for chooses in [false, true] {
        let (mut window, _) = opened();
        window.click("Track an object");
        draw_box(&mut window);
        finish(&mut window);
        let first = objects(&window)[0].0;
        let choose = |window: &mut Window| {
            window.app().follow_track_request(TrackRequest::Open(first));
        };
        choose(&mut window);
        window.click("Track an object");
        draw_box(&mut window);
        if chooses {
            choose(&mut window);
        }
        finish(&mut window);
        let second = objects(&window)[1].0;
        let state = &window.app().state;
        let seen = (state.track_tool.open_object(), state.last_choice());
        let expected = if chooses {
            (Some(first), LastChoice::Tracked(first))
        } else {
            (Some(second), LastChoice::Nothing)
        };
        assert_eq!(seen, expected);
    }
}

/// Вместе с картинкой выделен и её звук: имя предмета набирают за один раз, и одна отмена возвращает прежнее.
#[test]
fn a_name_typed_while_the_sound_is_selected_too_is_one_edit() {
    let mut window = Window::new();
    let project = operations::demo::Demo::new().project;
    let object = project.tracked_objects().iter().next().unwrap();
    let (object, source, before) = (object.id(), object.source(), object.name().to_owned());
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let mut shown = clips.filter(|clip| clip.media_source() == Some(source) && clip.has_picture());
    let clip = shown.next().unwrap().id();
    let sounds = project.linked_partners(clip);
    assert!(!sounds.is_empty(), "у видео есть свой звук");
    window.app().replace_document(project, DocumentOrigin::New);
    for clip in [clip].into_iter().chain(sounds) {
        window.app().state.toggle_clip_selection(clip);
    }
    window
        .app()
        .follow_track_request(TrackRequest::Open(object));
    window.settle();
    let name = By::new().role(Role::TextInput).value(before.as_str());
    window.harness.get(name).focus();
    window.settle();
    window.press(Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Text("Car".to_owned()));
    window.settle();
    assert_eq!(objects(&window)[0].1, before, "набирают — ещё не назвали");
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(objects(&window)[0].1, "Car");
    window.app().apply_actions(vec![EditorAction::Undo]);
    window.settle();
    assert_eq!(objects(&window)[0].1, before);
    assert!(!window.app().controller.can_undo(), "правка была одна");
}
