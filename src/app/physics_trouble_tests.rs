//! Сорвавшаяся физика глазами человека: строка внизу окна. Срывается она по-настоящему, посреди расчёта.
use super::*;
use crate::{
    app::{DocumentOrigin, editing_tests::Window},
    editor::{CompoundEdit, PhysicsEdit},
    engine::solids::on_purpose,
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        physics::{Physics, PhysicsKnob, PhysicsRole},
        project::TrackKind,
    },
};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    test_support::{clip, timeline},
    time::MediaRange,
    timeline::{Reckoning, VisualContent, VisualStyle},
};
use property::KnobValue;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

/// Окно, где буква падает со второй до шестой секунды и своим именем срывает расчёт.
fn window_with(name: &str) -> Window {
    let solids = SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap();
    window_counted_by(solids, name)
}

fn window_counted_by(solids: SolidsWorks, name: &str) -> Window {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(seconds(2.0), seconds(6.0)).unwrap();
    let letter = ClipSpec::text(name, "o", range);
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    project.add_clip(track, letter).unwrap();
    let mut window = Window::new();
    let app = window.app();
    app.playback.solids = Some(solids);
    app.replace_document(project, DocumentOrigin::New);
    window
}

/// Другая упругость — другой расчёт с первого шага.
fn bouncier(clip: ClipId) -> EditorCommand {
    let values = [(PhysicsKnob::Bounce.id(), KnobValue::Number(0.9))];
    let edit = PhysicsEdit::Values(values.into());
    EditorCommand::EditPhysics { clip, edit }
}

fn notice(window: &mut Window) -> Option<String> {
    window.app().state.last_notice.clone()
}

/// Ждёт, пока скажут о сбое, и убирает сказанное.
fn hear_of_it(window: &mut Window, what: &str) {
    window.wait_until(what, |window| notice(window).is_some());
    let told = notice(window).unwrap();
    assert!(
        told.starts_with("The physics could not be calculated"),
        "{told}"
    );
    // Строка есть в самом окне, а не только в памяти.
    assert!(window.harness.query_by_label(&told).is_some());
    window.app().state.last_notice = None;
}

/// Монтаж с новой правкой уже в проигрывателе, и расчёт его кончился: дальше ждать нечего.
fn wait_for_the_end(window: &mut Window) {
    window.settle();
    window.wait_until("конец расчёта", |window| {
        let app = window.app();
        app.playback.physics_breaks().next().is_some()
    });
    window.settle();
}

#[test]
fn a_person_hears_once_why_the_objects_stand_still() {
    let mut window = window_with(&on_purpose::named(20));
    hear_of_it(&mut window, "сбой");
    for _ in 0..5 {
        window.settle();
    }
    assert_eq!(notice(&mut window), None, "об одном сбое сказали дважды");

    // Правки, которых физика не касается: монтаж другой, а сбой прежний, хотя прозрачную букву и посчитали заново.
    let marker = EditorCommand::AddMarker { at: seconds(1.0) };
    window.app().controller.apply(marker).unwrap();
    let letter = window.clips(TrackKind::Text)[0].id();
    let opacity = EditorCommand::EditClipStyle {
        clip: letter,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, 40.0)],
    };
    window.app().controller.apply(opacity).unwrap();
    wait_for_the_end(&mut window);
    assert_eq!(notice(&mut window), None, "сбой прежний, а сказали снова");

    // Другой расчёт сорвался сам — это другой сбой.
    window.app().controller.apply(bouncier(letter)).unwrap();
    hear_of_it(&mut window, "второй сбой");
}

/// В составном клипе предметы свои, и стоят они там так же.
#[test]
fn a_fall_inside_a_compound_clip_is_told_too() {
    let mut window = window_with(&on_purpose::named(20));
    hear_of_it(&mut window, "сбой");
    let letter = window.clips(TrackKind::Text)[0].id();
    let fold = EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![letter],
        links: LinkPolicy::PreserveLinks,
        center: None,
    });
    window.app().controller.apply(fold).unwrap();
    hear_of_it(&mut window, "сбой внутри");
}

fn button(window: &mut Window, pressed: bool) {
    let pos = egui::pos2(600.0, 775.0);
    window
        .harness
        .input_mut()
        .events
        .push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    window.settle();
}

/// Под рукой миры сменяются без конца: говорят о том, который остался.
#[test]
fn a_hand_on_the_knob_is_not_disturbed() {
    let mut window = window_with(&on_purpose::named(20));
    hear_of_it(&mut window, "сбой");
    let letter = window.clips(TrackKind::Text)[0].id();
    // Нажатая кнопка мыши: без неё окно решит, что руку убрали. Внизу окна под ней ничего нет.
    button(&mut window, true);
    let turn = EditorAction::Preview(bouncier(letter));
    window
        .app()
        .apply_actions(vec![EditorAction::BeginGesture, turn]);
    wait_for_the_end(&mut window);
    assert!(window.app().controller.gesture_active());
    assert_eq!(notice(&mut window), None);
    button(&mut window, false);
    hear_of_it(&mut window, "сбой после жеста");
}

