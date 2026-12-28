//! Сессия ядра внутри программы: из чего её собирают и кто следит за её сроками.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `settings` | Раздел `[clients]` файла настроек: сколько чего держать для окна и чужих клиентов |
//! | `keeper` | Потоки, которые ждут новостей и сроков вместо окна |
//! | [`project`] | Файл проекта для чужих программ: сохранить, открыть, начать новый |
//! | [`door`] | Дверь: каналы, коннекторы, их права и секреты |
//!
//! Документом владеет сессия. Окно — такой же её клиент, как и любой другой: [`crate::app`] держит связь владельца.
pub mod door;
mod keeper;
pub mod project;
mod settings;
#[cfg(test)]
mod tests;

pub use keeper::Keeper;
pub use settings::ClientSettings;

#[cfg(test)]
use crate::model::project::Project;
use crate::{editor::HistoryLimits, identity::SystemIdentities, model::identity::IdentitySource};
use kernel::{
    Actions, Arrival, DiskFiles, Host, Joined, NothingHere, Opened, Ports, Session, Settings,
    Standing, SystemClock,
};
use project::ProjectActions;
#[cfg(test)]
use project::ProjectHome;
use protocol::{ClientKind, ClientName, Greeting, Refusal, RequestId, SessionId, Subscribe, Topic};
use std::sync::Arc;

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
    start(Opened::new(document), limits, history, Arc::new(actions))
}

/// Заводит сессию. `actions` — что программа умеет делать с файлом проекта.
pub fn start(
    opened: Opened,
    limits: &ClientSettings,
    history: HistoryLimits,
    actions: Arc<ProjectActions>,
) -> anyhow::Result<Host> {
    let settings = Settings {
        hub: limits.of_clients(),
        session: limits.of_session(),
        history,
    };
    // Личность запуска: по ней вернувшийся клиент узнаёт, то ли это ядро, что помнит его просьбы.
    let run = SystemIdentities.fresh().to_string();
    let name = SessionId::new(run).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let ports = Ports {
        clock: Arc::new(SystemClock::started_now()),
        files: Arc::new(DiskFiles),
        identities: Arc::new(SystemIdentities),
        actions: Arc::clone(&actions) as Arc<dyn Actions>,
        // Кадры и звук чужим программам пока считать некому: движок служит одному окну.
        resources: Arc::new(NothingHere),
        readings: Arc::new(NothingHere),
    };
    let host = Host::open_session(name, opened, settings, ports).map_err(told)?;
    actions.serve(&host);
    Ok(host)
}

/// Подключает окно владельца и просит рассказывать ему о переменах в документе.
pub fn connect_window(session: &Session) -> anyhow::Result<Joined> {
    connect_owner(
        session,
        WINDOW_NAME,
        ClientKind::Window,
        vec![Topic::Document],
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
    anyhow::anyhow!("ядро отказало: {:?} {:?}", refusal.code, refusal.reason)
}
