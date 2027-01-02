//! Службы, которые берутся за дело сами.
//!
//! Никто не просил, а готовое понадобится: плёнка маски, замер тряски, слышимое в файле. Чего не хватает, знает служба ([`Craft::wanted`]), а заказывает, бросает
//! ненужное и помнит, чем кончилось, этот поток, один на всех. Дальше это обычная работа: тот же ряд, те же входы, молчание и приём.
//!
//! Спрашивают после каждой перемены, но не о каждой: пока идёт круг, перемены копятся, и следующий круг у них один. Разом заказано столько работ одного рода, сколько у
//! него рук, чьи бы они ни были, а следующую выбирают, когда рука освободилась: к тому мигу человек мог смотреть уже на другое. Служб у рода несколько — очередь
//! у них по кругу.
//!
//! [`Craft::wanted`]: super::craft::Craft::wanted
use super::{
    craft::{About, Occupation},
    row::{AtOnce, Silence, Staff},
    service::{Service, WantedOrder, limit},
    tools::{Choices, Chosen, Memory},
    underway::left,
};
use kernel::{Ear, Ending, Everywhere, Host, OwnJob, ProjectTurn, Waker, WeakHost, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    collections::{HashMap, HashSet, VecDeque},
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

/// Сколько неудач помнить одной службе. Не настройка: это предел памяти, и до него не доходят и на огромном монтаже, где не выходит вообще ничего.
const FAILURES_KEPT: usize = 65_536;

/// Что открыто и чего от программы хотят, на один миг. Диска здесь нет и быть не может: он держал бы все службы, а не одну.
#[derive(Clone, Copy)]
pub struct Situation<'a> {
    pub open: &'a Everywhere,
    pub settings: &'a Chosen,
    /// Всё, что служба помнит и так: услышанное, скачанное, куда смотрит человек. Полки, диск и видеокарта — дело самой работы.
    pub memory: &'a Memory,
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
        (memory, settings): (Memory, Choices),
        staff: &Staff,
    ) -> std::io::Result<Self> {
        let ear = host.ear_for_followers();
        let waker = ear.waker();
        let is_over = Arc::<AtomicBool>::default();
        let watch = Watch {
            host: host.weak(),
            is_over: Arc::clone(&is_over),
            at_once: staff.at_once,
            silence: staff.silence,
            followers: services.into_iter().map(Follower::of).collect(),
            memory,
            settings,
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
    at_once: AtOnce,
    silence: Silence,
    /// Первой спрашивают ту, что дольше всех ничего не заказывала.
    followers: Vec<Follower>,
    memory: Memory,
    settings: Choices,
}

impl Watch {
    fn run(mut self, mut ear: Ear) {
        let memory = self.memory.clone();
        let _woken = memory.attention.wakes(ear.waker());
        memory.afresh.wakes(ear.waker());
        while !self.is_over.load(Ordering::Acquire) {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            let began = Instant::now();
            self.ask_all(&host);
            drop(host);
            std::thread::sleep((began.elapsed() * RESTS).min(RESTS_AT_MOST));
            ear.wait_for_news(memory.attention.sleeps_for(ASLEEP));
        }
    }

    fn ask_all(&mut self, host: &Host) {
        // Сперва проекты, потом настройки: более свежие настройки к чуть более старому монтажу безвредны, а наоборот нет.
        let open = host.everywhere();
        let settings = self.settings.now();
        let now = Situation {
            open: &open,
            settings: &settings,
            memory: &self.memory,
        };
        for follower in &mut self.followers {
            follower.catch_up(&now);
        }
        let mut have_ordered = Vec::new();
        for at in 0..self.followers.len() {
            let occupation = self.followers[at].occupation;
            let own = self.followers.iter();
            let busy = own.filter(|own| own.occupation == occupation);
            let busy: usize = busy.map(|own| own.begun.len()).sum();
            let orders = Orders {
                host,
                silence: &self.silence,
                hands: self.at_once.of(occupation).saturating_sub(busy),
            };
            if self.followers[at].ask(&now, &orders) {
                have_ordered.push(at);
            }
        }
        // Рука у рода бывает одна на несколько служб: кто заказал, пропускает остальных.
        for (moved, at) in have_ordered.into_iter().enumerate() {
            let own = self.followers.remove(at - moved);
            self.followers.push(own);
        }
    }
}

/// Чем заказывают и сколько ещё можно.
pub(super) struct Orders<'a> {
    pub host: &'a Host,
    pub silence: &'a Silence,
    /// Сколько рук этого рода ещё ничем не заняты.
    pub hands: usize,
}

