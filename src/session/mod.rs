//! Сессия ядра внутри программы: из чего её собирают и кто следит за её сроками.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `settings` | Раздел `[clients]` файла настроек: сколько чего держать для окна и чужих клиентов |
//! | `keeper` | Потоки, которые ждут новостей и сроков вместо окна |
//! | `engine_ports` | Движок для клиентов: кадры, звук, экспорт и диагностика |
//! | [`works`] | Образец службы: заказ, ряд, приём и всё, что у них общее |
//! | [`services`] | Сами службы: что считают и готовят в стороне по просьбе человека или чужой программы |
//! | [`project`] | Файл проекта для чужих программ: сохранить, открыть, начать новый |
//! | [`window`] | Окно для чужих программ: что в нём выбрано и играет, и просьбы к нему |
//! | [`door`] | Дверь: каналы, коннекторы, их права и секреты |
//! | [`described`] | Описание того, что программа умеет, для `docs/core/program.json` |
//!
//! Документом владеет сессия. Окно — такой же её клиент, как и любой другой: [`crate::app`] держит связь владельца.
pub mod described;
pub mod door;
mod engine_ports;
mod keeper;
pub mod project;
#[cfg(test)]
mod reach_tests;
pub mod screen;
pub mod services;
mod settings;
#[cfg(test)]
mod tests;
pub mod window;
pub mod works;

pub use engine_ports::EnginePorts;
pub use keeper::Keeper;
pub use settings::ClientSettings;

#[cfg(test)]
use crate::model::project::Project;
use crate::{
    editor::HistoryLimits,
    engine::ports::Findings,
    identity::{SystemIdentities, random_count_start},
    model::identity::IdentitySource,
    shelves::ShelvesPort,
    workspace::SettingsPort,
};
use engine_ports::{AllActions, AllReadings};
use kernel::{
    Actions, Arrival, DiskFiles, Host, Joined, Opened, Ports, Readings, Session, Settings,
    Standing, SystemClock,
};
use project::ProjectActions;
#[cfg(test)]
use project::ProjectHome;
use protocol::{
    ClientKind, ClientName, EventNumber, Greeting, Refusal, RequestId, Revision, SessionId,
    Subscribe, Topic,
};
use screen::ScreenPort;
use std::sync::Arc;
use window::WindowPort;

/// Как окно представляется ядру: это имя владелец видит среди подключённых.
const WINDOW_NAME: &str = "Fasticreator";

/// Заводит сессию с новым проектом, который не умеет ни сохраняться, ни меняться на другой по просьбе чужой программы.
#[cfg(test)]
pub fn open(
    document: Project,
    limits: &ClientSettings,
    history: HistoryLimits,
) -> anyhow::Result<Host> {
    let errands = Arc::<project::Errands>::default();
    let actions = ProjectActions::new(ProjectHome::default(), errands);
    let engine = EnginePorts::absent(works::fake::settings())?;
    start(
        Opened::new(document),
        limits,
        history,
        Arc::new(actions),
        &engine,
        ProgramPorts::default(),
    )
}

/// Порты, о содержимом которых сессия не знает: их приносит программа.
#[derive(Default)]
pub struct ProgramPorts {
    actions: Vec<Arc<dyn Actions>>,
    readings: Vec<Arc<dyn Readings>>,
}

impl ProgramPorts {
    /// Всё, что окно добавляет к движку и проекту. Этим же списком описывают программу (`described`), поэтому новый порт
    /// заводят здесь: мимо описания он не пройдёт.
    pub fn of_window(
        settings: SettingsPort,
        shelves: ShelvesPort,
        window: WindowPort,
        screen: ScreenPort,
    ) -> Self {
        Self::of(Arc::new(settings))
            .and(Arc::new(shelves))
            .and(Arc::new(window))
            .and_told_by(Arc::new(screen))
    }

