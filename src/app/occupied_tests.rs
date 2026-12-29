//! Клип мышью ведут на занятое место: он уходит на свободную дорожку, прижимается или затирает.
use super::gesture_tests::{drag_from_to, drag_steps, secs, video_chips};
use super::tests::{clip_chip_rects, raw_input, run_frame_output};
use super::*;
use crate::model::{
    ids::ClipId,
    media::MediaKind,
    project::{ClipSpec, Project, Speed, TrackKind},
    time::{Time, TimeRange},
};
use crate::test_support::DirectEdits;
use crate::workspace::{OccupiedChoice, OccupiedSettings};
use egui::{Context, Rect, Vec2};

/// Два титра на одной дорожке над клипом на десять секунд.
struct Scene {
    app: EditorApp,
    context: Context,
    titles: [ClipId; 2],
}

/// Клип, его дорожка сверху, начало и конец.
type Laid = (ClipId, usize, Time, Time);

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let titles = project.add_track(TrackKind::Text, "T1");
        let main = project.add_track(TrackKind::Video, "V1");
        let film = project
            .add_media_source("Film", MediaKind::Video, secs(60.0))
            .unwrap();
        let range = |from: f64, to: f64| TimeRange::new(secs(from), secs(to)).unwrap();
        let shot = ClipSpec::media("shot", film, range(0.0, 10.0), Time::ZERO, Speed::NORMAL);
        project.add_clip(main, shot).unwrap();
        let titles = [(0.0, 2.0), (4.0, 8.0)].map(|(from, to)| {
            let title = ClipSpec::text("title", "title", range(from, to));
            project.add_clip(titles, title).unwrap()
        });
        Self {
            app: EditorApp::for_tests_with_project(AppConfig::default(), project),
            context: Context::default(),
            titles,
        }
    }

    fn chips(&mut self) -> Vec<Rect> {
        self.context = Context::default();
        let frame = run_frame_output(&self.context, &mut self.app, raw_input(Vec::new(), 0.0));
        clip_chip_rects(&frame.shapes, self.app.config.theme.clip_text)
    }

    /// Ведёт первый титр на столько секунд вправо.
    fn drag_first(&mut self, seconds: f32) {
        let chip = self.chips()[0];
        let by = Vec2::new(chip.width() / 2.0 * seconds, 0.0);
        let from = chip.center();
        drag_from_to(&self.context, &mut self.app, from, from + by);
    }

    fn laid(&self) -> Vec<Laid> {
        let rows = self.app.document().tracks().iter().enumerate();
        let titles = rows.filter(|(_, track)| track.kind() == TrackKind::Text);
        titles
            .flat_map(|(row, track)| {
                let clips = track.clips().iter();
                clips.map(move |clip| (clip.id(), row, clip.start(), clip.end()))
            })
            .collect()
    }

    fn undo_brings_back(&mut self, before: &[Laid]) {
        self.app.controller.undo().unwrap();
        assert_eq!(self.laid(), before);
        assert!(!self.app.controller.can_undo(), "перенос — одна отмена");
    }
}

#[test]
fn a_title_dropped_on_another_takes_a_track_of_its_own() {
    let mut scene = Scene::new();
    let before = scene.laid();
    let [first, second] = scene.titles;
    scene.drag_first(5.0);
    let laid = scene.laid();
    assert_eq!(laid[0], (first, 0, secs(5.0), secs(7.0)));
    assert_eq!(laid[1], (second, 1, secs(4.0), secs(8.0)));
    scene.undo_brings_back(&before);
}

/// Пока клип ведут, документ показывает честное место, а мимо занятого он едет по своей дорожке.
#[test]
fn a_title_led_past_its_neighbour_stays_on_its_track() {
    let mut scene = Scene::new();
    let first = scene.titles[0];
    let chip = scene.chips()[0];
    let to = chip.center() + Vec2::new(chip.width() / 2.0 * 8.5, 0.0);
    drag_steps(&scene.context, &mut scene.app, chip.center(), to);
    assert_eq!(scene.laid()[1].0, first);
    assert_eq!(scene.laid()[1].1, 0);
    assert_eq!(scene.app.document().tracks().len(), 2);
}

#[test]
fn a_title_that_touched_its_neighbour_is_pressed_to_it() {
    let mut scene = Scene::new();
    let point = scene.chips()[0].width() / 2.0;
    // Заехал на двадцать точек: дальше прилипания, но ближе «занято».
    scene.drag_first(2.0 + 20.0 / point);
    let laid = scene.laid();
    assert_eq!(laid[0], (scene.titles[0], 0, secs(2.0), secs(4.0)));
    // Ноль в настройках выключает прижимание.
    let mut scene = Scene::new();
    let settings = OccupiedSettings {
        press_within: 0.0,
        ..Default::default()
    };
    scene.app.change_settings(|own| own.occupied = settings);
    scene.drag_first(2.0 + 20.0 / point);
    assert_eq!(scene.app.document().tracks().len(), 3);
}

