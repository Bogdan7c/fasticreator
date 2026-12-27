//! Группы, графика и плашка по тексту глазами человека: клавиши, инспектор, мышь в кадре и стрелка
//! на таймлайне.
use super::editing_tests::Window;
use super::mask_tests::drag;
use super::matte_tests::color_at;
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::shape_area;
use crate::library::LibraryTab;
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    project::{Clip, Material, SequenceId, Track, TrackKind},
    shape::{ShapeEdit, ShapeKind, ShapeKnob},
    text::TextEdit,
    time::Time,
};
use crate::project_file::{decode, encode};
use crate::ui::timeline::rows_shown;
use egui::{Key, Modifiers, Rect, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use property::KnobValue;

/// Плашка, а на дорожке над ней титр. Окно большое: тогда видны все разделы.
fn lower_third() -> (Window, ClipId, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1300.0));
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    window.app().create_shape(ShapeKind::Rectangle);
    window.settle();
    let plate = selected(&window)[0];
    window.app().create_title();
    window.settle();
    let title = selected(&window)[0];
    assert_ne!(plate, title);
    (window, plate, title)
}

fn selected(window: &Window) -> Vec<ClipId> {
    window.harness.state().state.selection().clips().to_vec()
}

fn select(window: &mut Window, clips: &[ClipId]) {
    window.app().state.set_selection(clips, false);
    window.settle();
}

fn clip(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

/// Где середина клипа видна на экране.
fn middle(window: &Window, id: ClipId) -> MaskVector {
    let clip = clip(window, id);
    let sights = window
        .harness
        .state()
        .document()
        .sights_of(id, window.harness.state().controller.knowledge());
    clip.shown_style_at(clip.start(), &sights).middle()
}

fn labelled(window: &Window, label: &str) -> Rect {
    window.harness.get_by_label(label).rect()
}

fn width_of(window: &Window, plate: ClipId) -> f32 {
    let clip = clip(window, plate);
    let sights = window
        .harness
        .state()
        .document()
        .sights_of(plate, window.harness.state().controller.knowledge());
    shape_area(clip, clip.start(), &sights).unwrap().size.x
}

/// Открывает в инспекторе список, где сейчас стоит `shown`, и выбирает `wanted`.
fn choose(window: &mut Window, shown: &str, wanted: &str) {
    {
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        let list = lists.find(|node| node.accesskit_node().value().as_deref() == Some(shown));
        list.unwrap_or_else(|| panic!("нет списка «{shown}»"))
            .click();
    }
    window.settle();
    {
        // Меню открыто поверх всего, поэтому в дереве окна оно последнее.
        let rows = window.harness.get_all_by_label(wanted);
        rows.last().unwrap().click();
    }
    window.settle();
}

/// Ctrl+G собирает выделенное, группу тянут в кадре, и всё внутри едет вместе. Одна отмена — и как было.
#[test]
fn a_group_is_dragged_as_one() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate, title]);
    window.press(Modifiers::CTRL, Key::G);
    let group = selected(&window)[0];
    assert!(clip(&window, group).is_group());
    let before = [plate, title].map(|id| middle(&window, id));

    let stage = labelled(&window, "Project frame");
    // Чуть в стороне от точки вращения: она стоит в середине.
    drag(
        &mut window,
        stage.center() + Vec2::new(24.0, 8.0),
        Vec2::new(60.0, 30.0),
    );
    window.settle();
    let after = [plate, title].map(|id| middle(&window, id));
    let moved = after[0].minus(before[0]);
    assert!(moved.length() > 30.0, "{moved:?}");
    assert!(after[1].minus(before[1]).minus(moved).length() < 0.1);
    assert_eq!(
        clip(&window, title).style().middle(),
        before[1],
        "свои ручки прежние"
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!([plate, title].map(|id| middle(&window, id)), before);

    select(&mut window, &[group]);
    window.press(Modifiers::CTRL | Modifiers::SHIFT, Key::G);
    assert!(window.app().document().clip(group).is_none());
    assert_eq!(selected(&window).len(), 2);
}

