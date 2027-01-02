//! Жесты, которых щелчком не повторить: плитку несут на картинку и бросают. Картинка в это время называет, что будет, и делает ровно это.
use super::{
    proof::Before,
    screen::{Control, controls},
};
use crate::{
    app::{
        aim_desk::tests::{ON_FACE, button, carry, finish, stage, wait_for_place},
        editing_tests::Window,
    },
    library::LibraryTab,
    ui::preview::aim_canvas::LANDING,
};
use egui::Modifiers;
use std::collections::BTreeSet;

fn landing(window: &Window) -> Control {
    let shown = controls(window).into_iter();
    let mut landing = shown.filter(|own| own.label == LANDING);
    landing.next().expect("картинка ждёт броска")
}

/// Несёт плитку на лицо, бросает и отвечает, что исполнило окно. Обещанное картинкой сверяет сразу.
fn dropped(window: &mut Window, tile: &str) -> BTreeSet<String> {
    let to = carry(window, tile, ON_FACE, Modifiers::NONE);
    let landing = landing(window);
    let before = Before::of(window);
    button(window, to, false, Modifiers::NONE);
    wait_for_place(window);
    let proof = before.proof(window);
    let declared = landing.deeds.iter().map(String::as_str);
    assert_eq!(proof.undeclared(declared), BTreeSet::new(), "{tile}");
    assert_eq!(proof.refused().next(), None, "{tile}");
    finish(window);
    proof.proven().cloned().collect()
}

#[test]
fn a_tile_dropped_on_a_face_does_what_the_picture_names() {
    let mut window = stage();
    let title = dropped(&mut window, "Title");
    assert!(title.contains("clip.connect"), "{title:?}");
    window.app().state.library.select_tab(LibraryTab::Effects);
    window.settle();
    let effect = dropped(&mut window, "Gaussian blur");
    assert!(effect.contains("effect.add"), "{effect:?}");
    for made in [title, effect] {
        for name in ["tracking.attach", "tracking.object.search"] {
            assert!(made.contains(name), "{name}: {made:?}");
        }
    }
}
