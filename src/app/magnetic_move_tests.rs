//! Перенос клипов мышью, когда включён магнит главной дорожки.

use super::gesture_tests::{drag_from_to, secs, video_chips};
use super::tests::{clip_chip_rects, raw_input, run_frame_output};
use super::*;
use crate::model::ids::{ClipId, TrackId};
use crate::model::keyframe::StyleParameter;
use crate::model::media::MediaKind;
use crate::model::project::{ClipSpec, NewTrackPlace, Project, Speed, TrackKind};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};
use crate::test_support::DirectEdits;
use egui::{Context, Pos2, Rect, Vec2};

/// Три клипа встык по две секунды, у каждого свой связанный звук.
struct Scene {
    app: EditorApp,
    context: Context,
    video: Vec<ClipId>,
    audio: Vec<ClipId>,
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let (v1, a1) = (
            project.add_track(TrackKind::Video, "V1"),
            project.add_track(TrackKind::Audio, "A1"),
        );
        let film = project
            .add_media_source("Film", MediaKind::Video, secs(60.0))
            .unwrap();
        let voice = project
            .add_media_source("Voice", MediaKind::Audio, secs(60.0))
            .unwrap();
        let mut add = |track: TrackId, media, kind, from: f64| {
            let range = TimeRange::new(secs(from), secs(from + 2.0)).unwrap();
            let spec = ClipSpec::media("clip", media, range, secs(10.0), Speed::NORMAL);
            project.add_clip(track, spec.with_stream(kind)).unwrap()
        };
        let video = [0.0, 2.0, 4.0].map(|at| add(v1, film, MediaKind::Video, at));
        let audio = [0.0, 2.0, 4.0].map(|at| add(a1, voice, MediaKind::Audio, at));
        for pair in video.iter().zip(audio) {
            project.link_clips(&[*pair.0, pair.1]).unwrap();
        }
        Self {
            app: EditorApp::for_tests_with_project(AppConfig::default(), project),
            context: Context::default(),
            video: video.to_vec(),
            audio: audio.to_vec(),
        }
    }

    fn chips(&mut self) -> Vec<Rect> {
        // Каждый жест идёт в своём контексте: часы кадров начинаются заново.
        self.context = Context::default();
        video_chips(&self.context, &mut self.app)
    }

    fn sound_chips(&mut self) -> Vec<Rect> {
        self.context = Context::default();
        let frame = run_frame_output(&self.context, &mut self.app, raw_input(Vec::new(), 0.0));
        clip_chip_rects(&frame.shapes, self.app.config.theme.clip_audio)
    }

    /// Клипы главной дорожки не заходят друг на друга.
    fn assert_no_overlap(&self) {
        let document = self.app.document();
        let clips = document.main_track().and_then(|main| document.track(main));
        for pair in clips.unwrap().clips().windows(2) {
            assert!(
                pair[0].end() <= pair[1].start(),
                "клипы перекрылись: {:?} и {:?}",
                pair[0].timeline(),
                pair[1].timeline()
            );
        }
    }

    fn drag(&mut self, from: Pos2, by: Vec2) {
        drag_from_to(&self.context, &mut self.app, from, from + by);
    }

    /// Начала клипов: звук обязан стоять ровно там же, где его картинка.
    fn starts(&self) -> [Time; 3] {
        let start = |clip: &ClipId| self.app.document().clip(*clip).unwrap().start();
        let video: Vec<Time> = self.video.iter().map(start).collect();
        let audio: Vec<Time> = self.audio.iter().map(start).collect();
        assert_eq!(video, audio, "звук разошёлся с картинкой");
        video.try_into().unwrap()
    }

    fn row_of(&self, clip: ClipId) -> usize {
        let tracks = self.app.document().tracks();
        tracks
            .iter()
            .position(|track| track.clip(clip).is_some())
            .unwrap()
    }
}

#[test]
fn clips_change_places_and_leave_no_gaps() {
    let mut scene = Scene::new();
    let chips = scene.chips();
    // Первый клип — за середину второго.
    scene.drag(chips[0].center(), Vec2::new(chips[0].width() * 0.7, 0.0));
    assert_eq!(scene.starts(), [secs(2.0), secs(0.0), secs(4.0)]);
    scene.app.controller.undo().unwrap();
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    assert!(!scene.app.controller.can_undo(), "перенос — одна отмена");

    // Последний — в самое начало.
    let chips = scene.chips();
    scene.drag(chips[2].center(), chips[0].center() - chips[2].center());
    assert_eq!(scene.starts(), [secs(2.0), secs(4.0), secs(0.0)]);
}

