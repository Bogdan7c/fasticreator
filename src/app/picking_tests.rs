//! Щелчок по картинке глазами человека: что выделяется, что можно сразу потащить и что проходит насквозь.
use super::{
    compound_tests::double_click,
    editing_tests::{PRIMARY, Window},
    mask_tests::drag,
};
use crate::{
    editor::{EditorAction, EditorCommand},
    library::LibraryTab,
    model::{
        ids::ClipId,
        project::{TrackKind, TrackState},
        shape::{ShapeEdit, ShapeKind, ShapeKnob},
        text::{TextAlignment, TextEdit},
        time::Time,
    },
};
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
use property::KnobValue;

/// Видео во весь кадр, над ним прямоугольник слева и титр справа от середины.
struct Scene {
    window: Window,
    video: ClipId,
    plate: ClipId,
    title: ClipId,
}

const PLATE: Vec2 = Vec2::new(-500.0, 200.0);
const TITLE: Vec2 = Vec2::new(500.0, -200.0);
const EMPTY: Vec2 = Vec2::new(-700.0, -400.0);
const SHIFT: Modifiers = Modifiers::SHIFT;

impl Scene {
    fn new() -> Self {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1300.0));
        window.app().state.library.select_tab(LibraryTab::Graphics);
        window.settle();
        let video = window.video(0);
        window.app().create_shape(ShapeKind::Rectangle);
        window.settle();
        let plate = selected(&window)[0];
        window.app().state.clear_selection();
        window.app().create_title();
        window.settle();
        let title = selected(&window)[0];
        let mut scene = Self {
            window,
            video,
            plate,
            title,
        };
        for (clip, place) in [(plate, PLATE), (title, TITLE)] {
            scene.put(clip, place);
        }
        scene.window.app().state.clear_selection();
        scene.window.settle();
        scene
    }

    fn apply(&mut self, command: EditorCommand) {
        let app = self.window.app();
        app.apply_actions(vec![EditorAction::Command(command)]);
        self.window.settle();
    }

    fn put(&mut self, clip: ClipId, place: Vec2) {
        let mut style = self
            .window
            .app()
            .document()
            .clip(clip)
            .unwrap()
            .style()
            .clone();
        (style.pos_x, style.pos_y) = (place.x, place.y);
        self.apply(EditorCommand::SetClipStyle { clip, style });
    }

    /// Точка окна там, где в кадре проекта `place` от середины.
    fn on_screen(&self, place: Vec2) -> Pos2 {
        let stage = self.window.harness.get_by_label("Project frame").rect();
        let size = self
            .window
            .harness
            .state()
            .document()
            .settings()
            .frame_size();
        let size = Vec2::new(size.width() as f32, size.height() as f32);
        // Кадр вписан в область просмотра с полями, как его рисует сам плеер.
        let shown = crate::ui::preview::fit_frame(
            stage.size() + Vec2::new(0.0, crate::ui::preview::TRANSPORT_HEIGHT),
            size.x / size.y,
            100.0,
        );
        stage.center() + place * (shown.x / size.x)
    }

    fn click(&mut self, place: Vec2, modifiers: Modifiers) {
        let at = self.on_screen(place);
        self.window.click_at(at, PRIMARY, modifiers);
    }

    fn place(&self, clip: ClipId) -> Vec2 {
        let style = self
            .window
            .harness
            .state()
            .document()
            .clip(clip)
            .unwrap()
            .style();
        Vec2::new(style.pos_x, style.pos_y)
    }

    /// Выделенные картинки, без звука их пар.
    fn picked(&self) -> Vec<ClipId> {
        let document = self.window.harness.state().document();
        let tracks = document.tracks().iter();
        let pictures = tracks.filter(|track| track.kind() != TrackKind::Audio);
        let mut clips: Vec<ClipId> = pictures
            .flat_map(|track| track.clips())
            .map(|clip| clip.id())
            .filter(|clip| selected(&self.window).contains(clip))
            .collect();
        clips.sort();
        clips
    }
}

fn selected(window: &Window) -> Vec<ClipId> {
    window.harness.state().state.selection().clips().to_vec()
}

fn sorted(mut clips: Vec<ClipId>) -> Vec<ClipId> {
    clips.sort();
    clips
}

/// Берётся верхнее из видимого, а мимо всего — фоновое видео вместе со своим звуком.
#[test]
fn a_click_takes_the_topmost_clip() {
    let mut scene = Scene::new();
    scene.click(TITLE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.title]);
    scene.click(PLATE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.plate]);
    scene.click(EMPTY, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.video]);
    assert_eq!(selected(&scene.window).len(), 2, "звук идёт с картинкой");
    // Видео выделено и лежит под рукой, но титр всё равно выше.
    scene.click(TITLE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.title]);
}

