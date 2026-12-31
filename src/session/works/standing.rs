//! Службы, которые берутся за дело сами.
//!
//! Никто не просил, а готовое понадобится: плёнка маски, замер тряски, слышимое в файле. Чего не хватает, знает служба ([`Craft::wanted`]), а заказывает, бросает
//! ненужное и помнит, чем кончилось, этот поток, один на всех. Дальше это обычная работа: тот же ряд, те же входы, молчание и приём.
//!
//! Спрашивают после каждой перемены, но не о каждой: пока идёт круг, перемены копятся, и следующий круг у них один. Разом служба получает столько работ, сколько у
//! её рода рук, а следующую ей выбирают, когда рука освободилась: к тому мигу человек мог смотреть уже на другое.
//!
//! [`Craft::wanted`]: super::craft::Craft::wanted
use super::{
    craft::About,
    row::{Silence, Staff},
    service::{Service, limited},
    tools::Tools,
};
use crate::workspace::WorkspaceSettings;
use kernel::{Ear, Everywhere, Host, ProjectTurn, Waker, WeakHost};
use protocol::{JobId, JobState, RefusalCode};
use std::{
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

/// Сколько ждать звонка, когда ничего не меняется: разбудят раньше.
const ASLEEP: Duration = Duration::from_secs(3_600);
/// После круга отдыхают столько его длительностей. Не настройка: это доля одного ядра процессора, и на решения о том, что готовить впрок, больше пятой
/// части не уходит, как бы часто ни правили.
const RESTS: u32 = 4;
/// Дольше этого не отдыхают: готовое впрок ждать не должно.
const RESTS_AT_MOST: Duration = Duration::from_millis(250);
/// Сколько ждать поток в конце. Диска в круге нет, и обычно это мгновение.
const LEAVE_WITHIN: Duration = Duration::from_secs(1);
const LOOKS_EVERY: Duration = Duration::from_millis(2);

/// Что открыто и чего от программы хотят, на один миг. Диска здесь нет и быть не может: он держал бы все службы, а не одну.
#[derive(Clone, Copy)]
pub struct Situation<'a> {
    pub open: &'a Everywhere,
    #[expect(dead_code, reason = "первой понадобится службе, которая готовит впрок")]
    pub settings: &'a WorkspaceSettings,
    /// Всё, что служба помнит и так: услышанное, скачанное, куда смотрит человек. Полки и видеокарта — дело самой работы.
    pub tools: &'a Tools,
}

/// Поток, который их спрашивает. Живёт, пока жив он.
pub(super) struct Standing {
    is_over: Arc<AtomicBool>,
    waker: Waker,
    thread: Option<JoinHandle<()>>,
}

impl Standing {
    pub fn start(
        host: &Host,
        services: impl IntoIterator<Item = Arc<dyn Service>>,
        tools: Tools,
        staff: &Staff,
    ) -> std::io::Result<Self> {
        let ear = host.ear_for_followers();
        let waker = ear.waker();
        let is_over = Arc::<AtomicBool>::default();
        let watch = Watch {
            host: host.weak(),
            is_over: Arc::clone(&is_over),
            silence: staff.silence,
            followers: services
                .into_iter()
                .map(|service| Follower::of(service, staff))
                .collect(),
            tools,
        };
        let thread = Builder::new().name("works-standing".to_owned());
        let thread = thread.spawn(move || watch.run(ear))?;
        Ok(Self {
            is_over,
            waker,
            thread: Some(thread),
        })
    }
}

impl Drop for Standing {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        self.waker.wake();
        let Some(thread) = self.thread.take() else {
            return;
        };
        let until = Instant::now() + LEAVE_WITHIN;
        while !thread.is_finished() && Instant::now() < until {
            std::thread::sleep(LOOKS_EVERY);
        }
        if !thread.is_finished() {
            eprintln!("Служба всё решает, чего ей не хватает, и программа её не ждёт");
        } else if thread.join().is_err() {
            eprintln!("Поток, который спрашивает службы, упал");
        }
    }
}

struct Watch {
    host: WeakHost,
    is_over: Arc<AtomicBool>,
    silence: Silence,
    followers: Vec<Follower>,
    tools: Tools,
}