#[test]
fn a_short_nudge_leaves_the_montage_as_it_was() {
    let mut scene = Scene::new();
    let chip = scene.chips()[1];
    scene.drag(chip.center(), Vec2::new(chip.width() * 0.3, 0.0));
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    assert!(!scene.app.controller.can_undo());
}

/// Переход между клипами, которые вернулись на место в том же жесте, остаётся.
#[test]
fn a_transition_survives_a_round_trip() {
    let mut scene = Scene::new();
    let [first, second] = [scene.video[0], scene.video[1]];
    scene
        .app
        .apply_actions(vec![EditorAction::Command(EditorCommand::AddTransition {
            joint: crate::test_support::cut(first, second),
            kind: crate::test_support::transition("cross_dissolve"),
            duration: secs(0.5),
        })]);
    assert_eq!(scene.app.document().transitions().len(), 1);
    let chips = scene.chips();
    let from = chips[0].center();
    let away = from + Vec2::new(chips[0].width() * 0.7, 0.0);
    drag_through(&mut scene, &[from, away, from]);
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    assert_eq!(scene.app.document().transitions().len(), 1);
}

/// Ведёт мышь по точкам, не отпуская кнопки до последней.
fn drag_through(scene: &mut Scene, path: &[Pos2]) {
    use super::tests::{pointer_events, run_frame};
    let mut time = 1.0;
    let mut frame = |scene: &mut Scene, events| {
        run_frame(&scene.context, &mut scene.app, events, time);
        time += 0.01;
    };
    frame(scene, pointer_events(path[0], true));
    for point in &path[1..] {
        frame(scene, vec![egui::Event::PointerMoved(*point)]);
        frame(scene, vec![egui::Event::PointerMoved(*point)]);
    }
    let last = path[path.len() - 1];
    frame(scene, pointer_events(last, false));
}

/// Клип уводят выше всех дорожек: появляется новая, монтаж под ним смыкается, звук едет с ним.
#[test]
fn a_clip_dragged_above_the_tracks_gets_its_own() {
    let mut scene = Scene::new();
    let chip = scene.chips()[1];
    let right = chip.width() * 0.25;
    scene.drag(chip.center(), Vec2::new(right, -chip.height() * 1.5));
    let lifted = scene.video[1];
    // Свою дорожку получил и звук: под ним лежал бы звук соседей.
    assert_eq!(scene.app.document().tracks().len(), 4);
    assert_eq!(scene.row_of(lifted), 0);
    assert_eq!(scene.row_of(scene.audio[1]), 3);
    let starts = scene.starts();
    assert_eq!([starts[0], starts[2]], [secs(0.0), secs(2.0)]);
    assert!((starts[1].as_secs_f64() - 2.5).abs() < 0.05);
    scene.app.controller.undo().unwrap();
    assert_eq!(scene.app.document().tracks().len(), 2);
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    scene.app.controller.redo().unwrap();

    // И обратно, на главную: клип встаёт на ближнюю склейку, остальные расступаются.
    let chips = scene.chips();
    // Плашки перечислены в порядке отрисовки: верхний слой последний.
    let [bottom, .., top] = chips[..] else {
        panic!("на экране три клипа: {chips:?}");
    };
    let down = bottom.center().y - top.center().y;
    scene.drag(top.center(), Vec2::new(-right * 1.2, down));
    assert_eq!(scene.row_of(lifted), scene.row_of(scene.video[0]));
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
}

/// Строка названия звукового клипа. За неё клип носят между дорожками: по середине идёт линия
/// громкости, и движение вниз оттуда убавляет звук.
fn title(chip: Rect) -> Pos2 {
    Pos2::new(chip.center().x, chip.top() + 8.0)
}

/// Звук уводят на новую дорожку: картинка остаётся в монтаже и ни на кого не наезжает.
#[test]
fn a_sound_dragged_below_the_tracks_keeps_its_picture_in_the_montage() {
    for sideways in [0.0, 0.3, 0.8, -0.8, 3.0] {
        let mut scene = Scene::new();
        let chip = scene.sound_chips()[1];
        let by = Vec2::new(chip.width() * sideways, chip.height() * 3.0);
        scene.drag(title(chip), by);
        assert_eq!(scene.app.document().tracks().len(), 3, "сдвиг {sideways}");
        assert_eq!(scene.row_of(scene.audio[1]), 2);
        // Внутри сверяется и то, что пары не разошлись.
        scene.starts();
        scene.assert_no_overlap();
        scene.app.controller.undo().unwrap();
        assert_eq!(scene.app.document().tracks().len(), 2);
        assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    }
}

