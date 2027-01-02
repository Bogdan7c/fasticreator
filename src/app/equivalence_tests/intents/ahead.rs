//! Приготовленное впрок: пробы записи и физика файлом. Документа это не касается, поэтому след каждое намерение сверяет само.
use super::*;
use crate::{
    cache_making::CacheTask,
    engine::{cache_kind::CacheKind, effect_trial::EffectStanding},
    session::services::media::cache::FREED,
    state::settings_window::RecipeCheck,
    test_support::sample_effect,
    ui::settings::SettingsAction,
};
use kernel::reasons;
use media_engine::films::FilmFormat;
use serde_json::json;

checked! {
    formats_are_measured_the_same_by_every_way: MEASURED,
    a_proxy_recipe_is_tried_the_same_by_every_way: TRIED,
    a_montage_without_physics_has_nothing_to_keep_for_everyone: NOTHING_FALLS,
    there_is_nothing_to_remove_for_everyone: NOTHING_KEPT,
    a_cache_shelf_is_cleared_the_same_by_every_way: CLEARED,
    an_effect_is_checked_the_same_by_every_way: CHECKED,
}

/// Все форматы кеша пробуют на этой видеокарте. Проекта и настроек это не касается: след — дела помощника, и сверяют их здесь же.
const MEASURED: Intent = Intent {
    name: "пробы форматов",
    covers: &["cache.measure"],
    start: Start::plain,
    hand: |window, _| {
        window.press(Modifiers::CTRL, Key::Comma);
        window.settle();
        window.click("Render cache");
        // Пробы заказывает показ самой страницы: без кадров её нет.
        window.settle();
        wait_until(window, "пробы кончились", |window| {
            window.app().measuring().is_none()
        });
        let started = window.app().fake_cache_maker.state().started.clone();
        let tried = started.iter().filter_map(|task| match task {
            CacheTask::Trial { format } => Some(format.key()),
            _ => None,
        });
        assert_eq!(tried.collect::<Vec<_>>(), every_format());
    },
    program: |speaker, _| {
        let told = speaker.work("cache.measure", json!({}))?;
        let formats = told[0]["formats"].as_array().expect("итог проб").iter();
        let named = formats.map(|own| own["format"].as_str().expect("имя формата"));
        assert_eq!(named.collect::<Vec<_>>(), every_format());
        Ok(())
    },
    ends: Ends::Outside,
};

/// Пробуют запись, выбранную для лёгких копий. Подставной помощник говорит «готово», а ответа на диске не оставляет: такая проба сорвалась, и о самой записи она не говорит ничего.
const TRIED: Intent = Intent {
    name: "проба записи копий",
    covers: &["proxy.try"],
    start: Start::plain,
    hand: |window, _| {
        window.press(Modifiers::CTRL, Key::Comma);
        window.settle();
        window.click("Proxies");
        click_shown(window, "Check on this computer");
        wait_until(window, "ответа пробы", |window| {
            let check = window.app().recipe_check();
            matches!(check, Some(RecipeCheck::Unfinished(_)))
        });
    },
    program: |speaker, _| refused(speaker, "proxy.try", json!({}), reasons::TRIAL_BROKE),
    ends: Ends::Outside,
};

/// В монтаже никто не падает, и считать нечего. Кнопки тогда нет вовсе, но просьба горячей клавишей или программой доходит до службы, и ответ у них один.
const NOTHING_FALLS: Intent = Intent {
    name: "физики нет",
    covers: &["physics.keep"],
    start: Start::plain,
    hand: |window, _| {
        window.app().keep_physics();
        says_of_physics(window, "Nothing here falls, flows or ripples.");
    },
    program: |speaker, _| refused(speaker, "physics.keep", json!({}), "physics.nothing"),
    ends: Ends::Outside,
};

/// Рядом с проектом физики нет, и убирать нечего. Это не беда: просьба кончается, и беды не остаётся.
const NOTHING_KEPT: Intent = Intent {
    name: "убирать физику, которой нет",
    covers: &["physics.forget"],
    start: Start::plain,
    hand: |window, _| {
        let kept = window.app().engine_ports.ahead().physics.kept.clone();
        let before = kept.edition();
        window.app().forget_kept_physics();
        wait_until(window, "уборки", |_| kept.edition() != before);
        assert_eq!(window.app().state.kept_physics.problem, None);
    },
    program: |speaker, _| {
        let told = speaker.work("physics.forget", json!({}))?;
        assert_eq!(told[0]["removed"], 0);
        Ok(())
    },
    ends: Ends::Outside,
};

/// Полку кеша очищают, а на ней пусто. Это не отказ: просьба кончается, и говорит она, что не стёрла ничего.
const CLEARED: Intent = Intent {
    name: "очистка полки кеша",
    covers: &["cache.clear"],
    start: Start::plain,
    hand: |window, _| {
        let cleared = window.app().engine_ports.cache().clearings();
        let clear = SettingsAction::ClearCache(CacheKind::Frames);
        let context = window.harness.ctx.clone();
        window.app().apply_setting(clear, &context);
        wait_until(window, "очистки", |window| {
            window.app().engine_ports.cache().clearings() != cleared
        });
        wait_until(window, "ответа о месте", |window| {
            let told = window
                .harness
                .query_by_label_contains("There was nothing to clear");
            told.is_some()
        });
    },
    program: |speaker, _| {
        let told = speaker.work("cache.clear", json!({ "kinds": ["frames"] }))?;
        assert_eq!(told[0][FREED], 0);
        Ok(())
    },
    ends: Ends::Outside,
};

/// Просят проверить эффект, который пробу уже прошёл. Тот же код ответит то же, поэтому второй раз его не рисуют, а отвечают сразу.
const CHECKED: Intent = Intent {
    name: "проба эффекта",
    covers: &["effect.check"],
    start: || {
        let mut start = Start::plain();
        let added = start.project.add_clip_effect(start.shape, sample_effect());
        added.expect("эффект на фигуре");
        start
    },
    hand: |window, _| {
        let known = window.app().engine_ports.ahead().effects.clone();
        let passed = || {
            let own = known.all().into_iter().next()?;
            matches!(own.standing, Some(EffectStanding::Passed(_))).then_some(own.effect)
        };
        // Незнакомый эффект монтажа пробуют и без просьбы.
        wait_until(window, "первой пробы", |_| passed().is_some());
        let effect = passed().expect("эффект проверен");
        window.app().check_effect_again(&effect);
        wait_until(window, "ответа", |window| {
            !window.app().effect_checks.is_asked(&effect)
        });
        assert!(passed().is_some());
    },
    program: |speaker, _| {
        let known = speaker.read("effect.trials", json!({}));
        let input = json!({ "effect": known[0]["effect"] });
        let told = speaker.work("effect.check", input)?;
        assert_eq!(told[0]["effects"][0]["state"], "passed");
        Ok(())
    },
    ends: Ends::Outside,
};

fn says_of_physics(window: &mut Window, words: &str) {
    wait_until(window, words, |window| {
        let problem = window.app().state.kept_physics.problem.as_deref();
        problem.is_some_and(|own| own.contains(words))
    });
}

/// Работа кончается этой причиной, и ничем другим.
fn refused(
    speaker: &mut dyn Speaker,
    action: &str,
    input: Value,
    reason: &str,
) -> Result<(), String> {
    assert_eq!(speaker.work(action, input).unwrap_err(), reason);
    Ok(())
}

fn every_format() -> Vec<&'static str> {
    FilmFormat::ALL.map(FilmFormat::key).into()
}
