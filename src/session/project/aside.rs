//! Работа, которой сейчас не место в своём файле: куда её кладут, когда с ней расстаются, но терять не хотят, и что осталось от прошлых запусков.
use super::{
    KeptCopy, LeftOver, Lifetime, NotKept, ProjectHome, Search, Work, copies::Identity, within,
};
use kernel::{MayLose, Parting};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Сколько верят взгляду на отложенную копию. Не настройка: между ним и сменой проекта стоит один кадр окна, а всё, что дольше, — уже ожидание, и за него с копией могло случиться что угодно.
const SIGHT_IS_FRESH_FOR: Duration = Duration::from_secs(1);

/// Работа, которую отложили копией, чтобы расстаться с её проектом. Пока не расстались, это обычная копия проекта, одна из его копий.
///
/// Сама работа остаётся при ней в памяти, пока копию не сверят уже после смены проекта: обещали её сберечь, а с файлом за это время могло случиться что угодно.
#[derive(Clone, Debug)]
pub struct PutAside {
    copy: KeptCopy,
    work: Arc<Work>,
    /// Когда копию видели на месте в последний раз.
    seen_at: Instant,
}

impl PutAside {
    pub const fn copy(&self) -> &KeptCopy {
        &self.copy
    }

    /// Видели ли копию на месте только что.
    pub(super) fn is_seen_lately(&self) -> bool {
        self.seen_at.elapsed() < SIGHT_IS_FRESH_FOR
    }

    /// Согласие расстаться ровно с тем, что в копию попало: о правке, вышедшей позже, спросят отдельно.
    pub fn parting(&self) -> Parting {
        Parting::losing(self.work.turn, self.work.at.work)
    }
}

/// Что стало с работой, с которой расстаются. «Не сохранять» — это прямое слово человека, и больше ничто за него не сходит.
#[derive(Debug, Clone)]
pub enum Left {
    /// Её отложили копией, и о ней спросит следующий запуск.
    Aside(PutAside),
    /// Сохранять её отказались: больше о ней не спросят.
    Declined,
    /// Терять было нечего: работа в файле. Там ли она и правда, проверят, прежде чем тронут хоть одну копию.
    Kept,
}

/// Слышит, лежит ли отложенная копия на месте, когда проект уже сменился.
type HearsTheCopy = Box<dyn FnOnce(Result<PathBuf, NotKept>) + Send>;

/// С чем согласились расстаться и что с этой работой стало.
pub struct Leaving {
    pub parting: Parting,
    pub left: Left,
    heard_by: Vec<HearsTheCopy>,
}

impl fmt::Debug for Leaving {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Leaving")
            .field("parting", &self.parting)
            .field("left", &self.left)
            .finish_non_exhaustive()
    }
}

impl Leaving {
    const fn new(parting: Parting, left: Left) -> Self {
        Self {
            parting,
            left,
            heard_by: Vec::new(),
        }
    }

    pub const fn aside(&self) -> Option<&PutAside> {
        match &self.left {
            Left::Aside(aside) => Some(aside),
            Left::Declined | Left::Kept => None,
        }
    }

    /// Копия, в которой лежит отложенное.
    pub fn kept_copy(&self) -> Option<&Path> {
        self.aside().map(|aside| aside.copy.path())
    }

    /// Пора ли сверить отложенную копию ещё раз: смотрели на неё слишком давно.
    pub(super) fn is_out_of_date(&self) -> bool {
        self.aside().is_some_and(|aside| !aside.is_seen_lately())
    }

    /// Сказать «ваша версия лежит копией» можно, только когда проект уже сменился, а копию после этого сверили. Расскажут об этом `hears`; проект не сменится — не расскажут ничего.
    pub fn is_heard_by(&mut self, hears: impl FnOnce(Result<PathBuf, NotKept>) + Send + 'static) {
        self.heard_by.push(Box::new(hears));
    }

    pub(super) fn into_parts(self) -> (Parting, Left, AfterParting) {
        (self.parting, self.left, AfterParting(self.heard_by))
    }
}

/// Кому рассказать об отложенной копии, когда с проектом уже расстались.
pub(super) struct AfterParting(Vec<HearsTheCopy>);

impl AfterParting {
    /// Рассказывать некому.
    pub const fn nobody() -> Self {
        Self(Vec::new())
    }

    pub fn tells(self, kept: &Result<PathBuf, NotKept>) {
        self.0.into_iter().for_each(|hears| hears(kept.clone()));
    }
}

impl From<Parting> for Leaving {
    /// Потерять работу, которую назвали, — это и есть отказ её сохранять. А согласие без работы говорит только, что терять нечего.
    fn from(parting: Parting) -> Self {
        let left = match parting.may_lose {
            MayLose::Nothing => Left::Kept,
            MayLose::Version(_) => Left::Declined,
        };
        Self::new(parting, left)
    }
}

