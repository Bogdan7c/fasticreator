//! Верёвка глазами человека: её концы цепляют за предметы рукой.
use super::*;
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    model::physics::{LinkKind, Physics, PhysicsRole},
};

/// Конец верёвки ведут рукой на предмет: верёвка за него держится. Отмена одна.
#[test]
fn the_end_led_over_a_thing_holds_on_to_it() {
    let mut window = open();
    let thing = draw(
        &mut window,
        ShapeKind::Rectangle,
        (200.0, -60.0),
        (420.0, 160.0),
    );
    let clip = draw(&mut window, ShapeKind::Line, (-400.0, 200.0), (0.0, -100.0));
    let rope = Physics::new(PhysicsRole::Link(LinkKind::Rope));
    let edit = PhysicsEdit::Add(Box::new(rope));
    window
        .app()
        .apply_command(EditorCommand::EditPhysics { clip, edit });
    window.settle();
    let held = |window: &Window| {
        let physics = shape(window, clip).physics().unwrap();
        physics.grips()[LineEnd::Finish as usize]
            .as_ref()
            .map(|grip| grip.pieces.clone())
    };
    assert_eq!(held(&window), None);

    let from = center(&window, "Line end");
    let by = Vec2::new(310.0, 150.0) * points(&window);
    drag(&mut window, from, by);
    window.settle();
    assert_eq!(held(&window), Some(vec![thing]));
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(held(&window), None, "отмена одна");
}
