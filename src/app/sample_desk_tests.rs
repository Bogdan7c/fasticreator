//! Сравнение и подгонка в живом окне. Образец меряет видеокарта по настоящему кадру, а план, который подгоняют, служба: её видеокарта подставная.
use super::super::{
    editing_tests::{PATIENCE, Window},
    random_edits_tests::drag,
    scope_desk::tests::{painted, show_pictures, window as window_on_gpu},
};
use super::*;
use crate::{
    app::{Closing, frame_looks::LookPurpose},
    editor::{EditorCommand, color_match::MATCH_NAME},
    engine::FrameLook,
    library::CardKey,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement},
        effects::BuiltInEffect,
    },
    state::{compare::CompareView, effect_choice::ChosenEffect, last_choice::LastChoice},
};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::test_support::gpu;
use property::KnobValue;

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

/// Видеокарта отвечает службе: план, который подгоняют, вот такой.
fn measures(window: &mut Window, painted: [[u8; 3]; 2]) {
    window.app().fake_shots.state().painted = Some(painted);
}

fn finish_work(window: &mut Window) {
    window.wait_until("ответа видеокарты", |window| {
        window.app().state.compare.shown.work == CompareWork::Idle
    });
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
    // Старый кадр тоже нёс картинку клипа, но другого: ответ ждут от службы.
    window.settle();
    assert_eq!(effects(&window, clip), []);
    measures(&mut window, COLD);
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

/// Картинку выбрали вместе с её звуком: подгонка открывает свои ручки, а звук из выбранного не выпадает.
#[test]
fn a_match_keeps_the_sound_chosen_together_with_its_shot() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    let partners = window.app().controller.document().linked_partners(clip);
    let sound = *partners.first().expect("у ролика есть звук");
    window.app().state.set_selection(&[clip, sound], false);
    window.settle();
    window.click("Match color");
    measures(&mut window, COLD);
    finish_work(&mut window);
    let made = effects(&window, clip);
    let state = &window.app().state;
    assert_eq!(state.selection().clips(), [clip, sound]);
    let effect = ChosenEffect::Placed(made[0].id());
    assert_eq!(state.last_choice(), LastChoice::Effect { clip, effect });
}

/// Вторая подгонка считает картинку без первой и встаёт на её место.
#[test]
fn matching_again_replaces_the_earlier_match() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    measures(&mut window, COLD);
    finish_work(&mut window);
    let first = effects(&window, clip).remove(0);
    window.app().fake_shots.state().painted = None;
    window.click("Match color");
    window.wait_until("второй подгонки", |window| {
        window.app().fake_shots.state().asked.len() == 2
    });
    let (_, _, before) = window.app().fake_shots.state().asked[1];
    assert_eq!(
        before,
        Some(first.id()),
        "нужна картинка до прежней подгонки"
    );
    measures(&mut window, WARM);
    finish_work(&mut window);
    let again = effects(&window, clip);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id(), first.id());
    assert_ne!(again[0].kind(), first.kind());
}

/// Клип подогнали, и вторая подгонка уже меряет его. Ответ — коррекция от первой.
fn matching_twice() -> (Window, ClipId, EffectInstance) {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    measures(&mut window, COLD);
    finish_work(&mut window);
    let first = effects(&window, clip).remove(0);
    window.app().fake_shots.state().painted = None;
    window.click("Match color");
    window.wait_until("второй подгонки", |window| {
        window.app().fake_shots.state().asked.len() == 2
    });
    (window, clip, first)
}

/// Первая ручка коррекции, сдвинутая рукой.
fn tuned(before: &EffectInstance) -> EffectKind {
    let settings = before.kind().settings().unwrap();
    let knobs = settings.effect().knobs().iter();
    let mut kinds = knobs.filter_map(|knob| before.kind().with_value(knob.id(), &0.25_f32.into()));
    kinds.find(|kind| kind != before.kind()).unwrap()
}

/// Пока считают новую подгонку, прежнюю поправили, убрали или отменили. Решили это позже, чем попросили: посчитанное не ложится, меряют только один раз, и человеку сказано почему.
/// Отменённое можно вернуть.
#[test]
fn a_match_changed_meanwhile_is_left_as_the_person_made_it() {
    for what in ["tuned", "removed", "undone"] {
        let (mut window, clip, first) = matching_twice();
        let effect = first.id();
        match what {
            "tuned" => window
                .app()
                .apply_command(EditorCommand::SetClipEffectKind {
                    clip,
                    effect,
                    kind: tuned(&first),
                }),
            "removed" => {
                let removes = EditorCommand::RemoveClipEffect { clip, effect };
                window.app().apply_command(removes);
            }
            _ => window.press(Modifiers::CTRL, Key::Z),
        }
        let own = effects(&window, clip);
        assert_ne!(own, [first], "{what}");
        measures(&mut window, WARM);
        finish_work(&mut window);
        assert_eq!(effects(&window, clip), own, "{what}");
        assert_eq!(window.app().fake_shots.state().asked.len(), 2, "{what}");
        let said = window.app().state.last_notice.clone().unwrap_or_default();
        assert!(
            said.contains("changed or removed meanwhile"),
            "{what}: {said}"
        );
        assert_eq!(window.app().controller.can_redo(), what == "undone");
    }
}

