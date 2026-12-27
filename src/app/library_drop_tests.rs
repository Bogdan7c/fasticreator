//! Бросок материала из библиотеки мышью: куда он встаёт и что остаётся выделенным.

use super::gesture_tests::{drag_from_to, project_with_clip, secs, video_chips};
use super::library_tests::card_rects;
use super::*;
use crate::model::time::{Time, TimeSpan};
use crate::test_support::DirectEdits;
use egui::{Context, Pos2};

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
    use crate::{model::project::TrackKind, workspace::*};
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
