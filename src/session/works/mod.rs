//! Службы: всё, что программа считает и готовит в стороне по просьбе человека или чужой программы.
//!
//! Просят их действием, ход и итог видят у работы, отменяют по её номеру — одинаково из окна, из службы без окна и снаружи. Устройство и
//! как добавить свою — `docs/core/contracts.md`, раздел «Службы».
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`craft`] | Что такое служба |
//! | [`service`] | Служба глазами ряда: заказ и приём, одинаковые у всех |
//! | [`underway`] | Работа, которую делают прямо сейчас, глазами службы |
//! | [`row`], [`crew`] | Потоки, падения, зависшие, конец программы |
//! | [`standing`] | Службы, которые берутся за дело сами |
//! | [`asker`] | Кто просил дело, которое служба продолжает сама |
//! | [`clerk`] | Просьбы окна: их составляют не в его потоке |
//! | [`tools`] | Чем службы работают |
//! | [`drafts`] | Готовые файлы, которые ждут своего места |
//! | [`recipe`] | Из чего сделан файл: по этому узнают готовое, которое не успели принять |
//! | [`own_draft`] | Черновик, который знает, что он свой: чужого под его именем не убирают |
//! | [`draft_book`] | Чьё из написанного ещё не принято и уборка черновиков после падения |
//! | [`helpers`] | Помощники в отдельных процессах: зависшего убивают |
//! | [`turns`] | Очередь к тому, что двоим делать незачем |
//! | [`model_draft`] | Скачанная модель, которая ждёт своего места |
//! | [`known_models`] | Какие модели скачаны: память, из-за которой на диск не ходит никто, кроме службы |
//! | [`attention`] | Можно ли сейчас занимать видеокарту |
//!
//! Сами службы живут рядом, в [`services`](super::services): что здесь помечено `pub(super)`, им не видно.
pub(super) mod asker;
pub mod attention;
mod clerk;
pub(super) mod craft;
mod crew;
mod draft_book;
pub(super) mod drafts;
#[cfg(test)]
pub mod fake;
mod helpers;
pub(super) mod known_models;
pub(super) mod model_draft;
pub(super) mod of_project;
mod own_draft;
#[cfg(test)]
pub(super) mod proof;
#[cfg(test)]
pub(super) mod proof_kinds;
mod recipe;
mod row;
mod service;
pub(super) mod standing;
mod target;
#[cfg(test)]
mod tests;
pub(super) mod tools;
pub(super) mod turns;
pub(super) mod underway;

pub use clerk::{Clerk, Counted, Former, Look, Pursuit, Ticket};
pub use craft::PriorEdit;
pub use crew::Patience;
pub use draft_book::DraftBook;
pub use drafts::FileSeen;
pub use known_models::{KnownModels, ModelShelf};
pub use row::{AtOnce, Silence, Staff};
pub(super) use service::Served;
pub use service::WARNING;
#[cfg(test)]
pub use tools::Examined;
pub use tools::{Afresh, Choices, Chosen, Examine, Heard, Tools, examine_files};

use super::services;
use craft::About;
#[cfg(test)]
use craft::Occupation;
use craft::{Asking, RequestNumber};
use crew::{Crew, Post};
use kernel::{
    Acted, Actions, Asked, Host, JobOrder, Reading, ReadingAsked, Readings, Remembered, reasons,
};
use known_models::Lookout;
use protocol::{Capability, Refusal, RefusalCode, Value, VariantId};
use row::{Row, without_hands};
use service::{Service, crashed, limit};
use standing::Standing;
use std::sync::{Arc, Mutex, PoisonError};
use target::Kept;
use tools::Memory;

/// Есть ли кому работать.
#[derive(Clone)]
enum Shift {
    /// Ряда нет: программа только правит список коннекторов.
    NotStarted,
    Working(Arc<Crew>),
    Over,
}

/// Порт, через который службы просят и спрашивают.
pub(super) struct WorksPort {
    services: Vec<(Capability, Arc<dyn Service>)>,
    /// Чтения служб: чьё каждое.
    readings: Vec<(Capability, Arc<dyn Service>)>,
    tools: Tools,
    /// То из них, по чему отвечают на чтения.
    memory: Memory,
    settings: Choices,
    staff: Staff,
    shift: Mutex<Shift>,
}

impl WorksPort {
    fn turn(&self, shift: Shift) {
        *self.shift.lock().unwrap_or_else(PoisonError::into_inner) = shift;
    }

