//! Уборка кеша: `cache.clear` очищает названное, `cache.tidy` держит кеш в пределе из настроек и заказывает себя сама.
//!
//! До проекта им дела нет: кеш у всех один. Считать очищенное заново велит `tools.afresh`, а сколько кеш занимает, помнит [`CacheShelf`]: спрашивать об этом диск
//! не надо ни окну, ни другим службам.
use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    engine::{
        cache_care::{Allowance, CacheCare, CacheFill, CacheKind, CacheUsage, Swept},
        cache_gate::CacheGates,
    },
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife, Wanted,
        },
        standing::Situation,
        tools::Afresh,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{ProjectTurn, reasons};
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

pub const CLEAR: &str = "cache.clear";
pub const TIDY: &str = "cache.tidy";

/// Сколько кеша держать. Снимок настроек.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheRules {
    /// Больше этого, в байтах, он не занимает.
    pub limit: u64,
    /// Сколько хранить кадры, которые больше не подходят монтажу. `None` — пока есть место.
    pub keep_outdated: Option<Duration>,
    /// Сколько хранить то, чем не пользуются. `None` — пока есть место.
    pub keep_unused: Option<Duration>,
}

/// Кеш глазами остальных: сколько в нём лежит и не пора ли его прибрать. Самого кеша отсюда не достать. Копия — та же самая память.
#[derive(Clone)]
pub struct CacheShelf(Arc<Shelf>);

struct Shelf {
    fill: CacheFill,
    /// Сколько раз в кеш положили что-то большое.
    writes: AtomicU64,
    /// Сколько раз его очищали по просьбе.
    clearings: AtomicU64,
    gates: CacheGates,
    choosing: Mutex<Choosing>,
    /// `None` — страницы с числами на экране нет.
    page: Mutex<Option<OnScreen>>,
    services: Afresh,
}

/// Открыты ли настройки, где выбирают предел. Число на пути к нужному бывает и крошечным, и прибирать по каждому нельзя.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Choosing {
    #[default]
    No,
    /// Их только что открыли: с этого мига действуют те правила, какие были.
    Began,
    By(CacheRules),
}

/// Страница с числами открыта, и для неё считают заново.
struct OnScreen {
    /// Который взгляд на диск был последним, когда попросили следующий.
    looks: u64,
    /// Когда узнали, что следующий кончился.
    known_since: Option<Instant>,
}

impl CacheShelf {
    pub fn new(care: &CacheCare, services: Afresh) -> Self {
        Self(Arc::new(Shelf {
            fill: care.fill().clone(),
            gates: care.gates().clone(),
            writes: AtomicU64::new(0),
            clearings: AtomicU64::new(0),
            choosing: Mutex::default(),
            page: Mutex::default(),
            services,
        }))
    }

    /// Сколько занято, по последнему взгляду. `None` — ещё не смотрели.
    pub fn usage(&self) -> Option<CacheUsage> {
        self.0.fill.usage()
    }

    /// Уборка сделала всё, что могла, а места всё равно нет: готовить впрок дальше — значит выбрасывать нужное.
    pub fn is_full(&self, limit: u64) -> bool {
        self.0.fill.is_full(limit)
    }

    /// В кеш легло что-то большое: уборка пройдёт при первой возможности.
    pub fn has_grown(&self) {
        self.0.writes.fetch_add(1, Ordering::AcqRel);
        self.0.services.ask_again();
    }

    /// Стало другим — кеш очищали по просьбе: посчитанное забывают, а за то, что не вышло, берутся заново. Стереть могли и половину: работу остановили или не всё отдал диск.
    ///
    /// Уборка сюда не входит: она идёт сама после каждой большой записи, и бросать из-за неё начатое было бы незачем. Убранное тот, кому оно понадобится, просто не найдёт на диске.
    pub fn clearings(&self) -> u64 {
        self.0.clearings.load(Ordering::Acquire)
    }