/// Стрелка на группе прячет дорожки того, что внутри, и возвращает их.
#[test]
fn the_arrow_hides_the_tracks_inside() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate, title]);
    window.press(Modifiers::CTRL, Key::G);
    let rows = |window: &Window| rows_shown(window.harness.state().document());
    let all = rows(&window);
    window.click("Fold group");
    assert_eq!(rows(&window), all - 2);
    window.click("Unfold group");
    assert_eq!(rows(&window), all);
}

/// В инспекторе плашке велят облегать титр. Дальше она растёт за текстом, а край ведёт отступ.
#[test]
fn a_plate_told_to_fit_grows_with_the_text() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate]);
    choose(&mut window, "Set by hand", "Fits Title");
    let fitted = width_of(&window, plate);
    assert_eq!(clip(&window, title).belonging().unwrap().pieces, [plate]);
    // Ширины и высоты у такой плашки нет, вместо них отступ.
    assert!(window.harness.query_by_label("Padding").is_some());
    assert!(window.harness.query_by_label("Width").is_none());

    let write = TextEdit::Write("A much longer title".to_owned());
    window
        .app()
        .apply_command(crate::editor::EditorCommand::EditClipText {
            clip: title,
            edit: write,
        });
    window.settle();
    let longer = width_of(&window, plate);
    assert!(longer > fitted * 1.8, "{longer} против {fitted}");

    let usual = clip(&window, plate).padding_at(Time::ZERO).x;
    let right = labelled(&window, "Shape: right").center();
    drag(&mut window, right, Vec2::new(30.0, 0.0));
    window.settle();
    let padding = clip(&window, plate).shape().unwrap();
    let padding = padding.constant(ShapeKnob::Padding.id()).unwrap().clone();
    let &[across, _] = padding.vector().unwrap() else {
        panic!("{padding:?}");
    };
    assert!(across > usual + 14.0, "{across}");
    let grown = width_of(&window, plate);
    assert!(
        (grown - longer - 2.0 * (across - usual)).abs() < 2.0,
        "{grown} и {longer}"
    );
}

/// Кнопка складывает выделенное в графику: рамка у неё по деталям, а новая фигура ложится внутрь.
#[test]
fn a_graphic_is_made_by_one_button_and_takes_new_shapes() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate, title]);
    window.click("Make graphic");
    let graphic = selected(&window)[0];
    let compound = clip(&window, graphic).compound().unwrap();
    let document = &window.app().controller.known();
    assert_eq!(document.compound(compound).unwrap().name(), "Graphic 1");
    let at = document.clip(graphic).unwrap().start();
    let area = crate::engine::untouched_area(
        document,
        document.clip(graphic).unwrap(),
        at,
        document.knowledge(),
    );
    let area = area.unwrap();
    assert!(area.size.x < 900.0, "{area:?}");
    let pivot = document.clip(graphic).unwrap().style().pivot;
    assert!(pivot.minus(area.center).length() < 0.1, "{pivot:?}");

    window.app().create_shape(ShapeKind::Star);
    window.settle();
    let document = window.app().document();
    assert_eq!(document.open_sequence(), SequenceId::Compound(compound));
    let inside = window.clips(TrackKind::Text);
    assert_eq!(inside.len(), 3);
    let star = clip(&window, selected(&window)[0]);
    assert_eq!(star.shape().unwrap().kind(), ShapeKind::Star);
}