    fn service(&self, action: &str) -> Result<&dyn Service, Refusal> {
        let mut services = self.services.iter();
        let own = services.find(|(capability, _)| capability.id == action);
        own.map(|(_, service)| &**service).ok_or_else(|| {
            Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
        })
    }
}

/// Что запомнили о просьбе, когда её приняли.
struct Accepted {
    settings: Chosen,
    number: RequestNumber,
    /// Держат и его: пока эту запись помнит заказчик, служба помнит просьбу.
    kept: Kept,
}

impl Actions for WorksPort {
    fn list(&self) -> Vec<Capability> {
        let services = self.services.iter();
        services.map(|(capability, _)| capability.clone()).collect()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        let shift = self.shift.lock();
        let shift = shift.unwrap_or_else(PoisonError::into_inner).clone();
        let (code, reason) = match shift {
            Shift::Working(crew) if crew.serves(Post::Does(self.service(action)?.occupation())) => {
                return Ok(());
            }
            Shift::Working(_) => return Err(without_hands()),
            Shift::NotStarted => (RefusalCode::Unavailable, reasons::ENGINE_NOT_HERE),
            Shift::Over => (RefusalCode::Unavailable, reasons::SESSION_CLOSING),
        };
        Err(Refusal::new(code).because(reason))
    }

    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        self.service(action).ok()?.variant_of(input)
    }

    /// Скачанная модель годится любому проекту: просить о ней можно, какой бы ни был открыт, и смена проекта просьбе не помеха.
    fn is_about_project(&self, action: &str, _: &Value) -> bool {
        let service = self.service(action);
        service.map_or(true, |service| service.about() != About::Beside)
    }

    /// Служба идёт на диск сама, в своём потоке: [`underway::Underway::enter`].
    fn names_files_later(&self, action: &str) -> bool {
        self.service(action).is_ok()
    }

    /// Каким был миг, когда нажали кнопку: составлять просьбу начнут чуть позже и не по порядку.
    fn remembered(&self, _: &str) -> Option<Remembered> {
        Some(Arc::new(Accepted {
            settings: self.settings.now(),
            number: RequestNumber::next(),
            kept: Kept::default(),
        }))
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        let accepted = asked.remembered.as_ref();
        let accepted = accepted.and_then(|own| own.downcast_ref::<Accepted>());
        // Без этого просьба пришла бы мимо ядра, а такой дороги нет.
        let Accepted {
            settings,
            number,
            kept,
        } = accepted.ok_or_else(crashed)?;
        let asking = Asking {
            asked,
            models: self.tools.models.known().catalogue(),
            settings,
            memory: &self.memory,
            number: *number,
            kept,
        };
        let service = self.service(action)?;
        let mut acted = service.order(input, &asking)?;
        let limit = |order: &mut JobOrder| limit(service, &self.staff.silence, order);
        match &mut acted {
            Acted::Ordered(order) => limit(order),
            Acted::OrderedAll(series) => {
                series.jobs.iter_mut().for_each(|own| limit(&mut own.order));
            }
            Acted::Done(_) => {}
        }
        Ok(acted)
    }
}

impl Readings for WorksPort {
    fn list(&self) -> Vec<Capability> {
        let readings = self.readings.iter();
        readings.map(|(capability, _)| capability.clone()).collect()
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let mut readings = self.readings.iter();
        let own = readings.find(|(capability, _)| capability.id == asked.query);
        let (_, service) = own
            .ok_or_else(|| Refusal::new(RefusalCode::UnknownOperation).with("got", asked.query))?;
        // Поток служб мог ещё не услышать о другом проекте: прежний ответ о нём выдавать нельзя.
        self.memory.opens(asked.frozen.project);
        service.read(asked, &self.memory)
    }
}

/// Все чтения служб. Имена написаны в коде, поэтому чужое или повторённое — ошибка того, кто его написал: с ней программа не соберёт ряд, а не ответит молча первым
/// попавшимся.
fn readings_of(services: &[Arc<dyn Service>]) -> Vec<(Capability, Arc<dyn Service>)> {
    let family = |id: &str| id.split('.').next().map(str::to_owned);
    let mut known: Vec<(Capability, Arc<dyn Service>)> = Vec::new();
    for service in services {
        let owner = service.capability().id;
        for reading in service.readings() {
            let id = &reading.id;
            assert!(
                family(id) == family(&owner),
                "чтение {id} названо не по своей службе {owner}"
            );
            assert!(
                known.iter().all(|(other, _)| other.id != *id),
                "чтений с именем {id} два"
            );
            known.push((reading, Arc::clone(service)));
        }
    }
    known
}

