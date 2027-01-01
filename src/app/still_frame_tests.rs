//! Кадр, в котором ничего не меняется, на тысячах клипов. Окно рисует их каждый раз, и ради каждого нельзя обходить весь монтаж: получился бы квадрат. Время
//! здесь не меряют, оно зависит от машины: считают сами обходы.
use super::{
    editing_tests::Window,
    variant_panel_tests::{fading, make, open_changes},
    window_cost_tests::thousands_of_clips,
    *,
};
use crate::test_support::{clip_searches, heavy_work_done};
use egui::{Event, Pos2};
use egui_kittest::kittest::Queryable as _;

/// Столько раз за кадр можно найти клип по номеру: выделенный, ведомый, тот, что под указателем. От числа клипов это не зависит.
const FEW: u64 = 40;

fn window() -> Window {
    let mut window = Window::new();
    let film = thousands_of_clips();
    window.app().replace_document(film, DocumentOrigin::New);
    window.settle();
    window
}

/// Сколько клипов искали по номеру за один такой же кадр.
fn searches_of_a_frame(window: &mut Window) -> u64 {
    window.harness.step();
    let before = clip_searches();
    window.harness.step();
    clip_searches() - before
}

fn point(window: &mut Window, at: Pos2) {
    window.harness.event(Event::PointerMoved(at));
    window.settle();
}

#[test]
fn a_still_frame_does_not_walk_the_montage_for_every_clip() {
    let mut window = window();
    let still = searches_of_a_frame(&mut window);
    assert!(still < FEW, "в неподвижном кадре клипы искали {still} раз");
    // Указатель над картинкой: что под ним, спрашивают каждый кадр.
    let picture = window.harness.get_by_label("Project frame").rect();
    point(&mut window, picture.center());
    let hovering = searches_of_a_frame(&mut window);
    assert!(hovering < FEW, "под указателем клипы искали {hovering} раз");
}

/// Столько роликов поменяли в ветке: на экране перемен больше, чем строк в панели.
const CHANGED: usize = 60;

/// Панель ветки, где поменяли десятки роликов: сравнение сделано один раз, и от кадра к кадру его только показывают.
#[test]
fn an_open_panel_of_a_branch_shows_what_is_already_counted() {
    let mut window = window();
    make(&mut window, "Bright");
    let tracks = window.app().document().tracks().iter();
    let videos = tracks.flat_map(|track| track.clips()).step_by(2);
    let videos: Vec<_> = videos.map(|clip| clip.id()).take(CHANGED).collect();
    for clip in videos {
        window.app().apply_command(fading(clip, 40.0));
    }
    window.settle();
    open_changes(&mut window, "Bright");
    window.wait_until("ветки сравнили", |window| {
        let taking = window.app().state.variants.taking.as_ref();
        taking.is_some_and(|taking| taking.comparison().is_some())
    });
    window.settle();
    let comparison = |window: &mut Window| {
        let taking = window.app().state.variants.taking.as_ref();
        Arc::as_ptr(taking.unwrap().comparison().unwrap())
    };
    let (known, work) = (comparison(&mut window), heavy_work_done());
    let searches = searches_of_a_frame(&mut window);
    assert!(searches < FEW, "с панелью клипы искали {searches} раз");
    assert_eq!(heavy_work_done(), work, "документ обошли ради панели");
    assert_eq!(comparison(&mut window), known, "ветки сравнили заново");
}