/// Физика, которая посчиталась, молчит.
#[test]
fn a_fall_that_was_counted_says_nothing() {
    let mut window = window_with("Гость");
    window.wait_until("расчёт", |window| {
        let bodies = window.app().playback.loaded.as_ref().unwrap().plan.bodies();
        let readiness = bodies.and_then(|bodies| bodies.readiness());
        readiness.is_some_and(|own| own.ready >= own.end)
    });
    assert_eq!(notice(&mut window), None);
}

/// Беду убрали правкой, и строка о ней уходит вместе с ней. Чужих слов она с собой не уносит.
#[test]
fn the_line_leaves_with_the_trouble() {
    for has_other_news in [false, true] {
        let mut window = window_with(&on_purpose::named(20));
        window.wait_until("сбой", |window| notice(window).is_some());
        let letter = window.clips(TrackKind::Text)[0].id();
        if has_other_news {
            window.app().state.notify("Exported Отпуск.mp4");
        }
        let calm = EditorCommand::EditPhysics {
            clip: letter,
            edit: PhysicsEdit::Remove,
        };
        window.app().controller.apply(calm).unwrap();
        for _ in 0..3 {
            window.settle();
        }
        let left = notice(&mut window);
        assert_eq!(
            left.as_deref(),
            has_other_news.then_some("Exported Отпуск.mp4")
        );
    }
}

/// Расчёт ещё идёт: окно называет его среди того, чего ждут. Досчитали — не называет. Поток расчёта стоит у замка, пока его держит проверка.
#[test]
fn a_fall_that_is_still_counted_is_awaited() {
    let gate = Arc::new(Mutex::new(()));
    let locked = gate.lock().unwrap();
    let passes = gate.clone();
    let wake = Arc::new(move || drop(passes.lock()));
    let solids = SolidsWorks::new(gpu(), wake).unwrap();
    let mut window = window_counted_by(solids, "Гость");
    // Освобождают в обратном порядке: упади проверка, замок откроется раньше, чем окно станет ждать свой поток.
    let closed = locked;
    // Монтаж собран, а за расчётом окно не стоит.
    window.settle();
    window.app().playback.position = MediaTime::from_secs_f64(5.0);
    let awaits = |window: &mut Window| {
        let awaits = window.app().playback.awaits();
        awaits.contains(&WindowAwaits::Physics)
    };
    assert!(awaits(&mut window));
    drop(closed);
    window.wait_until("расчёт", |window| !awaits(window));
}

/// Расчёт, который помнит, сколько раз его спросили. У каждого клипа он свой, а счёт общий.
#[derive(Debug)]
struct Asked(Arc<AtomicUsize>);

impl Reckoning for Asked {
    fn is_done_until(&self, _: MediaTime) -> bool {
        self.0.fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// Пока подключена чужая программа, окно дважды за кадр говорит, ждёт ли оно физику. Стоит это одинаково и в начале длинного проекта, и в
/// конце: смотрят на тех, кто в кадре, а не на всех, кто был до него.
#[test]
fn asking_about_physics_costs_the_same_at_the_end_of_a_long_project() {
    const CROWD: u32 = 2_000;
    let asked = Arc::new(AtomicUsize::new(0));
    let falls = (0..CROWD).map(|number| {
        let mut clip = clip(
            number.into(),
            VisualContent::Missing,
            VisualStyle::default(),
        );
        let start = f64::from(number);
        clip.range = MediaRange::new(
            MediaTime::from_secs_f64(start),
            MediaTime::from_secs_f64(start + 1.0),
        );
        clip.reckoning = Some(Arc::new(Asked(asked.clone())));
        clip
    });
    let mut montage = timeline(vec![falls.collect()]);
    montage.duration = MediaTime::from_secs_f64(f64::from(CROWD));
    let mut window = window_with("Гость");
    window.settle();
    let playback = &mut window.app().playback;
    playback.replace_montage(montage);
    let mut cost_at = |second: f64| {
        playback.position = MediaTime::from_secs_f64(second);
        asked.store(0, Ordering::Relaxed);
        playback.awaits();
        asked.load(Ordering::Relaxed)
    };
    let costs = [0.5, 1_000.5, 1_999.5].map(&mut cost_at);
    assert_eq!(costs, [1, 1, 1]);
}