/// Службы программы: порт для ядра и ряд, который работает.
pub struct Works {
    pub(super) port: Arc<WorksPort>,
    /// Уходит раньше ряда: заказывать тому больше нечего.
    standing: Option<Standing>,
    row: Option<Row>,
    /// Кто смотрит, какие модели скачаны.
    lookout: Option<Lookout>,
}

impl Works {
    pub fn new(tools: Tools, settings: Choices, staff: Staff) -> Self {
        let services = services::all().into_iter();
        let services = services.map(|own| own.own).collect();
        Self::of(services, tools, settings, staff)
    }

    fn of(services: Vec<Arc<dyn Service>>, tools: Tools, settings: Choices, staff: Staff) -> Self {
        let readings = readings_of(&services);
        let services = services.into_iter();
        Self {
            lookout: Some(Lookout::start(&tools.models)),
            port: Arc::new(WorksPort {
                services: services.map(|own| (own.capability(), own)).collect(),
                readings,
                memory: tools.memory(),
                tools,
                settings,
                staff,
                shift: Mutex::new(Shift::NotStarted),
            }),
            standing: None,
            row: None,
        }
    }

    pub(super) fn tools(&self) -> &Tools {
        &self.port.tools
    }

    /// Начинает работать.
    pub fn start(&mut self, host: &Host) -> std::io::Result<()> {
        let staff = &self.port.staff;
        let services = self.port.services.iter();
        let services: Vec<_> = services.map(|(_, own)| Arc::clone(own)).collect();
        self.sweep();
        let row = Row::start(host, services.clone(), self.tools().clone(), staff)?;
        self.port.turn(Shift::Working(Arc::clone(row.crew())));
        self.row = Some(row);
        let settings = self.port.settings.clone();
        let standing =
            Standing::start(host, services, (self.port.memory.clone(), settings), staff)?;
        self.standing = Some(standing);
        Ok(())
    }

    /// Убирает черновики запусков, которые кончились не по-хорошему. В своём потоке: папка черновика могла быть на диске, которого больше нет.
    fn sweep(&self) {
        let drafts = self.tools().drafts.clone();
        let thread = std::thread::Builder::new().name("works-sweep".to_owned());
        if let Err(error) = thread.spawn(move || drafts.sweep()) {
            eprintln!("Прежние черновики убрать некому: {error}");
        }
    }

    /// Возьмутся ли сейчас за такую работу. Отказ говорит почему.
    pub fn ready(&self, action: &str) -> Result<(), Refusal> {
        Actions::ready(&*self.port, action)
    }

    /// Чем занята такая работа, словами для человека. `None` — это не служба: экспорт рассказывает о себе сам.
    pub fn doing(&self, action: &str) -> Option<&'static str> {
        self.port.service(action).ok().map(Service::doing)
    }

    /// Пропадёт ли такая работа целиком, если её оборвать. Так кончается та, чей итог — одна правка проекта или файл, который попросили. Остальные кладут готовое в кеш по
    /// частям и в другой раз продолжают с того же места.
    pub fn is_all_or_nothing(&self, action: &str) -> bool {
        let service = self.port.service(action);
        service.is_ok_and(Service::is_all_or_nothing)
    }

    /// Стоят ли эти две работы в одной очереди.
    pub fn share_hands(&self, one: &str, another: &str) -> bool {
        let of = |action| self.port.service(action).ok().map(Service::occupation);
        of(one).is_some() && of(one) == of(another)
    }

    /// Сколько таких работ делают разом. `None` — это не служба.
    pub fn hands_for(&self, action: &str) -> Option<usize> {
        let occupation = self.port.service(action).ok()?.occupation();
        Some(self.port.staff.at_once.of(occupation))
    }

    /// Занят ли хоть один поток этого рода.
    #[cfg(test)]
    fn is_busy(&self, occupation: Occupation) -> bool {
        let row = self.row.as_ref();
        row.is_some_and(|row| row.crew().is_busy(Post::Does(occupation)))
    }

    /// Занят ли кто-нибудь такой работой.
    #[cfg(test)]
    pub(crate) fn is_making(&self, action: &str) -> bool {
        let service = self.port.service(action);
        service.is_ok_and(|service| self.is_busy(service.occupation()))
    }

    /// Программа закрывается. Новых работ не берут, начатым велят остановиться, а недописанное каждая убирает сама.
    pub fn close(&mut self) {
        self.port.turn(Shift::Over);
        self.standing = None;
        self.row = None;
        self.lookout = None;
    }
}