#[test]
fn ctrl_and_shift_add_and_take_away() {
    let mut scene = Scene::new();
    scene.click(TITLE, Modifiers::NONE);
    scene.click(PLATE, Modifiers::CTRL | Modifiers::COMMAND);
    assert_eq!(scene.picked(), sorted(vec![scene.title, scene.plate]));
    scene.click(TITLE, SHIFT);
    assert_eq!(scene.picked(), [scene.plate]);
}

/// С Alt щелчок достаёт то, что лежит ниже, и по кругу возвращается к верхнему.
#[test]
fn alt_reaches_below() {
    let mut scene = Scene::new();
    scene.put(scene.title, PLATE);
    scene.click(PLATE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.title]);
    for wanted in [scene.plate, scene.video, scene.title] {
        scene.click(PLATE, Modifiers::ALT);
        assert_eq!(scene.picked(), [wanted]);
    }
}

/// Плашку хватают и тащат одним движением, а съёмка под ней от такого же движения не едет.
#[test]
fn a_small_thing_is_dragged_at_once_and_footage_is_not() {
    let mut scene = Scene::new();
    let from = scene.on_screen(PLATE);
    drag(&mut scene.window, from, Vec2::new(40.0, -30.0));
    assert_eq!(scene.picked(), [scene.plate]);
    let moved = scene.place(scene.plate) - PLATE;
    assert!(moved.x > 30.0 && moved.y < -20.0, "{moved:?}");
    scene.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(scene.place(scene.plate), PLATE);

    scene.window.app().state.clear_selection();
    scene.window.settle();
    let from = scene.on_screen(EMPTY);
    drag(&mut scene.window, from, Vec2::new(60.0, 60.0));
    assert_eq!(scene.place(scene.video), Vec2::ZERO);
    assert!(scene.picked().is_empty(), "протяжка — не щелчок");
}

/// Запертая и спрятанная дорожки пропускают щелчок насквозь, а мимо всего он снимает выделение.
#[test]
fn locked_and_hidden_tracks_let_the_click_through() {
    let mut scene = Scene::new();
    scene.put(scene.title, PLATE);
    let track = |scene: &Scene, clip| {
        let document = scene.window.harness.state().document();
        document.track_of_clip(clip).unwrap().id()
    };
    for (clip, state) in [
        (scene.title, TrackState::Lock(true)),
        (scene.video, TrackState::Lock(true)),
    ] {
        let track = track(&scene, clip);
        scene.apply(EditorCommand::SetTrackState { track, state });
    }
    scene.click(PLATE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.plate]);
    scene.click(EMPTY, Modifiers::NONE);
    assert!(scene.picked().is_empty());
}

/// Сквозь рамку без заливки берут то, что внутри неё, а саму рамку — за линию.
#[test]
fn an_empty_frame_is_taken_by_its_line() {
    let mut scene = Scene::new();
    let edit = |scene: &mut Scene, knob: ShapeKnob, value: KnobValue| {
        let clip = scene.plate;
        let edit = ShapeEdit::Values([(knob.id(), value)].into());
        scene.apply(EditorCommand::EditClipShape { clip, edit });
    };
    edit(&mut scene, ShapeKnob::Outline, KnobValue::Flag(true));
    edit(
        &mut scene,
        ShapeKnob::Fill,
        KnobValue::Choice(property::Id::new("none").unwrap()),
    );
    scene.click(PLATE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.video]);
    let clip = scene.window.app().document().clip(scene.plate).unwrap();
    let half = clip.shape().unwrap().own_area().size.x / 2.0;
    scene.click(PLATE + Vec2::new(-half + 2.0, 0.0), Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.plate]);
}

/// Клип группы отдаёт всю группу, двойной щелчок заходит внутрь, а оттуда соседа берут одним щелчком.
#[test]
fn a_group_comes_first_and_a_double_click_goes_inside() {
    let mut scene = Scene::new();
    let both = [scene.plate, scene.title];
    scene.window.app().state.set_selection(&both, false);
    scene.window.settle();
    scene.window.press(Modifiers::CTRL, Key::G);
    let group = selected(&scene.window)[0];
    scene.window.app().state.clear_selection();
    let at = scene.on_screen(PLATE);
    double_click(&mut scene.window, at);
    assert_eq!(scene.picked(), [scene.plate]);
    scene.click(TITLE, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.title]);
    scene.click(EMPTY, Modifiers::NONE);
    assert_eq!(scene.picked(), [scene.video]);
    scene.click(PLATE, Modifiers::NONE);
    assert_eq!(scene.picked(), [group]);
}

#[test]
fn picking_can_be_switched_off_and_the_choice_is_kept() {
    let mut scene = Scene::new();
    scene.window.click("Preview options");
    scene.window.click("Select clips on the picture");
    scene.window.press(Modifiers::NONE, Key::Escape);
    assert!(!scene.window.app().workspace.settings().picture_picking);
    scene.click(TITLE, Modifiers::NONE);
    assert!(scene.picked().is_empty());
}

