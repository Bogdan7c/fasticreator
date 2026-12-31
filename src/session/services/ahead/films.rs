//! Что известно о записи плёнок кеша на этой видеокарте: какие форматы ей даются, какой пробуют сейчас и чем кончилась проба своей записи.
//!
//! Здесь только память: спрашивают её в каждом кадре окна. Пробуют и кладут сюда ответы службы [`cache.measure`](super::measure) и [`proxy.try`](super::tries).
use crate::engine::{
    ahead::proxies::ProxyWriting, format_trials::FormatTrials, helper_channel::HelperFailure,
};
use media_engine::{
    films::{FilmFormat, FilmTrial},
    playback::Wake,
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Как идут пробы форматов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measuring {
    /// Какой пробуют сейчас. `None` — ждут, пока видеокарта освободится.
    pub format: Option<FilmFormat>,
    /// Сколько осталось вместе с ним.
    pub left: usize,
}

/// Чем кончилась проба своей записи.
#[derive(Debug, Clone, PartialEq)]
pub enum Tried {
    Works(FilmTrial),
    Fails(HelperFailure),
}

/// Копия указывает на ту же память.
#[derive(Clone, Default)]
pub struct KnownFilms(Arc<Mutex<Films>>);

#[derive(Default)]
struct Films {
    /// `None` — видеокарту ещё не открывали, и о ней ничего не известно.
    trials: Option<FormatTrials>,
    /// Форматы, которыми не записалось: виноват может быть и сам формат.
    suspects: Vec<FilmFormat>,
    measuring: Option<Measuring>,
    /// Последняя проба своей записи и то, что пробовали.
    tried: Option<(ProxyWriting, Tried)>,
    calls: Vec<Wake>,
}

impl KnownFilms {
    fn films(&self) -> MutexGuard<'_, Films> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кого звать, когда узнали новое или понадобилась проба.
    pub fn calls(&self, wake: Wake) {
        self.films().calls.push(wake);
    }

    fn change(&self, how: impl FnOnce(&mut Films)) {
        let calls = {
            let mut films = self.films();
            how(&mut films);
            films.calls.clone()
        };
        calls.iter().for_each(|call| call());
    }

    /// Чья это видеокарта. Таблица у всех одна, и дальше она меняется сама.
    pub fn learn(&self, trials: &FormatTrials) {
        let mut films = self.films();
        if films.trials.as_ref() != Some(trials) {
            films.trials = Some(trials.clone());
        }
    }

    pub fn trials(&self) -> Option<FormatTrials> {
        self.films().trials.clone()
    }

    /// Этим форматом не записалось. Проба покажет, в нём ли дело, и автоматика возьмёт другой. Проверенный подозревать не в чем.
    pub fn suspect(&self, format: FilmFormat) {
        let is_new = {
            let films = self.films();
            let known = films.trials.as_ref().and_then(|own| own.of(format));
            known.is_none() && !films.suspects.contains(&format)
        };
        if is_new {
            self.change(|films| films.suspects.push(format));
        }
    }

    pub(super) fn suspects(&self) -> Vec<FilmFormat> {
        self.films().suspects.clone()
    }

    /// Решают ли сейчас, годится ли какой-нибудь формат.
    pub fn is_in_doubt(&self) -> bool {
        let films = self.films();
        films.measuring.is_some() || !films.suspects.is_empty()
    }

    /// О формате больше не гадают: ответ есть, или его не получить.
    pub(super) fn is_settled(&self, format: FilmFormat) {
        self.films().suspects.retain(|own| *own != format);
    }

    /// Как идут пробы. `None` — их нет.
    pub fn measuring(&self) -> Option<Measuring> {
        self.films().measuring
    }

    pub(super) fn measures(&self, measuring: Option<Measuring>) {
        self.change(|films| films.measuring = measuring);
    }

    /// Чем кончилась последняя проба именно этой записи.
    pub fn tried(&self, writing: &ProxyWriting) -> Option<Tried> {
        let films = self.films();
        let (known, tried) = films.tried.as_ref()?;
        (known == writing).then(|| tried.clone())
    }

    pub(super) fn has_tried(&self, writing: &ProxyWriting, tried: Tried) {
        self.change(|films| films.tried = Some((writing.clone(), tried)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::format_trials::Verdict, test_support::TempDir};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Подозревают один раз и только то, чего не пробовали; о каждом подозрении зовут.
    #[test]
    fn a_format_is_suspected_until_it_is_tried() {
        let home = TempDir::new("known-films");
        let trials = FormatTrials::within(home.path().to_owned(), "card");
        let films = KnownFilms::default();
        films.learn(&trials);
        let called = Arc::<AtomicUsize>::default();
        let heard = Arc::clone(&called);
        films.calls(Arc::new(move || {
            heard.fetch_add(1, Ordering::SeqCst);
        }));
        for _ in 0..2 {
            films.suspect(FilmFormat::Hevc);
        }
        assert_eq!(films.suspects(), [FilmFormat::Hevc]);
        assert_eq!(called.load(Ordering::SeqCst), 1);
        trials.remember(FilmFormat::Hevc, Verdict::Fails);
        films.is_settled(FilmFormat::Hevc);
        films.suspect(FilmFormat::Hevc);
        assert_eq!(films.suspects(), []);
        assert_eq!(films.trials().unwrap().best(), FilmFormat::Av1);
    }
}
