//! Сравнение и подгонка в живом окне: кадры настоящие, считает их видеокарта.
use super::super::{
    editing_tests::Window,
    random_edits_tests::drag,
    scope_desk::tests::{painted, show_pictures, window as window_on_gpu},
};
use super::*;
use crate::{
    app::frame_looks::LookPurpose,
    engine::FrameLook,
    library::CardKey,
    state::{compare::CompareView, effect_choice::ChosenEffect, last_choice::LastChoice},
};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable as _;
use property::KnobValue;
use std::time::{Duration, Instant};

const WARM: [[u8; 3]; 2] = [[70, 40, 25], [230, 190, 150]];
const COLD: [[u8; 3]; 2] = [[30, 40, 60], [150, 170, 200]];

/// Окно с видео под курсором и нажатой кнопкой Compare.
fn comparing() -> (Window, ClipId) {
    let mut window = window_on_gpu();
    window.harness.set_size(vec2(1600.0, 1000.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.click("Compare");
    (window, clip)
}

/// Проигрыватель отдаёт кадр вместе с картинкой самого клипа.
fn deliver(window: &mut Window, seen: [[u8; 3]; 2], itself: [[u8; 3]; 2]) {
    let views = vec![(LookPurpose::ShotItself, painted(itself))];
    show_pictures(window, painted(seen), views);
}

fn finish_work(window: &mut Window) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while window.app().state.compare.shown.work != CompareWork::Idle {
        assert!(Instant::now() < deadline, "видеокарта не ответила");
        window.harness.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    window.settle();
}

fn take_sample(window: &mut Window) {
    window.click("Use as sample");
    deliver(window, WARM, WARM);
    finish_work(window);
}

fn effects(window: &Window, clip: ClipId) -> Vec<EffectInstance> {
    let document = window.harness.state().controller.document();
    document.clip(clip).unwrap().effects().instances().to_vec()
}

fn look_for(window: &Window, purpose: LookPurpose) -> Option<FrameLook> {
    let looks = window.harness.state().wanted_looks();
    let mut looks = looks.into_iter();
    looks.find(|it| it.purpose == purpose).map(|it| it.look)
}

#[test]
fn the_divider_shows_the_shot_before_its_corrections() {
    let (mut window, clip) = comparing();
    let play = |window: &Window| window.harness.get_by_label("Play / pause").rect();
    let compared = play(&window);
    window.click("Compare");
    assert_eq!(play(&window), compared, "полоса под кадром не сдвигается");
    window.click("Compare");
    assert_eq!(
        look_for(&window, LookPurpose::Compared),
        Some(FrameLook::Bare(vec![clip]))
    );
    let line = |window: &Window| {
        let divider = window.harness.get_by_label("Compare divider");
        divider.rect().center()
    };
    assert_eq!(window.app().state.compare.divider, CompareView::MIDDLE);
    let from = line(&window);
    // Шторка главнее рамки клипа, которая лежит под ней.
    let before = window.app().controller.revision();
    drag(
        &mut window,
        from,
        &[from + vec2(-120.0, 0.0)],
        Modifiers::NONE,
    );
    assert!((from.x - line(&window).x - 120.0).abs() < 2.0);
    assert_eq!(window.app().controller.revision(), before);
    window.click("Compare");
    assert_eq!(look_for(&window, LookPurpose::Compared), None);
    assert!(window.harness.query_by_label("This shot").is_none());
}

#[test]
fn a_shot_is_matched_to_the_sample_in_one_step() {
    let (mut window, clip) = comparing();
    window.click("Use as sample");
    // Слои над клипом в подгонку не входят.
    assert_eq!(
        look_for(&window, LookPurpose::ShotItself),
        Some(FrameLook::WithoutLayers(Vec::new()))
    );
    deliver(&mut window, WARM, WARM);
    finish_work(&mut window);
    assert!(window.app().state.compare.is_against_sample());
    assert_eq!(look_for(&window, LookPurpose::ShotItself), None);
    window.click("Match color");
    // Старый кадр тоже нёс картинку клипа, но другого: ответ ждут от нового.
    window.settle();
    assert_eq!(effects(&window, clip), []);
    deliver(&mut window, COLD, COLD);
    finish_work(&mut window);
    let made = effects(&window, clip);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title(), MATCH_NAME);
    let height = |name: &str, x: f32| {
        let id = property::Id::new(name).unwrap();
        let Some(KnobValue::Curve(curve)) = made[0].kind().settings().unwrap().value(id) else {
            panic!("{name} — кривая");
        };
        curve.value_at(x)
    };
    // Холодный кадр теплеет: красного больше, синего меньше.
    assert!(height("red", 150.0 / 255.0) > 0.8);
    assert!(height("blue", 200.0 / 255.0) < 0.7);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(effects(&window, clip), [], "подгонка — один шаг");
}

/// Вторая подгонка считает картинку без первой и встаёт на её место.
#[test]
fn matching_again_replaces_the_earlier_match() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    deliver(&mut window, COLD, COLD);
    finish_work(&mut window);
    let first = effects(&window, clip).remove(0);
    window.click("Match color");
    let look = look_for(&window, LookPurpose::ShotItself);
    let Some(FrameLook::ToolInput(input)) = look else {
        panic!("нужна картинка до прежней подгонки: {look:?}");
    };
    assert_eq!(input.effect, Some(first.id()));
    deliver(&mut window, WARM, WARM);
    finish_work(&mut window);
    let again = effects(&window, clip);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id(), first.id());
    assert_ne!(again[0].kind(), first.kind());
}

#[test]
fn nothing_to_match_changes_nothing() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    deliver(&mut window, COLD, [[0; 3]; 2]);
    finish_work(&mut window);
    assert_eq!(effects(&window, clip), []);
    let notice = window.app().state.last_notice.clone();
    assert_eq!(notice.as_deref(), Some(NOTHING_TO_MATCH));
}

#[test]
fn a_closed_comparison_drops_unfinished_work_but_keeps_the_sample() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    window.click("Compare");
    deliver(&mut window, COLD, COLD);
    window.settle();
    assert_eq!(effects(&window, clip), []);
    window.click("Compare");
    assert!(window.app().state.compare.is_against_sample());
}

/// Пока видеокарта считала подгонку, выбрали карточку. Коррекция легла, а Delete по-прежнему о карточке.
#[test]
fn a_late_match_does_not_take_the_choice_away() {
    for chooses in [false, true] {
        let (mut window, clip) = comparing();
        take_sample(&mut window);
        window.click("Match color");
        let source = window.app().document().media_sources()[0].id();
        let card = CardKey::Source(source);
        if chooses {
            window.app().state.choose_card(card);
        }
        deliver(&mut window, COLD, COLD);
        finish_work(&mut window);
        let made = effects(&window, clip);
        assert_eq!(made.len(), 1);
        let effect = ChosenEffect::Placed(made[0].id());
        let expected = if chooses {
            LastChoice::Card(card)
        } else {
            LastChoice::Effect { clip, effect }
        };
        assert_eq!(window.app().state.last_choice(), expected);
    }
}
