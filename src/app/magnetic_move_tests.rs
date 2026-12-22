//! Перенос клипов мышью, когда включён магнит главной дорожки.

use super::gesture_tests::{drag_from_to, secs, video_chips};
use super::*;
use crate::model::creative::TransitionKind;
use crate::model::effects::BuiltInTransition;
use crate::model::ids::{ClipId, TrackId};
use crate::model::media::MediaKind;
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};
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
            outgoing: first,
            incoming: second,
            kind: TransitionKind::BuiltIn(BuiltInTransition::CrossDissolve),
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
    assert_eq!(scene.app.document().tracks().len(), 3);
    assert_eq!(scene.row_of(lifted), 0);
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