/// Дела, которые не вышли или которые остановил человек. Помнят их, даже когда служба о них не говорит: сейчас ей могло быть важнее другое, а вернётся она к прежнему — и
/// неудача повторилась бы. Переполнилось — забывают самые давние.
#[derive(Default)]
struct Failures {
    keys: HashSet<Arc<str>>,
    /// Давние впереди.
    in_order: VecDeque<Arc<str>>,
}

impl Failures {
    fn note(&mut self, key: &str) {
        let key = Arc::<str>::from(key);
        if !self.keys.insert(Arc::clone(&key)) {
            return;
        }
        self.in_order.push_back(key);
        if self.in_order.len() > FAILURES_KEPT
            && let Some(oldest) = self.in_order.pop_front()
        {
            self.keys.remove(&oldest);
        }
    }

    fn has(&self, key: &str) -> bool {
        self.keys.contains(key)
    }
}

/// Одна служба и всё, за что она взялась сама. Дело узнают по ключу.
pub(super) struct Follower {
    service: Arc<dyn Service>,
    /// Имя её работ. Описание службы каждый раз собирают заново, вместе со схемами, а спрашивают её после каждой правки.
    kind: String,
    occupation: Occupation,
    project: ProjectTurn,
    begun: HashMap<String, OwnJob>,
    /// Сделанное, пока служба его ещё называет: заметить готовое она могла и не успеть. Перестала — забывают: вытеснят его с полки, и за дело возьмутся снова.
    done: HashSet<String>,
    failures: Failures,
    /// Какую по счёту просьбу начать заново она уже исполнила.
    afresh: u64,
    /// Упала, решая, чего ей не хватает. Спросить снова — упадёт снова, и так после каждой правки.
    has_crashed: bool,
}

impl Follower {
    pub fn of(service: Arc<dyn Service>) -> Self {
        Self {
            kind: service.capability().id,
            occupation: service.occupation(),
            service,
            project: ProjectTurn::FIRST,
            begun: HashMap::new(),
            done: HashSet::new(),
            failures: Failures::default(),
            afresh: 0,
            has_crashed: false,
        }
    }

    /// Всё это уже сделано.
    #[cfg(test)]
    pub fn has_done(&mut self, keys: impl IntoIterator<Item = String>) {
        self.done.extend(keys);
    }

    /// Замечает, что с прошлого раза изменилось без неё: другой проект, концы её работ, просьба начать заново. Делают это и для упавшей: попросили попробовать
    /// снова — спрашивают снова и её.
    pub fn catch_up(&mut self, now: &Situation<'_>) {
        if self.project != now.open.project {
            self.project = now.open.project;
            self.has_crashed = false;
            // Номера в новом проекте свои, а прежние работы ядро остановило само. Общих на все проекты это не касается.
            if self.service.about() == About::Project {
                self.begun.clear();
                self.forget();
            }
        }
        self.note_ends(now.memory);
        let afresh = now.memory.afresh.told_to(&self.kind);
        if std::mem::replace(&mut self.afresh, afresh) != afresh {
            self.has_crashed = false;
            self.forget();
        }
    }

    fn forget(&mut self) {
        self.done.clear();
        self.failures = Failures::default();
    }

