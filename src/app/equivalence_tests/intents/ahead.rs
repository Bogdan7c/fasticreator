//! Приготовленное впрок: пробы форматов видеокарты. Рука открывает страницу настроек, и числа снимаются сами, программа просит о них прямо.
use super::*;
use crate::cache_making::CacheTask;
use media_engine::films::FilmFormat;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&MEASURED];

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

fn every_format() -> Vec<&'static str> {
    FilmFormat::ALL.map(FilmFormat::key).into()
}

#[test]
fn formats_are_measured_the_same_by_every_way() {
    all_ways_agree(&MEASURED);
}
