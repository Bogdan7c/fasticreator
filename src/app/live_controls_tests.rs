//! Органы управления в окне живые: нажатие доходит до редактора, а не только рисуется.

use super::editing_tests::{PRIMARY, Window};
use super::random_edits_tests::drag;
use crate::model::project::TrackKind;
use crate::model::time::TimeSpan;
use egui::{Modifiers, Pos2, Rect, Vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

fn zoom_slider(window: &Window) -> Rect {
    window
        .harness
        .get_by_role_and_label(egui::accesskit::Role::Slider, "Timeline zoom")
        .rect()
}

/// Точек экрана на секунду: по ширине клипа, который человек видит на дорожке.
fn shown_scale(window: &mut Window) -> f32 {
    let app = window.app();
    let project = TimeSpan::of_project(app.document().content_duration());
    let width = app.state.timeline.body_width();
    app.state.timeline.view(project, width).pixels_per_second()
}

/// Бегунок нарисован там, где его отпустили: значение доходит до таймлайна и возвращается обратно.
#[test]
fn clicking_the_zoom_slider_changes_the_scale() {
    let mut window = Window::new();
    let track = zoom_slider(&window);
    let at = |part: f32| Pos2::new(track.left() + track.width() * part, track.center().y);

    // Вписанный проект стоит у середины шкалы: приблизить и отдалить одинаково удобно.
    window.click_at(at(0.95), PRIMARY, Modifiers::NONE);
    let near = shown_scale(&mut window);
    assert!(!window.app().state.timeline.is_fitted());
    window.click_at(at(0.1), PRIMARY, Modifiers::NONE);
    let far = shown_scale(&mut window);
    assert!(near > far * 5.0, "ближе {near}, дальше {far}");
}

/// Масштаб меняется вслед за рукой на каждом шаге, а не после отпускания.
#[test]
fn dragging_the_zoom_slider_scales_live() {
    let mut window = Window::new();
    let track = zoom_slider(&window);
    let from = Pos2::new(track.left() + track.width() * 0.3, track.center().y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(egui::Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    let mut scales = Vec::new();
    for step in 1..=4 {
        let at = from + Vec2::new(12.0 * step as f32, 0.0);
        window.harness.event(egui::Event::PointerMoved(at));
        window.harness.step();
        scales.push(shown_scale(&mut window));
    }
    window
        .harness
        .event(button(from + Vec2::new(48.0, 0.0), false));
    window.settle();
    assert!(
        scales.windows(2).all(|pair| pair[1] > pair[0] * 1.2),
        "{scales:?}"
    );
    assert_eq!(shown_scale(&mut window), scales[3], "отпускание не сбивает");
}

/// Имена и рамки всех ползунков на экране.
fn sliders(window: &Window) -> Vec<(String, Rect)> {
    window
        .harness
        .get_all_by_role(egui::accesskit::Role::Slider)
        .map(|node| {
            let name = node.accesskit_node().label().unwrap_or_default();
            (name, node.rect())
        })
        .collect()
}

/// Ползунок, который двигается сам по себе, снаружи неотличим от рабочего. Поэтому щёлкаем по
/// каждому и ждём перемены в проекте или в масштабе таймлайна.
#[test]
fn every_slider_changes_something() {
    let open: [fn(&mut Window); 3] = [
        |window| {
            let clip = window.video(0);
            window.app().state.select_clip(clip);
        },
        |window| {
            let clip = window.clips(TrackKind::Audio)[0].id();
            window.app().state.select_clip(clip);
        },
        |window| {
            let clip = window.video(0);
            window.app().state.select_clip(clip);
            window.settle();
            window.click("Add mask");
            window.click("Rectangle");
        },
    ];
    let stage = |select: fn(&mut Window)| {
        let mut window = Window::new();
        // Высокое окно показывает инспектор целиком, без прокрутки.
        window.harness.set_size(Vec2::new(1360.0, 2600.0));
        select(&mut window);
        window.settle();
        window
    };
    let mut checked = 0;
    for select in open {
        for (name, track) in sliders(&stage(select)) {
            let mut window = stage(select);
            let before = (window.app().document().clone(), shown_scale(&mut window));
            // Ни одно значение по умолчанию не стоит на 70 % шкалы.
            let at = Pos2::new(track.left() + track.width() * 0.7, track.center().y);
            window.click_at(at, PRIMARY, Modifiers::NONE);
            let mut after = (window.app().document().clone(), shown_scale(&mut window));
            // Ползунок громкости от случайного щелчка не прыгает: его тянут.
            if before == after {
                drag(&mut window, track.center(), &[at], Modifiers::NONE);
                after = (window.app().document().clone(), shown_scale(&mut window));
            }
            assert!(before != after, "ползунок «{name}» ничего не меняет");
            checked += 1;
        }
    }
    assert!(checked > 12, "ползунков на экране: {checked}");
}
