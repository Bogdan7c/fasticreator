//! Бросок материала из библиотеки мышью: куда он встаёт и что остаётся выделенным.

use super::gesture_tests::{drag_from_to, project_with_clip, secs, video_chips};
use super::library_tests::card_rects;
use super::tests::{clip_chip_rects, pointer_events, raw_input, run_frame, run_frame_output};
use super::*;
use crate::model::project::{ClipSpec, Speed, TrackKind};
use crate::model::time::{Time, TimeRange, TimeSpan};
use crate::test_support::DirectEdits;
use egui::{Context, Event, MouseWheelUnit, Pos2, TouchPhase};

/// На дорожке стоит клип от нуля до четырёх секунд, в библиотеке — его тридцать секунд.
struct Scene {
    app: EditorApp,
    context: Context,
    card: Pos2,
    /// Плашка клипа на экране: по ней считается, куда бросать.
    chip: egui::Rect,
}

impl Scene {
    fn new() -> Self {
        let (project, _, _) = project_with_clip((0.0, 4.0), 0.0, 30.0, 1.0);
        let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
        // Отдаляем: справа от клипа нужно пустое место, куда можно бросить.
        let context = Context::default();
        video_chips(&context, &mut app);
        for _ in 0..3 {
            let whole = TimeSpan::of_project(app.document().content_duration());
            app.state.timeline.zoom_out(0.0, whole, 1000.0);
        }
        let chip = video_chips(&context, &mut app)[0];
        let card = card_rects(&context, &mut app, 0.01)[0].center();
        Self {
            app,
            context,
            card,
            chip,
        }
    }

    fn drop_at(&mut self, seconds: f32) {
        let x = self.chip.left() + self.chip.width() / 4.0 * seconds;
        let to = Pos2::new(x, self.chip.center().y);
        drag_from_to(&self.context, &mut self.app, self.card, to);
    }

    /// Начала и концы клипов первой дорожки.
    fn spans(&self) -> Vec<(Time, Time)> {
        let track = &self.app.document().tracks()[0];
        let clips = track.clips().iter();
        clips.map(|clip| (clip.start(), clip.end())).collect()
    }
}

#[test]
fn magnet_joins_dropped_material_to_the_montage() {
    // Мимо конца: встык к последнему клипу, без дыры.
    let mut scene = Scene::new();
    scene.drop_at(4.3);
    let joined = vec![(secs(0.0), secs(4.0)), (secs(4.0), secs(34.0))];
    assert_eq!(scene.spans(), joined);

    // На левую половину клипа: перед ним, а сам он отъезжает.
    let mut scene = Scene::new();
    scene.drop_at(1.0);
    let pushed = vec![(secs(0.0), secs(30.0)), (secs(30.0), secs(34.0))];
    assert_eq!(scene.spans(), pushed);
    assert_eq!(scene.app.document().tracks().len(), 1);
    scene.app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(scene.spans(), vec![(secs(0.0), secs(4.0))]);
}

#[test]
fn without_the_magnet_a_drop_near_an_edge_snaps_to_it() {
    let mut scene = Scene::new();
    scene.app.state.timeline.toggle_main_magnet();
    let pixel = 4.0 / scene.chip.width();
    scene.drop_at(4.0 + 3.0 * pixel);
    assert_eq!(scene.spans()[1].0, secs(4.0));
}

/// Край унесли далеко за материал: он встаёт ровно на предел, а не там, где застал прошлый кадр.
#[test]
fn an_edge_dragged_past_the_material_stops_exactly_at_its_end() {
    // Источник длиной шесть секунд, на дорожке видны первые четыре.
    let (project, _, clip) = project_with_clip((0.0, 4.0), 0.0, 6.0, 1.0);
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let context = Context::default();
    let chip = video_chips(&context, &mut app)[0];
    let press = Pos2::new(chip.right() - 1.0, chip.center().y);
    let far = Pos2::new(chip.right() + chip.width() * 3.0, press.y);
    drag_from_to(&context, &mut app, press, far);
    let placed = app.document().clip(clip).unwrap();
    assert_eq!(placed.end(), secs(6.0));
}

