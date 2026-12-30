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
//! | [`clerk`] | Просьбы окна: их составляют не в его потоке |
//! | [`tools`] | Чем службы работают |
//! | [`drafts`] | Готовые файлы, которые ждут своего места |
//! | [`known_models`] | Какие модели скачаны: память, из-за которой на диск не ходит никто, кроме службы |
//! | [`attention`] | Можно ли сейчас занимать видеокарту |
//! | [`balance`] | `sound.balance`: громкости дорожек и всего ролика |
//! | [`models`] | `models.fetch` и чтение `models.list` |
//! | [`relink`] | `media.source.relink`: другой файл на место потерянного |
pub mod attention;
pub mod balance;
mod clerk;
mod craft;
mod crew;
mod drafts;
#[cfg(test)]
pub mod fake;
mod known_models;
pub mod models;
pub mod relink;
mod row;
mod service;
#[cfg(test)]
mod tests;
mod tools;
mod underway;

pub use clerk::{Clerk, Ticket};
pub use crew::Patience;
pub use known_models::{KnownModels, ModelShelf};
pub use row::{AtOnce, Staff};
#[cfg(test)]
pub use tools::Examined;
pub use tools::{Examine, Heard, Tools, examine_files};

use craft::Asking;
use crew::Crew;
use kernel::{Acted, Actions, Asked, Host, Reading, ReadingAsked, Readings, reasons};
use known_models::Lookout;
use protocol::{Capability, Refusal, RefusalCode, Value, VariantId};
use row::{Row, without_hands};
use service::{Of, Service};
use std::sync::{Arc, Mutex, PoisonError};

/// Все службы. Новая — модуль рядом и строка здесь.
fn all() -> Vec<Arc<dyn Service>> {
    vec![
        Arc::new(Of(balance::Balance)),
        Arc::new(Of(models::Fetch::default())),
        Arc::new(Of(relink::Relink)),
    ]
}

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
    tools: Tools,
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

impl Actions for WorksPort {
    fn list(&self) -> Vec<Capability> {
        let services = self.services.iter();
        services.map(|(capability, _)| capability.clone()).collect()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        let shift = self.shift.lock();
        let shift = shift.unwrap_or_else(PoisonError::into_inner).clone();
        let (code, reason) = match shift {
            Shift::Working(crew) if crew.serves(self.service(action)?.occupation()) => {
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

    /// Служба идёт на диск сама, в своём потоке: [`underway::Underway::enter`].
    fn names_files_later(&self, action: &str) -> bool {
        self.service(action).is_ok()
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        let asking = Asking::new(asked, self.tools.models.known().catalogue());
        let order = self.service(action)?.order(input, &asking)?;
        Ok(Acted::Ordered(Box::new(order)))
    }
}

impl Readings for WorksPort {
    fn list(&self) -> Vec<Capability> {
        vec![models::listed()]
    }

    fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: models::list(&self.tools.models),
            next: None,
        })
    }
}

/// Службы программы: порт для ядра и ряд, который работает.
pub struct Works {
    pub(super) port: Arc<WorksPort>,
    row: Option<Row>,
    /// Кто смотрит, какие модели скачаны.
    lookout: Option<Lookout>,
}

impl Works {
    pub fn new(tools: Tools) -> Self {
        Self::of(all(), tools)
    }

    fn of(services: Vec<Arc<dyn Service>>, tools: Tools) -> Self {
        let services = services.into_iter();
        Self {
            lookout: Some(Lookout::start(&tools.models)),
            port: Arc::new(WorksPort {
                services: services.map(|own| (own.capability(), own)).collect(),
                tools,
                shift: Mutex::new(Shift::NotStarted),
            }),
            row: None,
        }
    }

    pub(super) fn tools(&self) -> &Tools {
        &self.port.tools
    }

    /// Начинает работать.
    pub fn start(&mut self, host: &Host, staff: &Staff) -> std::io::Result<()> {
        let services = self.port.services.iter();
        let services = services.map(|(_, own)| Arc::clone(own)).collect();
        let row = Row::start(host, services, self.tools().clone(), staff)?;
        self.port.turn(Shift::Working(Arc::clone(row.crew())));
        self.row = Some(row);
        Ok(())
    }

    /// Занят ли хоть один поток этого рода.
    #[cfg(test)]
    fn is_busy(&self, occupation: craft::Occupation) -> bool {
        let row = self.row.as_ref();
        row.is_some_and(|row| row.crew().is_busy(occupation))
    }

    /// Программа закрывается. Новых работ не берут, начатым велят остановиться, а недописанное каждая убирает сама.
    pub fn close(&mut self) {
        self.port.turn(Shift::Over);
        self.row = None;
        self.lookout = None;
    }
}