impl From<PutAside> for Leaving {
    fn from(aside: PutAside) -> Self {
        Self::new(aside.parting(), Left::Aside(aside))
    }
}

/// Почему работу нельзя считать сбережённой.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSafe {
    /// Её нет нигде, кроме памяти программы.
    Nowhere(NotKept),
    /// Копия есть, но на диск её не взяло ни одно место, и перезагрузка её сотрёт.
    UntilRestart { copy: PathBuf, why: NotKept },
    /// Копия лежит на диске, но запомнить, где она, негде: следующий запуск её не найдёт, и открыть её человеку придётся самому.
    OnlyByHand { copy: PathBuf },
}

impl ProjectHome {
    /// Ищет, что осталось от прошлых запусков. `wake` зовут, когда какое-нибудь место ответило.
    pub fn seek_left_over(&self, wake: impl Fn() + Clone + Send + Sync + 'static) -> Search {
        Search::begin(&self.safe_places(), &self.places_visited(), wake)
    }

    /// Сколько ждать каждого места, где могла бы лежать копия.
    pub(super) fn places_answer_within(&self) -> Duration {
        self.safe_places().answer_within()
    }

    /// То же по просьбе программы: ей нужен один ответ, и ждут всех, кто ответит вовремя. Второе — чего узнать не удалось: сколько мест, файлов и записок не ответило или не прочлось.
    pub fn left_over(&self) -> (LeftOver, usize) {
        let mut search = self.seek_left_over(|| ());
        let found = search.waits(self.places_answer_within());
        (found, search.unknown())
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
            Ok(copy) if self.is_found_again(&copy, patience) => return Ok(copy),
            Ok(copy) => {
                let copy = copy.path().to_owned();
                return Err(NotSafe::OnlyByHand { copy });
            }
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
            home.is_safe_in_copy(work.turn, &copy);
        });
        Ok(kept)
    }

    /// Найдёт ли эту копию следующий запуск сам. Диск не ответил — значит, не найдёт: обещать нечего.
    pub fn is_found_again(&self, copy: &KeptCopy, patience: &dyn Fn() -> Duration) -> bool {
        let (places, path) = (self.safe_places(), copy.path().to_owned());
        within(patience, move || places.finds_again(&path)).unwrap_or(false)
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
        self.put_this_aside(Arc::new(work))
    }

    fn put_this_aside(&self, work: Arc<Work>) -> Result<PutAside, NotKept> {
        // С этой версией расстаются насовсем: копия до перезагрузки её не заменит. А зависшее место не держит ни
        // человека, который ждёт чужую версию, ни окно, которое закрывают.
        let copy = self.put_somewhere(&work, Lifetime::Lasting, &|| self.places_answer_within())?;
        work.is_safe_in(&copy);
        Ok(PutAside {
            copy,
            work,
            seen_at: Instant::now(),
        })
    }

    /// Держит обещание сберечь работу: копия на месте, и лежит в ней та самая работа. Нет её — кладёт работу ещё раз, пока она есть в памяти. Ошибка — копии нет, и положить её больше некуда.
    pub(super) fn still_keeps(&self, aside: PutAside) -> Result<PutAside, NotKept> {
        let (copy, places) = (aside.copy.clone(), self.safe_places());
        let is_there = move || {
            places.lifetime_of(copy.path()) == Lifetime::Lasting
                && places.is_unanswered(copy.work())
                && copy.is_in_place()
        };
        match within(&|| self.places_answer_within(), is_there) {
            Some(true) => Ok(PutAside {
                seen_at: Instant::now(),
                ..aside
            }),
            // Не ответили — это не «на месте»: вторая копия лучше, чем ни одной.
            Some(false) | None => self.put_this_aside(aside.work),
        }
    }

    /// То же для всего, с чем собрались расстаться. Копии не откладывали — и обещать нечего.
    pub(super) fn keeps_the_promise(&self, leaving: Leaving) -> Result<Leaving, NotKept> {
        let Leaving {
            parting,
            left,
            heard_by,
        } = leaving;
        let left = match left {
            Left::Aside(aside) => Left::Aside(self.still_keeps(aside)?),
            other => other,
        };
        Ok(Leaving {
            parting,
            left,
            heard_by,
        })
    }

    /// Расстаться не вышло, и отложенная копия остаётся при проекте. Прежние свои она заменяет, как заменила бы любая новая.
    pub(super) fn stays_with(&self, aside: &PutAside) {
        self.is_safe_in_copy(aside.work.turn, &aside.copy);
    }
}
