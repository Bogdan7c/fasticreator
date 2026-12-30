//! Ряд исполнителей: потоки, которые берут работы у ядра, делают их и сдают.
//!
//! Потоки поделены по родам занятости, ряд один на программу. Будят их ядро и сами расчёты, а не кадр окна, поэтому свёрнутое окно
//! работу не останавливает. Служба, которая упала, кончает свою работу отказом, а поток берётся за следующую.
use super::{
    craft::{Asking, Craft, Edit, Made, Occupation, Ordered},
    tools::Tools,
    underway::Underway,
};
use crate::{
    engine::ports::input,
    model::{knowledge::Knowledge, project::Project},
};
use kernel::{
    Errand, Finished, Host, JobEdit, JobOrder, JobRun, Outcome, ProjectTurn, ResultIs, Waker,
    WeakHost, reasons,
};
use operations::Access;
use protocol::{
    Capability, CapabilityKind, InputVersions, JobInput, Priority, Refusal, RefusalCode, Value,
    VariantId,
};
use serde_json::json;
use std::{
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Сколько ждать звонка, когда работ нет: разбудят раньше.
const ASLEEP: Duration = Duration::from_secs(3_600);
/// Сколько ждать потоков в конце. Не настройка: остановиться им уже велено, и обычно это мгновения, а зависший диск не должен держать
/// программу, работа которой записана.
const LEAVE_WITHIN: Duration = Duration::from_secs(2);
/// Как часто смотреть, ушли ли они.
const LOOKS_EVERY: Duration = Duration::from_millis(2);

/// Сколько работ одного рода делать разом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtOnce {
    pub files: NonZeroUsize,
    pub downloads: NonZeroUsize,
    pub sounds: NonZeroUsize,
    pub networks: NonZeroUsize,
    pub helpers: NonZeroUsize,
}

impl AtOnce {
    const fn of(&self, occupation: Occupation) -> usize {
        let most = match occupation {
            Occupation::Files => self.files,
            Occupation::Downloads => self.downloads,
            Occupation::Sound => self.sounds,
            Occupation::Networks => self.networks,
            Occupation::Helpers => self.helpers,
        };
        most.get()
    }
}

/// Служба без её типов: такой её держит ряд.
pub(super) trait Service: Send + Sync {
    fn capability(&self) -> Capability;
    fn occupation(&self) -> Occupation;
    fn variant_of(&self, input: &Value) -> Option<VariantId>;
    fn access(&self, input: &Value) -> Result<Vec<Access>, Refusal>;
    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<JobOrder, Refusal>;
    /// Делает работу и сдаёт её. Осталось то, что сейчас не взяли, — отдаёт это.
    fn work(self: Arc<Self>, host: &Host, run: JobRun, tools: &Tools) -> Option<Held>;
}

/// Сдаёт готовое ядру.
type Finish = Box<dyn Fn(&Host, JobRun) -> Finished + Send>;

/// Законченная работа, которую ядро велело принести позже.
pub(super) struct Held {
    run: JobRun,
    finish: Finish,
}

impl Held {
    fn hand_in(self, host: &Host) -> Option<Self> {
        let Self { run, finish } = self;
        match finish(host, run) {
            Finished::Settled(_) => None,
            Finished::NotNow(run) => Some(Self { run, finish }),
        }
    }
}

pub(super) struct Of<Own>(pub Own);

/// То, что работа несёт от заказа к исполнителю.
struct Parcel<Own> {
    errand: Own,
    about: Option<(ProjectTurn, VariantId)>,
}

impl<Own: Craft> Service for Of<Own> {
    fn capability(&self) -> Capability {
        let own = self.0.described();
        let mut answer = own.answer;
        answer.insert("job".to_owned(), json!({ "type": "integer" }));
        let required: Vec<String> = answer.keys().cloned().collect();
        let shared = [
            reasons::CRASHED,
            reasons::PROJECT_REPLACED,
            reasons::SESSION_CLOSING,
        ];
        Capability {
            id: own.id.to_owned(),
            kind: CapabilityKind::Job,
            summary: own.summary.to_owned(),
            input: input::schema_of::<Own::Input>(),
            output: json!({ "type": "object", "properties": answer, "required": required }),
            rights: own.rights.to_vec(),
            acts_on: own.acts_on,
            history: own.history,
            can_cancel: true,
            refusals: own
                .refusals
                .iter()
                .chain(&shared)
                .map(|own| (*own).to_owned())
                .collect(),
        }
    }