    /// Спрашивает, чего не хватает, и заказывает. Ответ — заказала ли хоть что-нибудь.
    pub fn ask(&mut self, now: &Situation<'_>, orders: &Orders<'_>) -> bool {
        if self.has_crashed {
            return false;
        }
        let service = Arc::clone(&self.service);
        // Слова паники уже в потоке ошибок.
        let asking = AssertUnwindSafe(|| self.follow(&*service, now, orders));
        let asked = catch_unwind(asking);
        self.has_crashed = asked.is_err();
        asked.unwrap_or_default()
    }

    fn follow(&mut self, service: &dyn Service, now: &Situation<'_>, orders: &Orders<'_>) -> bool {
        let wanted = service.wanted(now);
        let keys: HashSet<&str> = wanted.iter().map(|own| own.key.as_str()).collect();
        self.done.retain(|key| keys.contains(key.as_str()));
        self.begun.retain(|key, job| {
            let is_wanted = keys.contains(key.as_str());
            if !is_wanted {
                orders.host.recall_job(job.id());
            }
            is_wanted
        });
        drop(keys);
        if orders.hands == 0 {
            self.give_way(&wanted, orders.host);
        }
        let mut left = orders.hands;
        for own in wanted {
            if left == 0 {
                break;
            }
            if self.is_settled(&own.key) || self.begun.contains_key(&own.key) {
                continue;
            }
            let mut order = (own.order)();
            limit(service, orders.silence, &mut order);
            // Рук сейчас нет, полна очередь, открыли другой проект или убрали ветку: обо всём этом ещё позвонят.
            let on_behalf = own.on_behalf.as_ref();
            let Ok(job) = orders
                .host
                .order_job_about(now.open.project, order, on_behalf)
            else {
                break;
            };
            self.begun.insert(own.key, job);
            left -= 1;
        }
        left < orders.hands
    }

    fn is_settled(&self, key: &str) -> bool {
        self.done.contains(key) || self.failures.has(key)
    }

    /// Рук нет, а какое-то дело ждать не может: ему уступает начатое этой же службой. Закажут его, когда рука освободится.
    fn give_way(&mut self, wanted: &[WantedOrder<'_>], host: &Host) {
        let overtaking = wanted.iter().filter(|own| own.overtakes);
        let overtaking: HashSet<&str> = overtaking.map(|own| own.key.as_str()).collect();
        let mut waiting = overtaking.iter();
        if !waiting.any(|key| !self.is_settled(key) && !self.begun.contains_key(*key)) {
            return;
        }
        self.begun.retain(|key, job| {
            let stays = overtaking.contains(key.as_str());
            if !stays {
                host.recall_job(job.id());
            }
            stays
        });
    }

    /// Чем кончилось начатое.
    fn note_ends(&mut self, memory: &Memory) {
        let (done, failures, service) = (&mut self.done, &mut self.failures, &self.service);
        self.begun.retain(|key, job| {
            let Some(ending) = job.ending() else {
                return true;
            };
            match ending {
                // Считали по прежнему: нужно ли это ещё, решат заново.
                Ending::Outdated => {}
                // Делать было некому, и дело тут ни при чём.
                Ending::Failed(refusal) if refusal.code == RefusalCode::Busy => {}
                // Убрали ветку, для которой взялись, а само дело не сорвалось. Нужно ли оно ещё кому-нибудь, решат заново, и закажут его уже для одной из живых.
                Ending::Failed(refusal) if is_about_a_gone_variant(refusal) => {}
                Ending::Done => {
                    done.insert(key.clone());
                }
                Ending::Failed(refusal) => {
                    failures.note(key);
                    service.will_not_retry(key, memory, refusal);
                }
                Ending::Cancelled => {
                    failures.note(key);
                    service.will_not_retry(key, memory, &left());
                }
            }
            false
        });
    }
}

fn is_about_a_gone_variant(refusal: &Refusal) -> bool {
    refusal.reason.as_deref() == Some(reasons::VARIANT_NOT_FOUND)
}
