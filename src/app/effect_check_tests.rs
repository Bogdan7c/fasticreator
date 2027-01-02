//! Незнакомый эффект в настоящем окне: до итога пробы в кадре его нет, после — появляется,
//! а отказ виден словами.
use crate::test_support::DirectEdits;
use crate::{
    app::editing_tests::Window,
    effect_trial::{Outcome, Refusal},
    model::{
        creative::{EffectKind, UnknownEffect},
        ids::ClipId,
    },
    session::project::{ProjectFile, SaveEvent},
    test_support::sample_effect,
};
use egui::Vec2;
use egui_kittest::kittest::Queryable as _;
use media_engine::effect_cost::EffectCost;

/// Окно, в котором на выделенный клип положили незнакомый эффект. `outcome` — чем кончится
/// проба; `None` — она пока идёт.
fn window(outcome: Option<Outcome>) -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    window.app().fake_judge.state().outcome = outcome;
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.app().add_effect_to_selection(sample_effect());
    window.settle();
    (window, clip)
}

fn finish(window: &mut Window) {
    window.app().wait_for_effect_trials();
    window.settle();
}

/// Сколько эффектов клипа получил движок.
fn drawn(window: &Window, clip: ClipId) -> usize {
    let playback = window.harness.state().fake_playback();
    let timeline = playback.state().timeline.clone();
    let shown = timeline.visual_clip(clip.value()).unwrap();
    shown.effects.at(shown.range.start).len()
}

fn says(window: &Window, words: &str) -> bool {
    let mut labels = window.harness.query_all_by_label_contains(words);
    labels.next().is_some()
}

/// Цена, при которой кадр 1920×1080 рисуется около 200 мс.
fn heavy() -> EffectCost {
    serde_json::from_str(r#"{"usual":100.0,"worst":100.0}"#).unwrap()
}

#[test]
fn an_unfamiliar_effect_appears_only_after_its_trial() {
    let (mut window, clip) = window(None);
    assert_eq!(drawn(&window, clip), 0);
    assert!(says(&window, "Checking this effect"));

    let passed = Outcome::Passed(EffectCost::BUILT_IN);
    window.app().fake_judge.state().outcome = Some(passed);
    finish(&mut window);
    assert_eq!(drawn(&window, clip), 1);
    assert!(!says(&window, "Checking this effect"));

    // Правки ручек того же эффекта новой пробы не просят.
    let state = window.app().fake_judge.clone();
    let judged = state.state().judged.len();
    window.seek(1.0);
    window.app().add_effect_to_selection(sample_effect());
    window.settle();
    assert_eq!(drawn(&window, clip), 2);
    assert_eq!(state.state().judged.len(), judged);
}

/// Окно свернули сразу после правки: кадров больше нет, а проба началась и дошла до конца. Когда на него посмотрят снова, эффект уже в кадре.
#[test]
fn a_check_goes_on_while_nobody_draws_the_window() {
    let (mut window, clip) = window(None);
    let judge = window.app().fake_judge.clone();
    let known = window.app().engine_ports.ahead().effects.clone();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let wait_for = |what: &str, is_so: &dyn Fn() -> bool| {
        while !is_so() {
            assert!(std::time::Instant::now() < until, "не дождались: {what}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    wait_for("начала", &|| !judge.state().judged.is_empty());
    judge.state().outcome = Some(Outcome::Passed(EffectCost::BUILT_IN));
    let kind = sample_effect();
    let effect = kind.settings().unwrap().effect();
    wait_for("конца", &|| known.permits().cost(effect).is_some());
    window.settle();
    assert_eq!(drawn(&window, clip), 1);
}

#[test]
fn a_heavy_effect_is_drawn_and_warns() {
    let (mut window, clip) = window(Some(Outcome::Passed(heavy())));
    finish(&mut window);
    assert_eq!(drawn(&window, clip), 1);
    assert!(says(&window, "Heavy effect: about"));
}

#[test]
fn a_refused_effect_says_why_and_can_be_checked_again() {
    let (mut window, clip) = window(Some(Outcome::Refused(Refusal::Interrupted)));
    finish(&mut window);
    assert_eq!(drawn(&window, clip), 0);
    assert!(says(&window, "it stopped the graphics card"));
    assert!(says(&window, "Anamorphic flare is not shown"));

    let passed = Outcome::Passed(EffectCost::BUILT_IN);
    window.app().fake_judge.state().outcome = Some(passed);
    window.click("Check again");
    finish(&mut window);
    assert_eq!(drawn(&window, clip), 1);
    assert!(!says(&window, "it stopped the graphics card"));
}

/// Проект с пропавшими эффектами открывается, и о них сказано один раз, сколько бы клипов их ни
/// использовали.
#[test]
fn an_opened_project_names_its_missing_effects_once() {
    let (mut window, clip) = window(None);
    let lost = |name: &str| {
        EffectKind::Unknown(UnknownEffect {
            provider_id: "fasticreator".into(),
            kind_id: name.into(),
            values: Default::default(),
            copy: None,
        })
    };
    let app = window.app();
    let mut document = app.document().clone();
    for name in ["star_glow", "star_glow", "old_film"] {
        document.add_clip_effect(clip, lost(name)).unwrap();
    }
    let parting = app.controller.host().parting_with_all();
    app.apply_save_events(&mut vec![SaveEvent::ProjectOpened {
        file: Box::new(ProjectFile {
            path: "film.fcreator".into(),
            place: crate::project_file::OwnFile::at("film.fcreator".as_ref(), &Default::default())
                .into(),
            copy: None,
            document: document.into(),
            identity: None,
            view: Default::default(),
            written_at: None,
            lost: Vec::new(),
            seen: None,
            marks: Default::default(),
            beside_its_file: crate::session::project::BesideItsFile::Newest,
            untied: Vec::new(),
            physics_left_at: Vec::new(),
        }),
        leaving: parting.into(),
    }]);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(
        notice.contains("2 effects are not installed: old_film, star_glow."),
        "{notice}"
    );
}

/// Тот же код на том же драйвере снова не соберётся: повторять нечего.
#[test]
fn a_broken_effect_shows_its_mistake() {
    let refusal = Refusal::Broken {
        file: "flare/compose.wgsl".into(),
        line: Some(3),
        reason: "no definition for `glow`".into(),
    };
    let (mut window, clip) = window(Some(Outcome::Refused(refusal)));
    finish(&mut window);
    assert_eq!(drawn(&window, clip), 0);
    let text = "This effect is not shown: there is a mistake in flare/compose.wgsl.";
    let at = window.harness.get_by_label(text).rect().center();
    window.harness.hover_at(at);
    window.harness.run_steps(60);
    assert!(says(&window, "line 3: no definition for `glow`"));
    assert!(window.harness.query_by_label("Check again").is_none());
}