#[test]
fn the_setting_makes_a_dropped_title_cut_what_was_there() {
    let mut scene = Scene::new();
    let settings = OccupiedSettings {
        clip: OccupiedChoice::Replace,
        ..Default::default()
    };
    scene.app.change_settings(|own| own.occupied = settings);
    let before = scene.laid();
    let [first, second] = scene.titles;
    scene.drag_first(5.0);
    let laid = scene.laid();
    assert_eq!(laid.len(), 3, "нижний титр разрезан надвое: {laid:?}");
    assert_eq!(laid[0], (second, 0, secs(4.0), secs(5.0)));
    assert_eq!(laid[1], (first, 0, secs(5.0), secs(7.0)));
    assert_eq!((laid[2].2, laid[2].3), (secs(7.0), secs(8.0)));
    scene.undo_brings_back(&before);
}

/// Край титра тянут далеко за соседа: он останавливается у него, а не накрывает.
#[test]
fn an_edge_stops_at_the_neighbour() {
    let mut scene = Scene::new();
    let chip = scene.chips()[0];
    let from = egui::Pos2::new(chip.right() - 1.0, chip.center().y);
    let to = from + Vec2::new(chip.width() * 2.0, 0.0);
    drag_from_to(&scene.context, &mut scene.app, from, to);
    let laid = scene.laid();
    assert_eq!(laid[0], (scene.titles[0], 0, secs(0.0), secs(4.0)));
    assert_eq!(laid.len(), 2);
}

/// Клавиши двигают титр только до соседа, даже если между ними был просвет.
#[test]
fn a_nudge_stops_at_the_neighbour() {
    let mut scene = Scene::new();
    scene.app.state.select_clip(scene.titles[0]);
    // Просвет — две секунды, а просят больше трёх.
    let nudge = crate::ui::editor_request::EditorActionRequest::NudgeFrames(100);
    scene.app.invoke_editor_action(nudge, &scene.context);
    assert_eq!(scene.laid()[0], (scene.titles[0], 0, secs(2.0), secs(4.0)));
}

/// Картинку сняли с главной дорожки: её звук не ложится поверх звука соседей.
#[test]
fn the_sound_of_a_lifted_picture_gets_its_own_track() {
    let mut project = Project::new(Default::default());
    let [over, main, sound] = [
        (TrackKind::Video, "V2"),
        (TrackKind::Video, "V1"),
        (TrackKind::Audio, "A1"),
    ]
    .map(|(kind, name)| project.add_track(kind, name));
    let film = project
        .add_media_source("Film", MediaKind::Video, secs(60.0))
        .unwrap();
    let voice = project
        .add_media_source("Voice", MediaKind::Audio, secs(60.0))
        .unwrap();
    let mut add = |track, media, kind, from: f64| {
        let range = TimeRange::new(secs(from), secs(from + 2.0)).unwrap();
        let spec = ClipSpec::media("clip", media, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, spec.with_stream(kind)).unwrap()
    };
    add(over, film, MediaKind::Video, 6.0);
    let pictures = [0.0, 2.0, 4.0].map(|at| add(main, film, MediaKind::Video, at));
    let sounds = [0.0, 2.0, 4.0].map(|at| add(sound, voice, MediaKind::Audio, at));
    for (picture, sound) in pictures.into_iter().zip(sounds) {
        project.link_clips(&[picture, sound]).unwrap();
    }
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let context = Context::default();
    let mut chips = video_chips(&context, &mut app);
    chips.sort_by(|a, b| {
        (a.top(), a.left())
            .partial_cmp(&(b.top(), b.left()))
            .unwrap()
    });
    let (above, taken) = (chips[0], chips[2]);
    let to = egui::Pos2::new(taken.center().x - taken.width() * 0.5, above.center().y);
    drag_from_to(&context, &mut app, taken.center(), to);
    let document = app.document();
    for track in document.tracks() {
        for pair in track.clips().windows(2) {
            assert!(pair[0].end() <= pair[1].start(), "{}", track.name());
        }
    }
    let lifted = document.clip(pictures[1]).unwrap();
    let own = document.clip(sounds[1]).unwrap();
    assert_eq!(lifted.timeline(), own.timeline(), "пара не разъехалась");
    assert_ne!(document.track_of_clip(sounds[1]).unwrap().id(), sound);
}