impl Watch {
    fn run(mut self, mut ear: Ear) {
        let tools = self.tools.clone();
        let _woken = tools.attention.wakes(ear.waker());
        tools.afresh.wakes(ear.waker());
        while !self.is_over.load(Ordering::Acquire) {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            let began = Instant::now();
            self.ask_all(&host);
            drop(host);
            std::thread::sleep((began.elapsed() * RESTS).min(RESTS_AT_MOST));
            ear.wait_for_news(ASLEEP);
        }
    }

    fn ask_all(&mut self, host: &Host) {
        let settings = self.tools.settings.now();
        let open = host.everywhere();
        let now = Situation {
            open: &open,
            settings: &settings,
            tools: &self.tools,
        };
        for follower in &mut self.followers {
            follower.ask(host, &now, &self.silence);
        }
    }
}

/// Одна служба и всё, за что она взялась сама. Дело узнают по ключу.
pub(super) struct Follower {
    service: Arc<dyn Service>,
    /// Сколько работ её рода делают разом.
    hands: usize,
    project: ProjectTurn,
    begun: HashMap<String, JobId>,
    /// Кончившееся: сделанное, неудачное и остановленное человеком. Второй раз за такое не берутся.
    settled: HashSet<String>,
    /// Какую по счёту просьбу начать заново она уже исполнила.
    afresh: u64,
    /// Упала, решая, чего ей не хватает. Спросить снова — упадёт снова, и так после каждой правки.
    has_crashed: bool,
}

impl Follower {
    pub fn of(service: Arc<dyn Service>, staff: &Staff) -> Self {
        Self {
            hands: staff.at_once.of(service.occupation()),
            service,
            project: ProjectTurn::FIRST,
            begun: HashMap::new(),
            settled: HashSet::new(),
            afresh: 0,
            has_crashed: false,
        }
    }

    /// Всё это уже сделано.
    #[cfg(test)]
    pub fn has_done(&mut self, keys: impl IntoIterator<Item = String>) {
        self.settled.extend(keys);
    }

    pub fn ask(&mut self, host: &Host, now: &Situation<'_>, silence: &Silence) {
        if self.project != now.open.project {
            self.project = now.open.project;
            self.has_crashed = false;
            // Номера в новом проекте свои, а прежние работы ядро остановило само. Общих на все проекты это не касается.
            if self.service.about() == About::Project {
                self.begun.clear();
                self.settled.clear();
            }
        }
        if self.has_crashed {
            return;
        }
        let service = Arc::clone(&self.service);
        // Слова паники уже в потоке ошибок.
        let asking = AssertUnwindSafe(|| self.follow(&*service, host, now, silence));
        self.has_crashed = catch_unwind(asking).is_err();
    }

    fn follow(
        &mut self,
        service: &dyn Service,
        host: &Host,
        now: &Situation<'_>,
        silence: &Silence,
    ) {
        self.note_ends(host);
        let afresh = now.tools.afresh.told_to(&service.capability().id);
        if std::mem::replace(&mut self.afresh, afresh) != afresh {
            self.settled.clear();
        }
        let wanted = service.wanted(now);
        let keys: HashSet<&str> = wanted.iter().map(|own| own.key.as_str()).collect();
        self.settled.retain(|key| keys.contains(key.as_str()));
        self.begun.retain(|key, job| {
            let is_wanted = keys.contains(key.as_str());
            if !is_wanted {
                host.recall_job(*job);
            }
            is_wanted
        });
        drop(keys);
        for own in wanted {
            if self.begun.len() >= self.hands {
                return;
            }
            if self.begun.contains_key(&own.key) || self.settled.contains(&own.key) {
                continue;
            }
            let order = limited(service, silence, (own.order)());
            // Рук сейчас нет, или открыли другой проект: и о том и о другом ещё позвонят.
            let Ok(job) = host.order_job_about(now.open.project, order) else {
                return;
            };
            self.begun.insert(own.key, job);
        }
    }

    /// Чем кончилось начатое.
    fn note_ends(&mut self, host: &Host) {
        let settled = &mut self.settled;
        self.begun.retain(|key, job| match host.job_state(*job) {
            Some(state) if !state.is_over() => true,
            // Считали по прежнему, или чем кончилось, уже забыли: нужно ли это ещё, решат заново.
            Some(JobState::Outdated) | None => false,
            // Делать было некому, и дело тут ни при чём.
            Some(JobState::Failed { refusal }) if refusal.code == RefusalCode::Busy => false,
            Some(_) => {
                settled.insert(key.clone());
                false
            }
        });
    }
}