    fn was_cleared(&self) {
        self.0.clearings.fetch_add(1, Ordering::AcqRel);
    }

    /// Номер полки: с ним помнят готовое. Со стёртым он уже другой, кто бы и зачем ни стирал.
    pub fn era(&self, kind: CacheKind) -> u64 {
        self.0.gates.era(kind)
    }

    /// Видна ли страница, где написано, сколько занимает каждая полка. Полки растут и посреди работы: плёнку пишут кадр за кадром, а о большой записи служба говорит в конце. Поэтому
    /// занятое считают, как только страницу открыли, и дальше через `every` после каждого взгляда: на большом кеше сам он дольше. Диска здесь нет.
    pub fn is_on_screen(&self, is_shown: bool, every: Duration) {
        let mut page = self.0.page.lock().unwrap_or_else(PoisonError::into_inner);
        if !is_shown {
            *page = None;
            return;
        }
        let looks = self.0.fill.looks();
        let is_due = match &mut *page {
            None => true,
            Some(own) if own.looks == looks => false,
            Some(own) => own.known_since.get_or_insert_with(Instant::now).elapsed() >= every,
        };
        if is_due {
            *page = Some(OnScreen {
                looks,
                known_since: None,
            });
            drop(page);
            self.has_grown();
        }
    }

    /// Открыты ли сейчас настройки. Открыли — прибирают ещё раз: пока их не было на экране, кеш мог вырасти, а на странице должно стоять нынешнее. Дальше, что бы там ни
    /// набирали, действуют прежние правила, а выбранные — когда настройки закроют.
    pub fn limits_are_chosen(&self, are_chosen: bool) {
        let mut choosing = self.choosing();
        if (*choosing != Choosing::No) == are_chosen {
            return;
        }
        *choosing = if are_chosen {
            Choosing::Began
        } else {
            Choosing::No
        };
        drop(choosing);
        if are_chosen {
            self.has_grown();
        } else {
            self.0.services.ask_again();
        }
    }

    fn choosing(&self) -> MutexGuard<'_, Choosing> {
        self.0
            .choosing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// По каким правилам прибирать, если в настройках сейчас стоят `chosen`.
    fn rules(&self, chosen: CacheRules) -> CacheRules {
        let mut choosing = self.choosing();
        match *choosing {
            Choosing::No => chosen,
            Choosing::By(before) => before,
            Choosing::Began => {
                *choosing = Choosing::By(chosen);
                chosen
            }
        }
    }

    #[cfg(test)]
    pub fn fill(&self) -> &CacheFill {
        &self.0.fill
    }
}

fn told_of(usage: &CacheUsage) -> Value {
    let kinds = CacheKind::ALL.into_iter().zip(usage.0);
    let kinds = kinds.map(|(kind, bytes)| (kind.folder().to_owned(), json!(bytes)));
    Value::Object(kinds.collect())
}

/// Сколько байт стёрли.
pub const FREED: &str = "freed";
const KINDS: &str = "kinds";

/// Полки, которые не тронули: их пишут прямо сейчас и не отпустили.
pub const HELD: &str = "held";
/// Полки, которые не тронули: они нужны идущему экспорту.
pub const AFTER_EXPORT: &str = "after_export";
/// Что можно очистить и под экспортом.
pub const NOW: &str = "now";

/// Кончает работу рассказом о том, сколько освободили и сколько теперь занято.
fn ended(swept: &Swept) -> Result<Map<String, Value>, Refusal> {
    match &swept.left {
        Ok(usage) => Ok(Map::from_iter([
            ("bytes".to_owned(), told_of(usage)),
            (FREED.to_owned(), json!(swept.freed)),
        ])),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(left()),
        Err(error) => {
            eprintln!("Кеш не прибран: {error}");
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::CACHE_NOT_CLEARED);
            Err(refusal
                .with("why", error.kind().to_string())
                .with(FREED, swept.freed))
        }
    }
}