/// Файл бросают на занятое место верхней дорожки: по умолчанию он встаёт дорожкой выше, а с настройкой
/// «Replace» затирает то, что там лежало.
#[test]
fn a_drop_on_a_taken_place_above_the_montage_hides_nobody() {
    use crate::workspace::*;
    for choice in OccupiedChoice::ALL {
        let (mut project, _, _) = project_with_clip((0.0, 4.0), 0.0, 2.0, 0.5);
        project.add_track(TrackKind::Video, "V0");
        let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
        app.workspace.set_occupied(OccupiedSettings {
            clip: choice,
            ..Default::default()
        });
        let context = Context::default();
        let chips = video_chips(&context, &mut app);
        let chip = *chips
            .iter()
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap();
        let card = card_rects(&context, &mut app, 0.01)[0].center();
        let to = Pos2::new(chip.left() + chip.width() / 4.0, chip.center().y);
        drag_from_to(&context, &mut app, card, to);
        let row = |index: usize| -> Vec<(Time, Time)> {
            let clips = app.document().tracks()[index].clips().iter();
            clips.map(|clip| (clip.start(), clip.end())).collect()
        };
        let dropped = (secs(1.0), secs(3.0));
        match choice {
            OccupiedChoice::FreeTrack => {
                assert_eq!(row(0), [dropped]);
                assert_eq!(row(1), [(secs(0.0), secs(4.0))]);
            }
            OccupiedChoice::Replace => {
                let rest = [(secs(0.0), secs(1.0)), dropped, (secs(3.0), secs(4.0))];
                assert_eq!(row(0), rest);
            }
        }
        app.apply_actions(vec![EditorAction::Undo]);
        assert_eq!(app.document().clip_count(), 1, "бросок — одна отмена");
    }
}

/// Линейка лежит вплотную над верхней дорожкой: брошенное туда встаёт на новую дорожку сверху, а не
/// пропадает и не лезет в верхнюю.
#[test]
fn a_drop_above_the_top_track_makes_a_new_one() {
    for above in [6.0_f32, 14.0] {
        let mut scene = Scene::new();
        let x = scene.chip.left() + scene.chip.width() / 4.0;
        let to = Pos2::new(x, scene.chip.top() - above);
        drag_from_to(&scene.context, &mut scene.app, scene.card, to);
        let tracks = scene.app.document().tracks();
        let clips: Vec<_> = tracks.iter().map(|track| track.clips().len()).collect();
        assert_eq!(clips, [1, 1], "на {above} точек выше плашки");
        assert_eq!(tracks[0].clips()[0].start(), secs(1.0));
    }
}


/// Дорожки прокручены: файл встаёт на ту дорожку, над которой его отпустили.
#[test]
fn a_drop_on_scrolled_tracks_lands_under_the_pointer() {
    let (mut project, _, _) = project_with_clip((0.0, 2.0), 0.0, 2.0, 1.0);
    let source = project.media_sources()[0].id();
    for number in 2..=14 {
        let track = project.add_track(TrackKind::Video, &format!("V{number}"));
        let range = TimeRange::new(secs(0.0), secs(2.0)).unwrap();
        let spec = ClipSpec::media("Shot", source, range, secs(0.0), Speed::NORMAL);
        project.add_clip(track, spec).unwrap();
    }
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let context = Context::default();
    video_chips(&context, &mut app);
    // Отдаляем: справа от клипов нужно пустое место.
    for _ in 0..3 {
        let whole = TimeSpan::of_project(app.document().content_duration());
        app.state.timeline.zoom_out(0.0, whole, 1000.0);
    }
    let chip = video_chips(&context, &mut app)[0];
    let card = card_rects(&context, &mut app, 0.01)[0].center();
    // Крутим дорожки вниз и даём прокрутке остановиться.
    let wheel = vec![
        Event::PointerMoved(chip.center()),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: egui::Vec2::new(0.0, -150.0),
            phase: TouchPhase::Move,
            modifiers: Default::default(),
        },
    ];
    run_frame(&context, &mut app, wheel.clone(), 1.0);
    for step in 1..30 {
        run_frame(&context, &mut app, Vec::new(), 1.0 + f64::from(step) * 0.1);
    }
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 5.0)).shapes;
    let chips = clip_chip_rects(&shapes, app.config.theme.clip_video);
    assert_ne!(chips[0], chip, "дорожки прокрутились");
    let target = chips
        .iter()
        .filter(|seen| seen.height() > chip.height() / 2.0)
        .nth(2)
        .copied()
        .unwrap();
    let to = Pos2::new(target.left() + target.width() * 1.5, target.center().y);
    // Время идёт дальше: общий помощник протяжки начинает его с нуля.
    let steps = [
        pointer_events(card, true),
        vec![Event::PointerMoved(card.lerp(to, 0.5))],
        vec![Event::PointerMoved(to)],
        pointer_events(to, false),
    ];
    for (step, events) in steps.into_iter().enumerate() {
        run_frame(&context, &mut app, events, 10.0 + step as f64 * 0.1);
    }
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 11.0)).shapes;
    let row = clip_chip_rects(&shapes, app.config.theme.clip_video)
        .into_iter()
        .filter(|seen| (seen.center().y - target.center().y).abs() < 1.0);
    assert_eq!(row.count(), 2, "новый клип стоит на дорожке под указателем");
}