    fn occupation(&self) -> Occupation {
        self.0.described().occupation
    }

    fn variant_of(&self, input: &Value) -> Option<VariantId> {
        // Вход, который не разобрать, назовёт дальше `access`.
        self.0.variant_of(&input::read(input).ok()?)
    }

    fn access(&self, input: &Value) -> Result<Vec<Access>, Refusal> {
        self.0.access(&input::read(input)?)
    }

    fn order(&self, input: &Value, asking: &Asking<'_>) -> Result<JobOrder, Refusal> {
        let Ordered {
            errand,
            about,
            answer,
        } = self.0.order(input::read(input)?, asking)?;
        let versions = about.as_ref().map(|frozen| {
            let (document, knowledge) = (&frozen.document, &frozen.knowledge);
            self.0.inputs(&errand, document, knowledge)
        });
        Ok(JobOrder {
            input: about.as_ref().map(|frozen| JobInput {
                variant: frozen.variant,
                revision: frozen.revision,
            }),
            versions: versions.unwrap_or_default(),
            result: if about.is_some() {
                ResultIs::ForItsProject
            } else {
                ResultIs::OnItsOwn
            },
            errand: Some(Errand::new(Parcel {
                errand,
                about: about.map(|frozen| (frozen.project, frozen.variant)),
            })),
            answer,
            // Просил человек или программа за него: он ждёт.
            ..JobOrder::new(self.0.described().id, Priority::Interactive)
        })
    }

    fn work(self: Arc<Self>, host: &Host, mut run: JobRun, tools: &Tools) -> Option<Held> {
        let parcel = run
            .take_errand()
            .and_then(Errand::open::<Parcel<Own::Errand>>);
        let Some(parcel) = parcel else {
            // Такую работу завёл кто-то другой: делать нечего.
            let _ = host.finish_job(run, Outcome::Failed(crashed()), &InputVersions::new());
            return None;
        };
        let (made, is_outdated) = {
            let inputs = |document: &Project, knowledge: &Knowledge| {
                self.0.inputs(&parcel.errand, document, knowledge)
            };
            let underway = Underway::new((host, &run), tools, parcel.about, &inputs);
            let making = AssertUnwindSafe(|| self.0.make(&parcel.errand, &underway));
            // Слова паники уже в потоке ошибок.
            let made = catch_unwind(making).unwrap_or_else(|_| Err(crashed()));
            (made, underway.is_outdated())
        };
        let outcome = match made {
            // Досчитали бы — всё равно не приняли бы: вход уже другой.
            _ if is_outdated => {
                let _ = host.finish_job(run, Outcome::Done(None), &InputVersions::new());
                return None;
            }
            Ok(Made::Edit(edit)) => {
                let finish =
                    Box::new(move |host: &Host, run| self.publish(host, run, &parcel, &edit));
                return Held { run, finish }.hand_in(host);
            }
            Ok(Made::Told(told)) => Outcome::Done(Some(Value::Object(told))),
            Err(_) if run.should_stop() => Outcome::Stopped,
            Err(refusal) => Outcome::Failed(refusal),
        };
        let current = self.current_inputs(host, &parcel);
        let _ = host.finish_job(run, outcome, &current);
        None
    }
}

impl<Own: Craft> Of<Own> {
    fn publish(
        &self,
        host: &Host,
        run: JobRun,
        parcel: &Parcel<Own::Errand>,
        edit: &Edit,
    ) -> Finished {
        let inputs = |document: &Project, knowledge: &Knowledge| {
            self.0.inputs(&parcel.errand, document, knowledge)
        };
        host.finish_job_editing(
            run,
            &JobEdit {
                place: edit.place,
                while_in_hand: edit.while_in_hand,
                told: edit.told.clone(),
                inputs: &inputs,
                commands: &*edit.commands,
            },
        )
    }

    /// Нынешние версии входов. Документа уже нет — нет и их, и результат к нему не относится.
    fn current_inputs(&self, host: &Host, parcel: &Parcel<Own::Errand>) -> InputVersions {
        let frozen = parcel
            .about
            .map(|(project, variant)| host.frozen(project, variant));
        match frozen {
            Some(Ok(frozen)) => self
                .0
                .inputs(&parcel.errand, &frozen.document, &frozen.knowledge),
            Some(Err(_)) | None => InputVersions::new(),
        }
    }
}

