//! Что лежало перед программой в миг беды: проект той версии, настройки и видеокарта. Берут это сразу, как рекордер закрепил
//! происшествие: к мигу, когда человек попросит отчёт, проект уже другой.
//!
//! Снимок проекта стоит нескольких указателей: документы делят между собой всё, чего правки не касались.
use kernel::{Host, Past, WeakHost};
use recorder::FragmentId;
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

/// Видеокарта словами.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardFacts {
    pub name: String,
    pub driver: String,
}

impl From<&gpu::Gpu> for CardFacts {
    fn from(card: &gpu::Gpu) -> Self {
        Self {
            name: card.name().to_owned(),
            driver: card.driver(),
        }
    }
}

/// Одна настройка, которая влияет на расчёт.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingFact {
    pub name: String,
    pub value: String,
    /// В значении слова человека: имя, путь, свой текст. Сами собой такие в отчёт не уходят.
    pub is_private: bool,
}

/// Бумаги одного происшествия.
#[derive(Clone, Debug)]
pub(super) struct Case {
    /// Когда случилось, настенными часами.
    pub at: SystemTime,
    /// `None` — у программы не было проекта.
    pub past: Option<Past>,
    pub settings: Arc<[SettingFact]>,
    pub card: Option<CardFacts>,
}

#[derive(Default)]
struct State {
    host: Option<WeakHost>,
    settings: Arc<[SettingFact]>,
    card: Option<CardFacts>,
    cases: HashMap<FragmentId, Arc<Case>>,
}

/// Что бумаги взяли на время или больше не держат. Отпускают это без чужих замков: ссылка на сессию могла остаться последней, и тогда
/// вместе с ней закроется вся сессия, а документы бывают большими.
#[must_use = "отпустить надо уже без замка рекордера"]
pub(super) struct Leftovers {
    _session: Option<Host>,
    _cases: Vec<Arc<Case>>,
}

/// Ручка к бумагам: у чёрного ящика, его свидетелей и рекордера она общая.
#[derive(Clone, Default)]
pub(super) struct Papers(Arc<Mutex<State>>);

impl Papers {
    fn state(&self) -> MutexGuard<'_, State> {
        // Под замком только кладут и берут: упавший поток оставил целое.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn watch_project(&self, host: WeakHost) {
        self.state().host = Some(host);
    }

    pub fn know_settings(&self, settings: Vec<SettingFact>) {
        self.state().settings = settings.into();
    }

    pub fn know_card(&self, card: CardFacts) {
        self.state().card = Some(card);
    }

    /// Закрепили происшествие, которое случилось `ago` назад. Бумаги тех, что уже не живы, забывает.
    ///
    /// Зовут посреди прохода рекордера, где ждать нельзя. Замок сессии коротким сделан нарочно: под ним только берут указатели. Сам
    /// ничего не отпускает: взятое и ненужное отдаёт тому, кто сделает это после прохода.
    pub fn keep(
        &self,
        fragment: FragmentId,
        ago: Duration,
        is_alive: impl Fn(FragmentId) -> bool,
    ) -> Leftovers {
        let host = self.state().host.clone();
        // Свой замок к этому мигу отпущен: два сразу не держат.
        let session = host.and_then(|host| host.upgrade());
        let past = session.as_ref().map(|host| host.whole_ago(ago));
        let mut state = self.state();
        let case = Arc::new(Case {
            at: SystemTime::now()
                .checked_sub(ago)
                .unwrap_or(SystemTime::UNIX_EPOCH),
            past,
            settings: Arc::clone(&state.settings),
            card: state.card.clone(),
        });
        // Повтор той же беды дописывают в прежний фрагмент: бумаги остаются от первого раза.
        let unneeded = match state.cases.entry(fragment) {
            Entry::Occupied(_) => Some(case),
            Entry::Vacant(empty) => {
                empty.insert(case);
                None
            }
        };
        let known: Vec<_> = state.cases.keys().copied().collect();
        let gone = known.into_iter().filter(|id| !is_alive(*id));
        let former = gone.filter_map(|id| state.cases.remove(&id));
        Leftovers {
            _session: session,
            _cases: former.chain(unneeded).collect(),
        }
    }

    pub fn of(&self, incident: FragmentId) -> Option<Arc<Case>> {
        self.state().cases.get(&incident).cloned()
    }

    /// Человек сказал забыть происшествие: проект его мига держать больше не для кого.
    pub fn forget(&self, incident: FragmentId) {
        let former = self.state().cases.remove(&incident);
        drop(former);
    }
}