    /// Порт, который и отвечает на чтения, и исполняет действия.
    pub fn of<Port: Actions + Readings + 'static>(port: Arc<Port>) -> Self {
        Self {
            actions: vec![port.clone()],
            readings: vec![port],
        }
    }

    /// И ещё один такой порт.
    #[must_use]
    pub fn and<Port: Actions + Readings + 'static>(mut self, port: Arc<Port>) -> Self {
        self.actions.push(port.clone());
        self.readings.push(port);
        self
    }

    /// И порт, который только рассказывает.
    #[must_use]
    pub fn and_told_by(mut self, port: Arc<dyn Readings>) -> Self {
        self.readings.push(port);
        self
    }
}

/// Заводит сессию. `actions` — что программа умеет делать с файлом проекта, `engine` — чем она считает, `program` — всё прочее.
pub fn start(
    opened: Opened,
    limits: &ClientSettings,
    history: HistoryLimits,
    actions: Arc<ProjectActions>,
    engine: &EnginePorts,
    program: ProgramPorts,
) -> anyhow::Result<Host> {
    let settings = Settings {
        hub: limits.of_clients(),
        session: limits.of_session(),
        history,
        events_from: EventNumber(random_count_start()),
        revisions_from: Revision(random_count_start()),
        handles_from: random_count_start(),
    };
    // Личность запуска: по ней вернувшийся клиент узнаёт, то ли это ядро, что помнит его просьбы.
    let run = SystemIdentities.fresh().to_string();
    let name = SessionId::new(run).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let works = Arc::clone(&engine.works.port);
    let mut all_actions: Vec<Arc<dyn Actions>> = vec![
        actions.clone(),
        engine.exports.clone(),
        engine.diagnostics.clone(),
        works.clone(),
    ];
    all_actions.extend(program.actions);
    let mut all_readings: Vec<Arc<dyn Readings>> = vec![
        engine.diagnostics.clone(),
        engine.resources.clone(),
        engine.exports.clone(),
        Arc::new(Findings::beside(engine.ahead().effects.clone())),
        works,
    ];
    all_readings.extend(program.readings);
    let ports = Ports {
        clock: Arc::new(SystemClock::started_now()),
        files: Arc::new(DiskFiles),
        identities: Arc::new(SystemIdentities),
        actions: Arc::new(AllActions::of(all_actions)),
        resources: engine.resources.clone(),
        readings: Arc::new(AllReadings::of(all_readings)),
    };
    let host = Host::open_session(name, opened, settings, ports).map_err(told)?;
    actions.serve(&host);
    engine.serve(&host);
    Ok(host)
}

/// Подключает окно владельца и просит рассказывать ему о переменах в документе и о работах: ход той, что заказали из окна, оно рисует.
pub fn connect_window(session: &Session) -> anyhow::Result<Joined> {
    connect_owner(
        session,
        WINDOW_NAME,
        ClientKind::Window,
        vec![Topic::Document, Topic::Jobs],
    )
}

/// Подключает самого владельца: его окно или часть программы, которая действует от его имени.
fn connect_owner(
    session: &Session,
    name: &str,
    kind: ClientKind,
    topics: Vec<Topic>,
) -> anyhow::Result<Joined> {
    let name = ClientName::new(name).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let joined = session
        .connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name,
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Owner,
            kind,
            deliveries: Vec::new(),
        })
        .map_err(told)?;
    let subscribe = protocol::Request::Subscribe(Subscribe {
        topics,
        after: None,
    });
    match session.handle(joined.link, RequestId(0), subscribe) {
        protocol::ServerMessage::Refused { refusal, .. } => Err(told(refusal)),
        _ => Ok(joined),
    }
}

/// Отказ ядра словами журнала запуска. Окна ещё нет, и показать его человеку негде.
fn told(refusal: Refusal) -> anyhow::Error {
    let Refusal {
        code,
        reason,
        details,
        ..
    } = refusal;
    anyhow::anyhow!("ядро отказало: {code:?} {reason:?} {details:?}")
}
