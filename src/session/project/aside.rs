//! Работа, которой сейчас не место в своём файле: куда её кладут, когда с ней расстаются, но терять не хотят, и что осталось от прошлых запусков.
use super::{
    KeptCopy, LeftOver, Lifetime, NotKept, PLACE_ANSWERS_WITHIN, ProjectHome, Search, Work,
    copies::Identity, within,
};
use kernel::Parting;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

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

/// Почему работу нельзя считать сбережённой.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSafe {
    /// Её нет нигде, кроме памяти программы.
    Nowhere(NotKept),
    /// Копия есть, но на диск её не взяло ни одно место, и перезагрузка её сотрёт.
    UntilRestart { copy: PathBuf, why: NotKept },
}

impl ProjectHome {
    /// Ищет, что осталось от прошлых запусков. `wake` зовут, когда какое-нибудь место ответило.
    pub fn seek_left_over(&self, wake: impl Fn() + Clone + Send + Sync + 'static) -> Search {
        Search::begin(&self.safe_places(), &self.places_visited(), wake)
    }

    /// То же по просьбе программы: ей нужен один ответ, и ждут всех, кто ответит вовремя. Второе — сколько мест не ответило или не прочлось.
    pub fn left_over(&self) -> (LeftOver, usize) {
        let mut search = self.seek_left_over(|| ());
        let found = search.waits(PLACE_ANSWERS_WITHIN);
        (found, search.silent() + search.unread().len())
    }

    /// Всё, что нашлось, насколько известно сейчас. Копии, которые за это время положили мы сами, — не от прошлого запуска. `None` — с прошлого раза новостей нет.
    pub fn found_so_far(&self, search: &mut Search) -> Option<LeftOver> {
        let mut found = search.so_far()?;
        if !found.is_empty() {
            let ours = self.places_visited();
            found
                .copies
                .retain(|found| !ours.contains(&found.copy.path));
        }
        Some(found)
    }

    /// Кладёт копию туда, где она проживёт `wanted`. Каждого места ждут не дольше `patience`. Ошибка — первая: дальше пробовали уже
    /// запасные места.
    ///
    /// Прежних копий не переписывают никогда: лежит в них не эта работа — новая ложится рядом. Дальше она копия проекта, как и они. А лежит в
    /// какой-то ровно эта — она и нужна, если о ней ещё спросят. О своей спросят, стоит забыть прежний ответ: новее неё ничего нет. А спасённую отказ мог задеть и чужой: с неё
    /// открывали и другую работу.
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
            // Убрать её могли и мимо нас. А о той, о которой не спросят, работа всё равно что пропала.
            let is_there = move || {
                if places.lifetime_of(kept.path()) != wanted || !kept.is_in_place() {
                    return false;
                }
                if kept.is_rescued() {
                    let known = Identity::of(kept.path());
                    return known.is_some_and(|known| known.former_answer.is_none())
                        && !places.is_answered(kept.work());
                }
                places.forgets_answers_about(kept.work());
                true
            };
            match within(patience, is_there) {
                Some(true) => return Ok(copy.clone()),
                Some(false) => {}
                None => _ = first.get_or_insert(NotKept::TooSlow),
            }
        }
        let late: Arc<dyn Fn(KeptCopy) + Send + Sync> = {
            let (home, work) = (self.clone(), work.clone());
            Arc::new(move |copy| home.copy_came_late(copy, &work, wanted))
        };
        let fresh = places.keep(work, wanted, patience, &late);
        let fresh = fresh.map_err(|why| first.unwrap_or(why))?;
        // Личная папка бывает и закрыта, а проект отсюда уйдёт: где копия легла, помнят весь сеанс.
        self.has_been_at(fresh.path());
        self.is_kept_in(fresh.clone(), work.turn);
        Ok(fresh)
    }

    /// Бережёт работу копией: кладёт её туда, где она уцелеет, и только потом убирает прежнюю. Беречь можно и раз, и сто, а копия остаётся одна,
    /// последняя. Нет надёжного места — хотя бы туда, где она доживёт до перезагрузки.
    pub fn keep_safe(
        &self,
        work: &Arc<Work>,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotSafe> {
        let why = match self.put_instead(work, Lifetime::Lasting, patience) {
            Ok(copy) => return Ok(copy),
            Err(why) => why,
        };
        Err(
            match self.put_instead(work, Lifetime::UntilRestart, patience) {
                Ok(copy) => NotSafe::UntilRestart {
                    copy: copy.path().to_owned(),
                    why,
                },
                // Надёжных мест могло не быть вовсе: тогда причина у того, что нашлось.
                Err(other) if why == NotKept::NoPlace => NotSafe::Nowhere(other),
                Err(_) => NotSafe::Nowhere(why),
            },
        )
    }

    fn put_instead(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        let kept = self.put_somewhere(work, wanted, patience)?;
        if wanted == Lifetime::Lasting {
            // Записи, ждать которых перестали, узнают об этом, когда проснутся.
            work.is_safe_in(&kept);
        }
        let (home, work, copy) = (self.clone(), work.clone(), kept.clone());
        within(patience, move || {
            home.is_safe_in_copy(work.turn, &copy, wanted);
        });
        Ok(kept)
    }

    /// Место, которого не дождались, всё-таки ответило, и копия легла. Такая же работа или поновее уже в надёжном месте — её забирают: о ней никто
    /// не помнит, и человеку потом предложили бы старое. А нет — это первая надёжная копия, и дальше она у проекта одна из его копий.
    fn copy_came_late(&self, copy: KeptCopy, work: &Work, lives: Lifetime) {
        let newest = work.newest();
        let is_first = match lives {
            Lifetime::Lasting => work.is_safe_in(&copy),
            Lifetime::UntilRestart | Lifetime::Unknown => !work.is_safe_by_now(),
        };
        // Лежит ли та работа на месте до сих пор, спрашивают заново: с тех пор её могли и стереть.
        let is_taken_back =
            !is_first && newest.is_some_and(|newest| self.take_away(&copy, &newest));
        if !is_taken_back {
            self.has_been_at(copy.path());
            self.is_kept_in(copy, work.turn);
        }
    }

    /// Кладёт работу в сторону: с ней расстаются, но терять её не хотят. Прежние копии проекта при этом целы: пока он не сменился, ничего ещё не
    /// решено. Расстались — отложенную копию человек увидит при следующем запуске, и убирать её без него никто не станет. Не расстались — её
    /// приберут вместе с остальными, когда работа ляжет в свой файл.
    pub fn put_aside(&self, work: Work) -> Result<PutAside, NotKept> {
        let work = Arc::new(work);
        // С этой версией расстаются насовсем: копия до перезагрузки её не заменит. А зависшее место не держит ни
        // человека, который ждёт чужую версию, ни окно, которое закрывают.
        let copy = self.put_somewhere(&work, Lifetime::Lasting, &|| PLACE_ANSWERS_WITHIN)?;
        work.is_safe_in(&copy);
        Ok(PutAside { copy, work })
    }

    /// Расстаться не вышло, и отложенная копия остаётся при проекте. Прежние свои она заменяет, как заменила бы любая новая.
    pub(super) fn stays_with(&self, aside: &PutAside) {
        self.is_safe_in_copy(aside.work.turn, &aside.copy, Lifetime::Lasting);
    }
}
