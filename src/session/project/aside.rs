//! Работа, которой сейчас не место в своём файле: куда её кладут, когда с ней расстаются, но терять не хотят, и что осталось от прошлых запусков.
use super::{
    KeptCopy, LeftCopy, Lifetime, Lost, NotKept, PLACE_ANSWERS_WITHIN, ProjectHome, Work, in_time,
    within,
};
use kernel::Parting;
use std::{
    path::{Path, PathBuf},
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
    pub copies: Vec<LeftCopy>,
    /// Записки о работе, которую не удалось записать нигде.
    pub lost: Vec<(PathBuf, Lost)>,
}

/// Работа, которую отложили копией, чтобы расстаться с её проектом. Пока не расстались, это обычная копия проекта, одна из его копий.
#[derive(Clone, Debug)]
pub struct PutAside {
    copy: KeptCopy,
    work: Arc<Work>,
}

impl PutAside {
    pub const fn copy(&self) -> &KeptCopy {
        &self.copy
    }

    pub(super) fn work(&self) -> &Work {
        &self.work
    }

    /// Согласие расстаться ровно с тем, что в копию попало: о правке, вышедшей позже, спросят отдельно.
    pub fn parting(&self) -> Parting {
        Parting::losing(self.work.turn, self.work.at.work)
    }
}

/// С чем согласились расстаться и отложена ли эта работа копией.
#[derive(Debug)]
pub struct Leaving {
    pub parting: Parting,
    pub aside: Option<PutAside>,
}

impl Leaving {
    /// Копия, в которой лежит отложенное.
    pub fn kept_copy(&self) -> Option<&Path> {
        self.aside.as_ref().map(|aside| aside.copy.path())
    }
}

impl From<Parting> for Leaving {
    fn from(parting: Parting) -> Self {
        let aside = None;
        Self { parting, aside }
    }
}

impl From<PutAside> for Leaving {
    fn from(aside: PutAside) -> Self {
        Self {
            parting: aside.parting(),
            aside: Some(aside),
        }
    }
}

impl ProjectHome {
    /// Ищет, что осталось от прошлых запусков. Недавний проект мог лежать на сетевом диске, которого больше нет, поэтому ждут недолго.
    pub fn left_over(&self) -> LeftOver {
        let places = self.safe_places();
        let beside = self.places_visited();
        let began = Instant::now();
        let found = in_time(&|| began.elapsed() >= COPIES_ARE_SOUGHT_WITHIN, move || {
            LeftOver {
                copies: places.left_copies(&beside),
                lost: places.lost(),
            }
        });
        found.unwrap_or_default()
    }

    /// Кладёт копию туда, где она проживёт `wanted`. Каждого места ждут не дольше `patience`. Ошибка — первая: дальше пробовали уже
    /// запасные места.
    ///
    /// Прежних копий не переписывают никогда: лежит в них не эта работа — новая ложится рядом. Дальше она копия проекта, как и они. А лежит в
    /// какой-то ровно эта — она и нужна.
    pub fn put_somewhere(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        let places = self.safe_places();
        let mut first = None;
        for copy in work.copies().iter().filter(|copy| copy.holds(work)) {
            let (kept, places) = (copy.clone(), places.clone());
            // Убрать её могли и мимо нас.
            let is_there = move || {
                let is_there = places.lifetime_of(kept.path()) == wanted && kept.is_in_place();
                if is_there {
                    kept.is_the_last();
                }
                is_there
            };
            match within(patience, is_there) {
                Some(true) => return Ok(copy.clone()),
                Some(false) => {}
                None => _ = first.get_or_insert(NotKept::TooSlow),
            }
        }
        let fresh = places.keep(work, wanted, patience);
        let fresh = fresh.map_err(|why| first.unwrap_or(why))?;
        // Личная папка бывает и закрыта, а проект отсюда уйдёт: где копия легла, помнят весь сеанс.
        self.has_been_at(fresh.path());
        self.is_kept_in(fresh.clone(), work.turn);
        Ok(fresh)
    }

    /// Кладёт работу в сторону: с ней расстаются, но терять её не хотят. Прежние копии проекта при этом целы: пока он не сменился, ничего ещё не
    /// решено. Расстались — отложенную копию человек увидит при следующем запуске, и убирать её без него никто не станет. Не расстались — её
    /// приберут вместе с остальными, когда работа ляжет в свой файл.
    pub fn put_aside(&self, work: Work) -> Result<PutAside, NotKept> {
        let work = Arc::new(work);
        // С этой версией расстаются насовсем: копия до перезагрузки её не заменит. А зависшее место не держит ни
        // человека, который ждёт чужую версию, ни окно, которое закрывают.
        let copy = self.put_somewhere(&work, Lifetime::Lasting, &|| PLACE_ANSWERS_WITHIN)?;
        work.is_safe();
        Ok(PutAside { copy, work })
    }
}