/// Без магнита соседи не расступаются: звук не уводит картинку на занятое место.
#[test]
fn without_the_magnet_a_sound_does_not_push_its_picture_onto_a_neighbour() {
    let mut scene = Scene::new();
    scene.app.state.timeline.toggle_main_magnet();
    let chip = scene.sound_chips()[1];
    let by = Vec2::new(chip.width() * 0.4, chip.height() * 3.0);
    scene.drag(title(chip), by);
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
    assert_eq!(scene.app.document().tracks().len(), 2);
    // Справа от последнего клипа свободно: пара едет целиком.
    let chip = scene.sound_chips()[2];
    scene.drag(title(chip), by);
    assert_eq!(scene.app.document().tracks().len(), 3);
    assert!(scene.starts()[2] > secs(4.5));
    scene.assert_no_overlap();
}

/// Картинке не хватило места, она встала на новую дорожку, и её звук пришёл туда же.
#[test]
fn without_the_magnet_a_lifted_picture_takes_its_sound_along() {
    let mut scene = Scene::new();
    scene.app.state.timeline.toggle_main_magnet();
    let chip = scene.chips()[0];
    scene.drag(chip.center(), Vec2::new(chip.width() * 0.5, 0.0));
    assert_eq!(scene.app.document().tracks().len(), 4);
    assert_eq!(scene.row_of(scene.audio[0]), 3);
    assert!((scene.starts()[0].as_secs_f64() - 1.0).abs() < 0.1);
    scene.assert_no_overlap();
}

/// Звук переносят на соседнюю звуковую дорожку: картинка стоит, пара остаётся парой.
#[test]
fn a_linked_sound_moves_to_another_sound_track() {
    for magnet in [true, false] {
        let mut scene = Scene::new();
        if !magnet {
            scene.app.state.timeline.toggle_main_magnet();
        }
        scene
            .app
            .apply_actions(vec![EditorAction::Command(EditorCommand::MoveToNewTrack(
                crate::model::project::NewRow {
                    kind: crate::model::project::TrackKind::Audio,
                    place: crate::model::project::NewTrackPlace::Bottom,
                    clips: vec![(scene.audio[2], secs(4.0))],
                },
            ))]);
        let chips = scene.sound_chips();
        let down = Vec2::new(0.0, chips[2].center().y - chips[0].center().y);
        assert!(down.y > 10.0, "вторая звуковая дорожка ниже: {chips:?}");
        scene.drag(title(chips[0]), down);
        assert_eq!(scene.row_of(scene.audio[0]), 2, "магнит: {magnet}");
        assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
        // И обратно.
        let chips = scene.sound_chips();
        let lowest = chips
            .iter()
            .copied()
            .filter(|chip| chip.left() < chips[0].left() + 1.0 || chip.top() > chips[0].top())
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .unwrap();
        scene.drag(title(lowest), -down);
        assert_eq!(scene.row_of(scene.audio[0]), 1, "магнит: {magnet}");
    }
}

/// Кладёт секундные клипы на новую дорожку над главной.
fn with_overlay(scene: &mut Scene, starts: [f64; 2]) -> [ClipId; 2] {
    let mut project = scene.app.document().clone();
    let main = project.main_track().unwrap();
    let film = project
        .add_media_source("Over", MediaKind::Video, secs(60.0))
        .unwrap();
    let spec = |at: f64| {
        let range = TimeRange::new(secs(at), secs(at + 1.0)).unwrap();
        ClipSpec::media("over", film, range, secs(10.0), Speed::NORMAL)
            .with_stream(MediaKind::Video)
    };
    // Дорожку «над главной» заводит только перенос, поэтому первый клип сперва стоит в конце.
    let first = project.add_clip(main, spec(20.0)).unwrap();
    project
        .move_clip_to_new_track(first, secs(starts[0]), NewTrackPlace::Above(main))
        .unwrap();
    let overlay = project
        .tracks()
        .iter()
        .find(|track| track.clip(first).is_some())
        .unwrap()
        .id();
    let second = project.add_clip(overlay, spec(starts[1])).unwrap();
    assert_eq!(project.main_track(), Some(main));
    scene.app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    [first, second]
}