/// Left и Right равняют строки между собой, а титр остаётся, где стоял. К краю его ставит Align.
#[test]
fn a_title_keeps_its_place_when_lines_are_aligned() {
    let mut scene = Scene::new();
    let clip = scene.title;
    let edit = TextEdit::Write("A much longer first line\nshort".to_owned());
    scene.apply(EditorCommand::EditClipText { clip, edit });
    let area = |scene: &mut Scene| {
        let document = scene.window.app().document();
        crate::engine::area_on_frame(document, &[clip], Time::ZERO).unwrap()
    };
    let before = area(&mut scene);
    for alignment in [TextAlignment::Left, TextAlignment::Right] {
        let edit = TextEdit::Align(alignment);
        scene.apply(EditorCommand::EditClipText { clip, edit });
        let after = area(&mut scene);
        assert!(
            after.center.minus(before.center).length() < 0.5,
            "{alignment:?}"
        );
        assert_eq!(scene.place(clip), TITLE);
    }
    scene.click(TITLE, Modifiers::NONE);
    scene.window.click("Align left");
    let left = area(&mut scene);
    assert!(
        (left.center.x - left.size.x / 2.0 + 960.0).abs() < 1.0,
        "{left:?}"
    );
}

/// Невыделенную вещь схватили и сразу дёрнули: она идёт ровно за рукой и, вернувшись, стоит точно на
/// прежнем месте. Править было нечего, и в историю ничего не легло.
#[test]
fn a_thing_dragged_away_and_back_stands_where_it_was() {
    let mut scene = Scene::new();
    let before = scene.window.app().document().clone();
    let from = scene.on_screen(PLATE);
    let press = |scene: &mut Scene, pressed| {
        scene.window.harness.event(egui::Event::PointerButton {
            pos: from,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        });
        scene.window.harness.step();
    };
    scene.window.harness.event(egui::Event::PointerMoved(from));
    scene.window.harness.step();
    press(&mut scene, true);
    let mut farthest = 0.0_f32;
    for away in [-60.0, -120.0, -30.0, 0.0] {
        let hand = from + Vec2::new(away, 0.0);
        scene.window.harness.event(egui::Event::PointerMoved(hand));
        scene.window.harness.step();
        farthest = farthest.max((scene.place(scene.plate) - PLATE).length());
    }
    press(&mut scene, false);
    scene.window.settle();
    assert!(farthest > 100.0, "вещь ехала за рукой: {farthest}");
    assert_eq!(scene.picked(), [scene.plate]);
    assert_eq!(*scene.window.app().document(), before);
}

/// К краю кадра прижимается сама фигура, а не угол её повёрнутой рамки. Круг, как его ни крути,
/// остаётся кругом: его край ровно в радиусе от середины.
#[test]
fn a_turned_figure_touches_the_edge_itself() {
    const RADIUS: f32 = 200.0;
    const LINE: f32 = 30.0;
    let mut scene = Scene::new();
    let plate = scene.plate;
    let set = |scene: &mut Scene, knob: ShapeKnob, value: KnobValue| {
        let edit = ShapeEdit::Values([(knob.id(), value)].into());
        scene.apply(EditorCommand::EditClipShape { clip: plate, edit });
    };
    let edit = ShapeEdit::Become(ShapeKind::Ellipse);
    scene.apply(EditorCommand::EditClipShape { clip: plate, edit });
    for knob in ShapeKnob::SIZE {
        set(&mut scene, knob, (2.0 * RADIUS).into());
    }
    let mut style = scene
        .window
        .app()
        .document()
        .clip(plate)
        .unwrap()
        .style()
        .clone();
    style.rotation = 45.0;
    scene.apply(EditorCommand::SetClipStyle { clip: plate, style });
    scene.window.app().state.set_selection(&[plate], false);
    scene.window.settle();

    let near = |now: f32, wanted: f32| assert!((now - wanted).abs() < 0.5, "{now} вместо {wanted}");
    scene.window.click("Align left");
    near(scene.place(plate).x, RADIUS - 960.0);
    scene.window.click("Align bottom");
    near(scene.place(plate).y, 540.0 - RADIUS);
    scene.window.click("Align center");
    near(scene.place(plate).x, 0.0);

    // Обводку снаружи видно, значит, и за край кадра она не уходит.
    set(&mut scene, ShapeKnob::Outline, KnobValue::Flag(true));
    set(&mut scene, ShapeKnob::OutlineWidth, LINE.into());
    let outside = property::Id::new("outside").unwrap();
    set(
        &mut scene,
        ShapeKnob::OutlineSide,
        KnobValue::Choice(outside),
    );
    scene.window.click("Align right");
    near(scene.place(plate).x, 960.0 - RADIUS - LINE);

    // Та же мера и у группы: к краю встаёт то, что в ней нарисовано.
    scene.window.press(Modifiers::CTRL, Key::G);
    let group = selected(&scene.window)[0];
    assert_ne!(group, plate);
    let before = scene.place(group).x;
    scene.window.click("Align left");
    near(
        scene.place(group).x - before,
        -(1920.0 - 2.0 * (RADIUS + LINE)),
    );
}
