//! Чужая программа и человек за окном меняют настройки рядом: панели, страница прав и закрытие, которое не состоялось.
use super::*;
use crate::{
    session::door::SettingsAccess,
    spoken::gaps::GapRules,
    state::recording::RecordRequest,
    ui::{left_library::GapsAction, settings::SettingsAction},
    workspace::{NoiseSettings, RecordingSettings},
};
use property::Id;

/// Панель отдаёт раздел целиком, каким он стал у неё на глазах, а соседнее поле за это время сменила чужая программа. Меняется
/// только то, что тронул человек.
#[test]
fn the_window_changes_one_setting_and_not_the_whole_section() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    let shown = bench.now();
    let foreign = json!({
        "recording.smoothing_seconds": 0.3,
        "noise.frames": 2,
        "gaps.leave_ms": 900,
        "library.favorite_effects": ["glow"],
        "object_masks.snapping": 7.0,
    });
    set(&helper, foreign).unwrap();
    // Окно успело взять чужую перемену, а просьбы его панелей ещё о прежнем.
    let context = bench.window.harness.ctx.clone();
    let app = bench.window.app();
    app.follow_settings();
    let recording = RecordingSettings {
        stays_armed: !shown.recording.stays_armed,
        ..shown.recording
    };
    let recording = Touched::between(shown.recording, recording).unwrap();
    app.follow_record_request(RecordRequest::Settings(recording));
    let noise = NoiseSettings {
        strength: 40,
        ..shown.noise
    };
    let noise = Touched::between(shown.noise, noise).unwrap();
    app.apply_setting(SettingsAction::SetNoise(noise), &context);
    let rules = shown.gaps.rules();
    let hums = GapRules {
        cuts_hums: !rules.cuts_hums,
        ..rules
    };
    let hums = Touched::between(rules, hums).unwrap();
    app.apply_gaps_action(GapsAction::SetRules(hums));
    app.toggle_favorite_effect(Id::new("blur").unwrap());

    let now = bench.now();
    assert_ne!(now.recording.stays_armed, shown.recording.stays_armed);
    assert_eq!(now.recording.smoothing_seconds, 0.3);
    assert_eq!((now.noise.strength, now.noise.frames), (40, 2));
    assert_eq!(now.gaps.leave_ms, 900);
    assert_ne!(now.gaps.rules().cuts_hums, rules.cuts_hums);
    assert_eq!(now.favorite_effects, ["glow", "blur"]);
    assert_eq!(now.object_masks.snapping, 7.0);
}

/// Право на настройки человек даёт и забирает в окне, без терминала. «Менять» включает и «видеть», а без «видеть» нет и «менять».
#[test]
fn the_person_opens_the_settings_to_a_program_on_the_page() {
    const SEE: &str = "See the editor settings";
    const CHANGE: &str = "Change the editor settings";
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with([]);
    let app = bench.window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    bench.window.settle();
    bench.window.click("Change…");
    let lets = |client: &Client| {
        let sees = get(client, &["noise.strength"]).is_ok();
        let strength = json!({ "noise.strength": 50 });
        (sees, set(client, strength).is_ok())
    };
    assert_eq!(lets(&helper), (false, false), "сперва закрыто");
    let steps = [
        (SEE, (true, false)),
        (CHANGE, (true, true)),
        (SEE, (false, false)),
        (CHANGE, (true, true)),
        (CHANGE, (true, false)),
    ];
    for (label, expected) in steps {
        let words = bench.window.harness.get_all_by_label(label).next();
        words.unwrap().scroll_to_me();
        bench.window.settle();
        bench.window.click_control(label);
        bench.window.settle();
        assert_eq!(lets(&helper), expected, "{label}");
    }
    // Ступень при этом прежняя: «своими» такие права больше не зовут.
    let known = &bench.window.app().door_view().connectors[0];
    let access = known.access.as_ref().unwrap();
    assert_eq!(
        (access.level, access.settings),
        (Level::Edit, SettingsAccess::See)
    );
}

/// Окно собралось закрыться и осталось: человек успел поправить проект. И его, и настройки снова меняют.
#[test]
fn a_window_that_stays_takes_changes_again() {
    let mut bench = Bench::keeping_settings();
    let (helper, _) = bench.helper_with(CHANGES);
    bench.saves_as(&helper, "Film.fcreator");
    bench.window.app().request_close();
    mark_by_hand(bench.window.app(), 1.0);
    bench.window.harness.step();
    assert_eq!(bench.window.app().close, CloseState::Open);
    let app = bench.window.app();
    assert_eq!(app.save.question(), Some(PendingIntent::CloseWindow));
    answer(app, UnsavedChoice::Cancel);
    bench.window.settle();
    set(&helper, json!({ "noise.strength": 50 })).unwrap();
    mark(&helper, "2s").unwrap();
}