/// Клип занесли на главную дорожку и увели, не отпуская: раздвинутый монтаж смыкается.
#[test]
fn a_clip_taken_through_the_main_track_leaves_no_hole() {
    for above_all in [false, true] {
        let mut scene = Scene::new();
        let [over, _] = with_overlay(&mut scene, [2.5, 9.0]);
        let chips = scene.chips();
        let top = chips.iter().map(Rect::top).fold(f32::MAX, f32::min);
        let on_top = |chip: &&Rect| chip.top() < top + 1.0;
        let chip = *chips
            .iter()
            .filter(on_top)
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .unwrap();
        let main_y = chips.iter().find(|chip| !on_top(chip)).unwrap().center().y;
        let home = chip.center();
        let main = Pos2::new(home.x, main_y);
        let end = if above_all {
            Pos2::new(home.x, chip.top() - chip.height() * 0.6)
        } else {
            home
        };
        // Без возврата монтаж действительно расступается.
        drag_through(&mut scene, &[home, main]);
        assert_ne!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
        scene.app.controller.undo().unwrap();
        let _ = scene.chips();

        drag_through(&mut scene, &[home, main, end]);
        assert_eq!(
            scene.starts(),
            [secs(0.0), secs(2.0), secs(4.0)],
            "выше всех дорожек: {above_all}"
        );
        assert_eq!(scene.app.document().clip(over).unwrap().start(), secs(2.5));
        let tracks = scene.app.document().tracks().len();
        assert_eq!(tracks, if above_all { 4 } else { 3 });
        assert_eq!(scene.app.controller.can_undo(), above_all);
    }
}

/// Группу бросили далеко влево: она встаёт к началу, даже если клипы стоят мимо сетки кадров.
#[test]
fn a_group_thrown_left_stops_at_the_start() {
    let mut scene = Scene::new();
    let group = with_overlay(&mut scene, [1.0, 3.5123]);
    let start = |app: &EditorApp, clip| app.document().clip(clip).unwrap().start().ticks();
    let distance = start(&scene.app, group[1]) - start(&scene.app, group[0]);
    let chips = scene.chips();
    scene.app.state.set_selection(&group, false);
    let top = chips.iter().map(Rect::top).fold(f32::MAX, f32::min);
    let grabbed = *chips
        .iter()
        .filter(|chip| chip.top() < top + 1.0)
        .max_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap();
    scene.drag(grabbed.center(), Vec2::new(-grabbed.width() * 3.0, 0.0));
    assert_eq!(start(&scene.app, group[0]), 0);
    assert_eq!(start(&scene.app, group[1]), distance);
}

/// Край увели внутрь клипа и вернули: ключи и переход на месте, истории не прибавилось.
#[test]
fn an_edge_taken_away_and_back_changes_nothing() {
    let mut scene = Scene::new();
    let [first, second] = [scene.video[0], scene.video[1]];
    scene.app.apply_actions(
        [
            EditorCommand::AddTransition {
                joint: crate::test_support::cut(first, second),
                kind: crate::test_support::transition("cross_dissolve"),
                duration: secs(1.0),
            },
            EditorCommand::SetClipKeyframe {
                clip: first,
                parameter: StyleParameter::Opacity.into(),
                at: secs(1.8),
                value: 40.0.into(),
            },
        ]
        .map(EditorAction::Command)
        .to_vec(),
    );
    let before = scene.app.document().clone();
    let chip = scene.chips()[0];
    let edge = Pos2::new(chip.right() - 2.0, chip.top() + 6.0);
    let inside = edge - Vec2::new(chip.width() * 0.8, 0.0);

    drag_through(&mut scene, &[edge, inside]);
    let trimmed = scene.app.document().clip(first).unwrap().duration();
    assert!(trimmed < secs(1.0), "край взят и тянется: {trimmed:?}");
    scene.app.controller.undo().unwrap();
    assert!(*scene.app.document() == before);
    let _ = scene.chips();

    let controller = &scene.app.controller;
    let (seen, revision) = (controller.seen_version(), controller.revision());
    drag_through(&mut scene, &[edge, inside, edge]);
    assert!(*scene.app.document() == before, "что-то потерялось по пути");
    let controller = &scene.app.controller;
    assert_ne!(controller.seen_version(), seen, "край ходил");
    assert_eq!(controller.revision(), revision, "а документ прежний");
    // Пустой жест не занял места в истории: отмена снимает ключ, поставленный до него.
    scene.app.controller.undo().unwrap();
    assert!(*scene.app.document() != before);
}

/// Звук тащат вниз за край панели: дорожки едут за ним, а отпускание заканчивает перенос.
#[test]
fn a_clip_reaches_a_track_below_the_panel() {
    // Бросили сразу: клип на дорожке, которая под рукой. Подержали: доехали до последней.
    let (at_once, waited) = (sound_carried_down(0), sound_carried_down(200));
    assert!(
        at_once.0 > at_once.1,
        "звук на {} из {}",
        at_once.0,
        at_once.2
    );
    assert!(
        waited.0 + 1 >= waited.2,
        "звук на {} из {}",
        waited.0,
        waited.2
    );
}