/// Графика встаёт туда, где лежали её детали: над плашкой, а не под неё. Съёмка потом кладётся внутрь, и
/// проект с такой графикой открывается из файла.
#[test]
fn folding_shapes_does_not_change_the_picture() {
    let (mut window, plate, title) = lower_third();
    window.app().create_shape(ShapeKind::Ellipse);
    window.settle();
    let circle = selected(&window)[0];
    let white = KnobValue::Color([1.0; 4]);
    window
        .app()
        .apply_actions(vec![EditorAction::Command(EditorCommand::EditClipShape {
            clip: circle,
            edit: ShapeEdit::Values([(ShapeKnob::FillColor.id(), white)].into()),
        })]);
    let middle = MaskVector::new(0.0, 0.0);
    let before = color_at(&mut window, middle);
    assert!(before.iter().all(|part| *part > 250), "{before:?}");

    select(&mut window, &[title, circle]);
    window.click("Make graphic");
    let graphic = selected(&window)[0];
    assert_eq!(color_at(&mut window, middle), before);
    let kinds: Vec<_> = window
        .app()
        .document()
        .tracks()
        .iter()
        .map(Track::kind)
        .collect();
    let row = |window: &Window, id: ClipId| {
        let tracks = window.harness.state().document().tracks();
        tracks
            .iter()
            .position(|track| track.clip(id).is_some())
            .unwrap()
    };
    assert_eq!(kinds[row(&window, graphic)], TrackKind::Text);
    assert!(row(&window, graphic) < row(&window, plate));

    // Внутрь графики кладут съёмку: она перестаёт быть графикой, но с места не сходит.
    let document = window.app().document();
    let footage = document
        .media_sources()
        .iter()
        .find(|source| source.streams().video);
    let footage = footage.unwrap().id();
    let compound = document.clip(graphic).unwrap().compound().unwrap();
    window.app().open_compound_clip(graphic);
    window.settle();
    let document = window.app().document();
    let spec = document.whole_clip(Material::Media(footage), Time::ZERO);
    let spec = spec.unwrap();
    let place = EditorCommand::ConnectClip { spec };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(place)]);
    window.app().close_compound();
    window.settle();
    let project = window.app().document().clone();
    assert!(!project.is_graphic(compound));
    assert!(project.tracks()[row(&window, graphic)].kind() == TrackKind::Text);
    let again = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(again.tracks(), project.tracks());
}

/// Родителя выбирают из списка, и там нет тех, кто сам принадлежит этому клипу.
#[test]
fn a_parent_is_chosen_in_the_inspector() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[title]);
    let before = middle(&window, title);
    choose(&mut window, "Nothing", "Rectangle");
    assert_eq!(clip(&window, title).belonging().unwrap().pieces, [plate]);
    assert_eq!(middle(&window, title), before);
    select(&mut window, &[plate]);
    assert!(window.harness.query_by_label("Belongs to").is_none());
}

/// Внутри графики новая фигура кончается вместе с ней и длиннее её не делает.
#[test]
fn a_new_shape_inside_a_graphic_does_not_make_it_longer() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate, title]);
    window.click("Make graphic");
    let graphic = selected(&window)[0];
    let end = clip(&window, graphic).end();
    window.seek(1.0);
    window.app().create_shape(ShapeKind::Ellipse);
    window.settle();
    let ellipse = clip(&window, selected(&window)[0]);
    assert_eq!(ellipse.start(), super::editing_tests::seconds(1.0));
    window.app().open_sequence(SequenceId::Root);
    window.settle();
    assert_eq!(clip(&window, graphic).end(), end);
}

/// У группы нет картинки: ни цвета, ни переходов, ни размытия ей не предлагают. Строка её стоит над
/// всем, что внутри, даже если выбрали одну плашку.
#[test]
fn a_group_offers_only_what_works() {
    let (mut window, plate, title) = lower_third();
    select(&mut window, &[plate]);
    choose(&mut window, "Set by hand", "Fits Title");
    window.press(Modifiers::CTRL, Key::G);
    let group = selected(&window)[0];
    let document = window.app().document();
    let row = |clip: ClipId| {
        let mut tracks = document.tracks().iter();
        tracks.position(|track| track.clip(clip).is_some()).unwrap()
    };
    assert!(row(group) < row(title) && row(title) < row(plate));
    let has = |window: &Window, label: &str| {
        let mut found = window.harness.query_all_by_label(label);
        found.next().is_some()
    };
    assert!(has(&window, "Opacity") && !has(&window, "Blend mode"));
    window.click("Add animation");
    assert!(has(&window, "Animate: Slide"));
    assert!(!has(&window, "Animate: Blur") && !has(&window, "Transition: Wipe"));
}
