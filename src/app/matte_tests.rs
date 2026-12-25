//! Клип внутри другого клипа глазами человека: меню масок, меню таймлайна и готовый кадр.
use super::editing_tests::Window;
use crate::{
    engine::{build_timeline, plan::PlaybackPlan, shelves::Shelves},
    library::LibraryTab,
    model::{ids::ClipId, mask::MaskVector, matte::MatteReading, project::Clip, shape::ShapeKind},
    ui::editor_request::EditorActionRequest,
};
use egui::{Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, read_pixels},
    timeline::PixelSize,
};

/// Прямоугольник, а над ним, на своей дорожке, звезда поменьше.
fn star_above_plate() -> (Window, ClipId, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1300.0));
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    let mut created = [ShapeKind::Rectangle, ShapeKind::Star].map(|kind| {
        window.app().create_shape(kind);
        window.settle();
        window.harness.state().state.selection().clips()[0]
    });
    created.reverse();
    let [star, plate] = created;
    (window, star, plate)
}

fn select(window: &mut Window, clip: ClipId) {
    window.app().state.set_selection(&[clip], false);
    window.settle();
}

fn clip(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

fn press(window: &mut Window, label: &str) {
    {
        let mut found = window.harness.get_all_by_label(label);
        found.next_back().unwrap().click();
    }
    window.settle();
}

fn toggle_mask(window: &mut Window) {
    let context = window.harness.ctx.clone();
    let toggle = EditorActionRequest::ToggleMaskBelow;
    window.app().invoke_editor_action(toggle, &context);
    window.settle();
}

/// Цвет готового кадра через полсекунды от начала монтажа.
pub(super) fn color_at(window: &mut Window, place: MaskVector) -> [u8; 3] {
    color_at_moment(window, place, 0.5)
}

/// Цвет готового кадра в точке `place` от его середины, в пикселях проекта.
pub(super) fn color_at_moment(window: &mut Window, place: MaskVector, seconds: f64) -> [u8; 3] {
    let document = window.app().document().clone();
    let plan = PlaybackPlan::snapshot(&document).unwrap();
    // Ролика из учебного проекта на диске нет: остаются только фигуры.
    let sources = plan.sources().iter();
    let offline = sources.map(|source| source.resolved().media()).collect();
    let timeline = build_timeline(
        &plan,
        &offline,
        &Default::default(),
        &Shelves::within("/nonexistent"),
        &Default::default(),
    );
    let size = PixelSize {
        width: 640,
        height: 360,
    };
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = media_engine::time::MediaTime::from_secs_f64(seconds);
    let frame = renderer.render(&timeline, at, size).unwrap();
    assert_eq!(frame.issues, vec![]);
    let project = document.settings().frame_size();
    let share = |offset: f32, side: u32| f64::from(offset) / f64::from(side) + 0.5;
    read_pixels(&frame).at(
        share(place.x, project.width()),
        share(place.y, project.height()),
    )
}

/// Цвет середины кадра и точки рядом с верхним углом плашки: звезда туда не достаёт.
fn middle_and_corner(window: &mut Window) -> [[u8; 3]; 2] {
    let project = window.app().document().settings().frame_size();
    let corner = MaskVector::new(
        project.width() as f32 * -0.06,
        project.height() as f32 * -0.1,
    );
    [MaskVector::ZERO, corner].map(|place| color_at(window, place))
}

const BLACK: [u8; 3] = [0, 0, 0];

/// Два нажатия — и прямоугольник виден только внутри звезды, а сама она спряталась. Отмена
/// возвращает всё.
#[test]
fn a_clip_goes_inside_the_one_above_by_two_clicks() {
    let (mut window, star, plate) = star_above_plate();
    select(&mut window, plate);
    let [_, corner] = middle_and_corner(&mut window);
    assert_ne!(corner, BLACK, "плашка видна целиком");
    press(&mut window, "Add mask");
    press(&mut window, "Another clip");
    let matte = clip(&window, plate).matte().unwrap().clone();
    assert_eq!(matte.pieces, [star]);
    assert_eq!(matte.reading, MatteReading::Shape, "у звезды есть форма");
    let [middle, corner] = middle_and_corner(&mut window);
    assert_ne!(middle, BLACK);
    assert_eq!(corner, BLACK, "за звездой плашки нет");

    press(&mut window, "Invert");
    let [middle, corner] = middle_and_corner(&mut window);
    assert_eq!(middle, BLACK);
    assert_ne!(corner, BLACK);

    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(clip(&window, plate).matte(), None);
}

/// Со стороны маски: команда таймлайна, строка в инспекторе звезды и обратный ход.
#[test]
fn a_shape_masks_the_clip_below_and_lets_it_go() {
    let (mut window, star, plate) = star_above_plate();
    select(&mut window, star);
    toggle_mask(&mut window);
    assert_eq!(clip(&window, plate).matte().unwrap().pieces, [star]);
    assert!(
        window
            .harness
            .query_by_label("Mask for Rectangle")
            .is_some(),
        "звезда объясняет, почему её не видно"
    );
    window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Show this clip")
        .click();
    window.settle();
    assert!(clip(&window, plate).matte().unwrap().shows_source);
    toggle_mask(&mut window);
    assert_eq!(clip(&window, plate).matte(), None);
}

/// Маска короче клипа: дальше клипа не видно, и инспектор говорит почему.
#[test]
fn the_inspector_tells_why_the_clip_is_gone() {
    let (mut window, star, plate) = star_above_plate();
    select(&mut window, star);
    toggle_mask(&mut window);
    select(&mut window, plate);
    let note = "not on screen at this moment";
    assert!(window.harness.query_by_label_contains(note).is_none());
    let end = clip(&window, star).end().as_secs_f64();
    window.seek(end);
    window.settle();
    assert!(window.harness.query_by_label_contains(note).is_some());
    press(&mut window, "Invert");
    assert!(window.harness.query_by_label_contains(note).is_none());
}