/// Отдаёт дорожку звука после переноса, до него и последнюю.
fn sound_carried_down(frames_at_the_edge: usize) -> (usize, usize, usize) {
    use super::tests::{pointer_events, run_frame};
    let mut scene = Scene::new();
    let mut project = scene.app.document().clone();
    for number in 2..14 {
        project.add_track(TrackKind::Audio, &format!("A{number}"));
    }
    scene.app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let sound = scene.audio[0];
    let home = scene.row_of(sound);
    let from = title(scene.sound_chips()[0]);
    let bottom = Pos2::new(from.x, super::tests::HEADLESS_WINDOW.y + 60.0);
    let mut time = 1.0;
    let mut frame = |scene: &mut Scene, events| {
        run_frame(&scene.context, &mut scene.app, events, time);
        time += 0.01;
    };
    frame(&mut scene, pointer_events(from, true));
    for share in [0.3, 0.6, 1.0] {
        frame(
            &mut scene,
            vec![egui::Event::PointerMoved(from.lerp(bottom, share))],
        );
    }
    for _ in 0..frames_at_the_edge {
        frame(&mut scene, Vec::new());
    }
    frame(&mut scene, pointer_events(bottom, false));
    frame(&mut scene, Vec::new());

    assert!(!scene.app.controller.gesture_active(), "жест завис");
    let lowest = scene.app.document().tracks().len() - 1;
    let landed = scene.row_of(sound);
    scene.app.controller.undo().unwrap();
    assert_eq!(scene.row_of(sound), home, "весь перенос — одна отмена");
    (landed, home, lowest)
}

/// Звук швырнули на дорожку за краем панели и тут же вернули: жест не замирает на полпути.
#[test]
fn a_clip_thrown_below_the_panel_comes_back() {
    let mut scene = Scene::new();
    let mut project = scene.app.document().clone();
    for number in 2..14 {
        project.add_track(TrackKind::Audio, &format!("A{number}"));
    }
    scene.app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let from = scene.sound_chips()[0].center();
    let hidden = Pos2::new(from.x, super::tests::HEADLESS_WINDOW.y + 60.0);
    let before = scene.app.document().clone();
    drag_through(&mut scene, &[from, hidden, from]);
    assert!(*scene.app.document() == before);
    assert!(!scene.app.controller.can_undo());
}

/// Маркер поставили, не отпуская клип: перенос остаётся под рукой, маркер тоже.
#[test]
fn a_marker_added_while_dragging_keeps_the_move() {
    use super::tests::{pointer_events, run_frame};
    let mut scene = Scene::new();
    scene.app.state.timeline.main_magnet = false;
    let chip = *scene.chips().last().unwrap();
    let away = chip.center() + Vec2::new(chip.width() * 0.5, 0.0);
    run_frame(
        &scene.context,
        &mut scene.app,
        pointer_events(chip.center(), true),
        1.0,
    );
    for time in [1.1, 1.2] {
        let moved = vec![egui::Event::PointerMoved(away)];
        run_frame(&scene.context, &mut scene.app, moved, time);
    }
    let dragged = scene.starts();
    assert_ne!(dragged[2], secs(4.0));
    let marker = EditorCommand::AddMarker { at: secs(1.0) };
    scene.app.apply_actions(vec![EditorAction::Command(marker)]);
    assert_eq!(scene.starts(), dragged, "клип прыгнул на место");
    run_frame(
        &scene.context,
        &mut scene.app,
        pointer_events(away, false),
        1.3,
    );
    assert_eq!(scene.starts(), dragged);
    assert_eq!(scene.app.document().markers().len(), 1);
    scene.app.controller.undo().unwrap();
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(4.0)]);
}

/// Клип долго держат над дорожками: монтаж под ним смыкается один раз и не расходится.
#[test]
fn neighbours_stay_closed_while_a_clip_waits_for_a_new_track() {
    let mut scene = Scene::new();
    let chips = scene.chips();
    let home = chips[1].center();
    // Сначала клип меняется местами с соседом, потом уходит наверх.
    let swapped = home + Vec2::new(chips[1].width() * 0.7, 0.0);
    let above = Pos2::new(home.x, chips[1].top() - chips[1].height() * 0.6);
    drag_through(&mut scene, &[home, swapped, above, above]);
    scene.assert_no_overlap();
    assert_eq!(scene.starts(), [secs(0.0), secs(2.0), secs(2.0)]);
}