/// Ещё ли нужна уборка. Спрашивают перед каждым файлом: стёртого не вернуть.
fn is_called_off(underway: &Underway<'_>) -> bool {
    underway.step();
    underway.last_word().is_err()
}

/// Не тронули ничего: всё названное занято.
fn all_taken(after_export: &[CacheKind], held: &[CacheKind]) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere).in_field(KINDS);
    if after_export.is_empty() {
        let refusal = refusal.because(reasons::CACHE_HELD);
        return refusal.with(HELD, json!(held));
    }
    let now = CacheKind::ALL
        .into_iter()
        .filter(|kind| !kind.is_used_by_export());
    let refusal = refusal
        .because(reasons::CACHE_IN_EXPORT)
        .with(AFTER_EXPORT, json!(after_export))
        .with(NOW, json!(now.collect::<Vec<_>>()));
    if held.is_empty() {
        refusal
    } else {
        refusal.with(HELD, json!(held))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearInput {
    /// Что очистить. Всё это можно посчитать снова, а на монтаже ничего не изменится.
    kinds: Vec<CacheKind>,
}

impl ClearInput {
    pub fn of(kind: CacheKind) -> Self {
        Self { kinds: vec![kind] }
    }
}

pub(super) struct Clear;

impl Craft for Clear {
    type Input = ClearInput;
    type Errand = ClearInput;

    fn described(&self) -> Described {
        Described {
            id: CLEAR,
            summary: "Стирает из кеша готовое названных видов; сколько занимает каждый, говорит `engine.cache`. Нужное открытому проекту посчитается снова. Туда ещё пишут — ждёт, пока запись кончится, а под идущим экспортом того, что ему нужно, не трогает: такое названо в `after_export`, остальное стирают. Итог — `bytes`, сколько занято \
                      каждым видом, и `freed`, сколько стёрли на самом деле.",
            doing: "Clearing the cache",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Beside,
            rights: &[Right::Engineering],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::CACHE_NOT_CLEARED,
                reasons::CACHE_IN_EXPORT,
                reasons::CACHE_HELD,
            ],
        }
    }

    fn order(&self, input: ClearInput, _: &Asking<'_>) -> Result<Ordered<ClearInput>, Refusal> {
        if input.kinds.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).in_field(KINDS));
        }
        Ok(Ordered {
            errand: input,
            about: None,
            answer: Map::new(),
            priority: Priority::Interactive,
        })
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &ClearInput, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("кеш один на все проекты")
    }

    fn make(&self, input: &ClearInput, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let swept = tools
            .media
            .cache
            .clear(&input.kinds, &|| is_called_off(underway));
        // Стереть могли и половину, а потом остановиться: заново посчитают то, чего больше нет.
        tools.media.memory.cache.was_cleared();
        for kind in input.kinds.iter().filter(|kind| !swept.held.contains(kind)) {
            tools.ahead.known.cleared(*kind);
        }
        tools.afresh.all();
        let mut told = ended(&swept)?;
        let untouched = swept.held.len() + swept.in_export.len();
        if untouched == input.kinds.len() && swept.freed == 0 {
            return Err(all_taken(&swept.in_export, &swept.held));
        }
        let left_alone = [(AFTER_EXPORT, swept.in_export), (HELD, swept.held)];
        let left_alone = left_alone.into_iter().filter(|(_, own)| !own.is_empty());
        told.extend(left_alone.map(|(name, own)| (name.to_owned(), json!(own))));
        Ok(Made::told(told))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_cache(json!(ClearInput::of(CacheKind::Frames)))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// Полей нет, и схема обязана сказать это прямо: список полей клиенты читают не проверяя.
#[schemars(extend("properties" = {}))]
pub struct TidyInput {}

pub(super) struct TidyErrand(Allowance);

#[derive(Default)]
pub(super) struct Tidy {
    /// Какой проект открыт и с каких пор: нужное ему с тех пор отмечено.
    opened: Mutex<(OfProject, Option<SystemTime>)>,
}

impl Tidy {
    fn allowance(&self, rules: CacheRules, project: ProjectTurn) -> Allowance {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let (known, since) = &mut *opened;
        // Срок отсчитывают заново только с новым проектом: опоздавший его не сдвигает.
        if known.turn_to(project) == Turned::Newer {
            *since = None;
        }
        let since = *since.get_or_insert_with(SystemTime::now);
        Allowance {
            limit: rules.limit,
            room: Allowance::room_in(rules.limit),
            opened: since,
            keep_outdated: rules.keep_outdated,
            keep_unused: rules.keep_unused,
        }
    }
}

impl Craft for Tidy {
    type Input = TidyInput;
    type Errand = TidyErrand;

    fn described(&self) -> Described {
        Described {
            id: TIDY,
            summary: "Прибирает кеш по правилам из настроек: сначала уходит то, что больше не подходит монтажу, потом давно забытое. Идёт и сама: когда открыли проект, \
                      после большой записи и когда сменился предел.",
            doing: "Tidying the cache",
            occupation: Occupation::Ahead("cache"),
            signs: SignsOfLife::Given,
            about: About::Beside,
            rights: &[Right::Engineering],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::CACHE_NOT_CLEARED],
        }
    }

    fn order(&self, _: TidyInput, asking: &Asking<'_>) -> Result<Ordered<TidyErrand>, Refusal> {
        let allowance = self.allowance(asking.settings.media.cache, asking.asked.project);
        Ok(Ordered {
            errand: TidyErrand(allowance),
            about: None,
            answer: Map::new(),
            priority: Priority::Interactive,
        })
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, TidyErrand>> {
        let shelf = &now.memory.media.cache;
        let (rules, project) = (shelf.rules(now.settings.media.cache), now.open.project);
        let writes = shelf.0.writes.load(Ordering::Acquire);
        let key = format!("{project:?}/{writes}/{rules:?}");
        let allowance = self.allowance(rules, project);
        vec![Wanted::new(key, move || Ordered {
            errand: TidyErrand(allowance),
            about: None,
            answer: Map::new(),
            priority: Priority::Background,
        })]
    }

    /// Кеш остался как был, и об уборке никто не спрашивает: следующую начнёт новая запись или другой предел.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &TidyErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("кеш один на все проекты")
    }

    fn make(&self, errand: &TidyErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let eras = || CacheKind::ALL.map(|kind| tools.media.cache.era(kind));
        let before = eras();
        let swept = tools
            .media
            .cache
            .tidy(&errand.0, &|| is_called_off(underway));
        let changed = CacheKind::ALL
            .into_iter()
            .zip(before.into_iter().zip(eras()));
        for (kind, _) in changed.filter(|(_, (before, now))| before != now) {
            tools.ahead.known.swept(kind);
        }
        if swept.freed > 0 {
            // Стереть могли и нужное: пусть службы посмотрят, чего теперь не хватает. Неудач при этом не забывают — о них кеш не говорит.
            tools.afresh.ask_again();
        }
        ended(&swept).map(Made::told)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_cache(json!({}))
    }
}

#[cfg(test)]
mod late_tests {
    use super::*;
    use crate::session::works::of_project::two_turns;

    /// Срок, с которого нужное проекту отмечено, опоздавшая уборка о прежнем проекте не сдвигает: иначе отмеченное раньше сошло бы за ненужное.
    #[test]
    fn a_late_tidying_does_not_move_the_opening_time() {
        let (former, newer) = two_turns();
        let tidy = Tidy::default();
        let rules = crate::session::works::fake::settings().now().media.cache;
        let since = tidy.allowance(rules, newer).opened;
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(tidy.allowance(rules, former).opened, since);
        assert_eq!(tidy.allowance(rules, newer).opened, since);
    }
}
