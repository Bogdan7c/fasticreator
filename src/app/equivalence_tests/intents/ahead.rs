//! Приготовленное впрок: пробы записи и физика файлом. Документа это не касается, поэтому след каждое намерение сверяет само.
use super::*;
use crate::{
    cache_making::CacheTask, session::services::ahead::physics::keep::KeptIn,
    state::settings_window::RecipeCheck,
};
use media_engine::films::FilmFormat;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&MEASURED, &TRIED, &NOTHING_FALLS, &NOTHING_KEPT];

/// Все форматы кеша пробуют на этой видеокарте. Проекта и настроек это не касается: след — дела помощника, и сверяют их здесь же.
const MEASURED: Intent = Intent {
    name: "пробы форматов",
    covers: &["cache.measure"],
    start: Start::plain,
    hand: |window, _| {
        window.press(Modifiers::CTRL, Key::Comma);
        window.settle();
        window.click("Render cache");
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

/// Пробуют запись, выбранную для лёгких копий. Подставной помощник говорит «готово», а на диск ничего не кладёт: такой пробе не верит никто.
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
            matches!(window.app().recipe_check(), Some(RecipeCheck::Fails(_)))
        });
    },
    program: |speaker, _| refused(speaker, "proxy.try", json!({}), "proxy.not_written"),
    ends: Ends::Outside,
};

/// В монтаже никто не падает, и считать нечего. Кнопки тогда нет вовсе, но просьба горячей клавишей или программой доходит до службы, и ответ у них один.
const NOTHING_FALLS: Intent = Intent {
    name: "физики нет",
    covers: &["physics.keep"],
    start: Start::plain,
    hand: |window, _| {
        window.app().keep_physics(KeptIn::Cache);
        says_of_physics(window, "Nothing here falls, flows or ripples.");
    },
    program: |speaker, _| {
        let input = json!({ "place": "cache" });
        refused(speaker, "physics.keep", input, "physics.nothing")
    },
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

#[test]
fn formats_are_measured_the_same_by_every_way() {
    all_ways_agree(&MEASURED);
}

#[test]
fn a_proxy_recipe_is_tried_the_same_by_every_way() {
    all_ways_agree(&TRIED);
}

#[test]
fn a_montage_without_physics_has_nothing_to_keep_for_everyone() {
    all_ways_agree(&NOTHING_FALLS);
}

#[test]
fn there_is_nothing_to_remove_for_everyone() {
    all_ways_agree(&NOTHING_KEPT);
}