fn crashed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}

/// Общее у всех потоков ряда.
struct Shared {
    host: WeakHost,
    services: Vec<Arc<dyn Service>>,
    tools: Tools,
    /// Итоги, которые ждут руки заказчика. Поток из-за них не стоит.
    held: Mutex<Vec<Held>>,
    is_over: AtomicBool,
}

impl Shared {
    fn held(&self) -> MutexGuard<'_, Vec<Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }

    /// Пробует сдать то, что в прошлый раз не взяли.
    fn hand_in_held(&self, host: &Host) {
        let held = std::mem::take(&mut *self.held());
        for held in held {
            if let Some(still) = held.hand_in(host) {
                self.held().push(still);
            }
        }
    }

    fn work(&self, occupation: Occupation) {
        let own = self.services.iter();
        let own = own.filter(|service| service.occupation() == occupation);
        let own: Vec<_> = own
            .map(|service| (service.capability().id, service))
            .collect();
        let kinds: Vec<&str> = own.iter().map(|(kind, _)| kind.as_str()).collect();
        let Some(mut ear) = self.host.upgrade().map(|host| host.ear_for_executors()) else {
            return;
        };
        while !self.is_over() {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            self.hand_in_held(&host);
            let Some(run) = host.start_next_job(&kinds) else {
                drop(host);
                ear.wait_for_news(ASLEEP);
                continue;
            };
            let service = own.iter().find(|(kind, _)| kind == run.kind());
            let Some((_, service)) = service else {
                let _ = host.finish_job(run, Outcome::Failed(crashed()), &InputVersions::new());
                continue;
            };
            // Упасть служба может и не в расчёте: сверяя вход или готовя правку. Брошенную работу ядро закончит само, а поток нужен и
            // следующим.
            let working = AssertUnwindSafe(|| Arc::clone(service).work(&host, run, &self.tools));
            let held = catch_unwind(working).unwrap_or_default();
            self.held().extend(held);
        }
    }
}

/// Потоки ряда. Живут, пока жив он.
pub(super) struct Row {
    shared: Arc<Shared>,
    waker: Waker,
    threads: Vec<JoinHandle<()>>,
}

impl Row {
    /// Заводит потоки для тех родов, которые кому-то нужны.
    pub fn start(
        host: &Host,
        services: Vec<Arc<dyn Service>>,
        tools: Tools,
        at_once: &AtOnce,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            host: host.weak(),
            services,
            tools,
            held: Mutex::default(),
            is_over: AtomicBool::new(false),
        });
        let mut row = Self {
            waker: host.ear_for_executors().waker(),
            shared,
            threads: Vec::new(),
        };
        for occupation in Occupation::ALL {
            let mut services = row.shared.services.iter();
            if !services.any(|service| service.occupation() == occupation) {
                continue;
            }
            for _ in 0..at_once.of(occupation) {
                let shared = Arc::clone(&row.shared);
                let thread = std::thread::Builder::new()
                    .name(occupation.name().to_owned())
                    .spawn(move || shared.work(occupation))?;
                row.threads.push(thread);
            }
        }
        Ok(row)
    }
}

impl Drop for Row {
    /// Начатому велят остановиться, ждущее в очереди кончается, а готового больше не берут: документ к этому мигу уже записан.
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Release);
        if let Some(host) = self.shared.host.upgrade() {
            let kinds: Vec<_> = self
                .shared
                .services
                .iter()
                .map(|own| own.capability().id)
                .collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            host.close_jobs(&kinds);
        }
        self.waker.wake();
        let until = Instant::now() + LEAVE_WITHIN;
        while self.threads.iter().any(|thread| !thread.is_finished()) && Instant::now() < until {
            std::thread::sleep(LOOKS_EVERY);
        }
        for thread in self.threads.drain(..) {
            if !thread.is_finished() {
                eprintln!("Работа не остановилась вовремя, и программа её не ждёт");
            } else if thread.join().is_err() {
                eprintln!("Поток работ упал");
            }
        }
        let held = std::mem::take(&mut *self.shared.held());
        drop(held);
    }
}
