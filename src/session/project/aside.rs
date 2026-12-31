//! Работа, которой сейчас не место в своём файле: куда её кладут, когда с ней расстаются, но терять не хотят, и что осталось от прошлых запусков.
use super::{
    KeptCopy, Lifetime, Lost, NotKept, PLACE_ANSWERS_WITHIN, ProjectHome, Work, in_time, within,
};
use kernel::Parting;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// Сколько ждать ответа о копиях. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не должно не открыться.
/// Не дождались — спросят в следующий раз.
const COPIES_ARE_SOUGHT_WITHIN: Duration = Duration::from_millis(500);

/// Что осталось от прошлых запусков и о чём человеку ещё не сказали.
#[derive(Debug, Default)]
pub struct LeftOver {
    /// Копии несохранённой работы, самая свежая первая.
    pub copies: Vec<PathBuf>,
    /// Записки о работе, которую не удалось записать нигде.
    pub lost: Vec<(PathBuf, Lost)>,
}

/// Куда легла копия.
#[derive(Debug)]
pub enum PutIn {
    /// Туда, где уже лежала прежняя работа этого проекта.
    Former(KeptCopy),
    /// В новый файл: проект о нём ещё не знает.
    Fresh(KeptCopy),
}

impl ProjectHome {
    /// Ищет, что осталось от прошлых запусков. Недавний проект мог лежать на сетевом диске, которого больше нет, поэтому ждут недолго.
    pub fn left_over(&self) -> LeftOver {
        let places = self.safe_places();
        let beside: Vec<_> = self.lives_at().into_iter().collect();
        let began = Instant::now();
        let found = in_time(&|| began.elapsed() >= COPIES_ARE_SOUGHT_WITHIN, move || {
            LeftOver {
                copies: places.untold(&beside),
                lost: places.lost(),
            }
        });
        found.unwrap_or_default()
    }

    /// Кладёт копию туда, где она проживёт `wanted`. Каждого места ждут не дольше `patience`. Ошибка — первая: дальше пробовали уже
    /// запасные места.
    pub fn put_somewhere(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<PutIn, NotKept> {
        let places = self.safe_places();
        let mut first = None;
        // Собирают копию раньше, чем начинают ждать диска. Лежит она уже готовой — и собирать нечего.
        if !work.copies().iter().any(|copy| copy.holds(work)) {
            work.prepare();
        }
        // Сначала туда, где эта работа уже лежит. Прежнюю копию за это время могли открыть, поправить или занять другим проектом: тогда её
        // не трогают, а рядом встаёт новая.
        for copy in work.copies() {
            let (home, places) = (self.clone(), places.clone());
            let (kept, work) = (copy.clone(), work.clone());
            let take_in = move || {
                let is_wanted = places.lifetime_of(kept.path()) == wanted;
                is_wanted.then(|| home.take_in(&kept, &work)).flatten()
            };
            match within(patience, take_in).unwrap_or(Some(Err(NotKept::TooSlow))) {
                Some(Ok(())) => return Ok(PutIn::Former(copy.clone())),
                Some(Err(why)) => _ = first.get_or_insert(why),
                None => {}
            }
        }
        let fresh = places.keep(work, wanted, patience);
        fresh.map(PutIn::Fresh).map_err(|why| first.unwrap_or(why))
    }

    /// Кладёт работу в сторону: с ней расстаются, но терять её не хотят. Копию человек увидит при следующем запуске, и убирать её без него
    /// никто не станет. Не расстались — её отдают проекту обратно: [`ProjectHome::is_kept_in`].
    ///
    /// Согласие, которое возвращают вместе с копией, — ровно на то, что в неё попало: о правке, вышедшей позже, спросят отдельно.
    pub fn put_aside(&self, work: Work) -> (Parting, Result<KeptCopy, NotKept>) {
        let work = Arc::new(work);
        let parting = Parting::losing(work.turn, work.at.work);
        // С этой версией расстаются насовсем: копия до перезагрузки её не заменит. А зависшее место не держит ни
        // человека, который ждёт чужую версию, ни окно, которое закрывают.
        let put = self.put_somewhere(&work, Lifetime::Lasting, &|| PLACE_ANSWERS_WITHIN);
        let copy = put.map(|put| match put {
            PutIn::Fresh(copy) => copy,
            PutIn::Former(copy) => {
                self.forgets(&copy);
                copy
            }
        });
        if copy.is_ok() {
            work.is_safe();
        }
        (parting, copy)
    }
}