/// Пока службу ждали, человек поправил картинку. Подгонки он всё ещё ждёт, и меряют заново.
#[test]
fn an_edit_meanwhile_makes_it_measure_again() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    window.wait_until("подгонки", |window| {
        !window.app().fake_shots.state().asked.is_empty()
    });
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    window
        .app()
        .place_effect(clip, blur, EffectPlacement::First)
        .unwrap();
    measures(&mut window, COLD);
    finish_work(&mut window);
    let made = effects(&window, clip);
    let titles: Vec<_> = made.iter().map(EffectInstance::title).collect();
    assert_eq!(titles.last().copied(), Some(MATCH_NAME));
    assert_eq!(titles.len(), 2);
    assert_eq!(window.app().fake_shots.state().asked.len(), 2);
}

/// Окно свернули, и кадров у него нет, а картинку тем временем поправили. Меряют заново, и коррекция ложится сама.
#[test]
fn a_minimized_window_still_gets_its_match() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    window.wait_until("подгонки", |window| {
        !window.app().fake_shots.state().asked.is_empty()
    });
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let app = window.app();
    app.place_effect(clip, blur, EffectPlacement::First)
        .unwrap();
    measures(&mut window, COLD);
    window.wait_while_minimized("подгонки", |app| {
        let clip = app.controller.stored_document().clip(clip);
        let effects = clip.unwrap().effects().instances();
        effects.iter().any(|own| own.title() == MATCH_NAME)
    });
    finish_work(&mut window);
    assert_eq!(effects(&window, clip).len(), 2);
}

/// Нажали «Match color», свернули окно и закрыли его с панели задач. О несохранённом спрашивают уже про монтаж с коррекцией.
#[test]
fn a_match_ordered_right_before_closing_is_done_first() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.app().controller.holds_works(true);
    window.click("Match color");
    assert_eq!(window.app().close_is_asked(), Closing::Underway);
    measures(&mut window, COLD);
    let app = window.app();
    app.controller.holds_works(false);
    let deadline = std::time::Instant::now() + PATIENCE;
    while app.save.question().is_none() {
        let closing = app.follow_closing();
        assert!(!matches!(closing, Closing::Done | Closing::NotAsked));
        assert!(std::time::Instant::now() < deadline, "так и не спросили");
        std::thread::sleep(app.config.background.poll_interval);
    }
    assert_eq!(app.follow_closing(), Closing::PersonDecides);
    let made = effects(&window, clip);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title(), MATCH_NAME);
}

/// «Match color» нажали и тут же свернули окно: просьба уходит в том же кадре, и коррекция ложится без единого кадра.
#[test]
fn a_match_asked_by_the_last_frame_is_made() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    measures(&mut window, COLD);
    window.click_and_minimize("Match color");
    window.wait_while_minimized("подгонки", |app| {
        let clip = app.controller.stored_document().clip(clip);
        let effects = clip.unwrap().effects().instances();
        effects.iter().any(|own| own.title() == MATCH_NAME)
    });
}

/// То же, что делают и рука, и программа в проверке равенства дорог.
pub(in crate::app) fn matches_to_warm(window: &mut Window) {
    // Образец берут с кадра, а кадры в таком окне даёт только проверка.
    show_pictures(window, painted(WARM), Vec::new());
    window.click("Compare");
    take_sample(window);
    window.click("Match color");
    finish_work(window);
    window.click("Compare");
}

/// Образец уже взят, и сравнивают с ним: внизу кадра стоит кнопка подгонки.
pub(in crate::app) fn sampled() -> Window {
    let (mut window, _) = comparing();
    take_sample(&mut window);
    window
}

/// Образец, каким его измеряет окно.
pub(in crate::app) fn warm_portrait() -> Portrait {
    let tones = ScopePainter::new(gpu()).tones(&painted(WARM)).unwrap();
    Portrait::of(&tones.wait().unwrap()).unwrap()
}

#[test]
fn nothing_to_match_changes_nothing() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    measures(&mut window, [[0; 3]; 2]);
    finish_work(&mut window);
    assert_eq!(effects(&window, clip), []);
    let notice = window.app().state.last_notice.clone();
    let expected = "One of the frames is empty, there is nothing to match.";
    assert_eq!(notice.as_deref(), Some(expected));
}

#[test]
fn a_closed_comparison_drops_unfinished_work_but_keeps_the_sample() {
    let (mut window, clip) = comparing();
    take_sample(&mut window);
    window.click("Match color");
    window.wait_until("подгонки", |window| {
        !window.app().fake_shots.state().asked.is_empty()
    });
    // Закрыли и тут же свернули: подгонку останавливает тот же кадр.
    window.click_and_minimize("Compare");
    measures(&mut window, COLD);
    window.wait_while_minimized("брошенной подгонки", |app| {
        app.controller.unfinished_works().is_empty()
    });
    // Смотрят уже развернув: свой документ окно перечитывает кадром, и дописанная подгонка была бы видна только теперь.
    window.click("Compare");
    assert_eq!(effects(&window, clip), []);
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
        measures(&mut window, COLD);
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
