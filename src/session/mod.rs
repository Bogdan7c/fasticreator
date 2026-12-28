//! Сессия ядра внутри программы: из чего её собирают и кто следит за её сроками.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `settings` | Раздел `[clients]` файла настроек: сколько чего держать для окна и чужих клиентов |
//! | `keeper` | Потоки, которые ждут новостей и сроков вместо окна |
//!
//! Документом владеет сессия. Окно — такой же её клиент, как и любой другой: [`crate::app`] держит связь владельца.
mod keeper;
mod settings;
#[cfg(test)]
mod tests;

pub use keeper::Keeper;
pub use settings::ClientSettings;

use crate::{
    editor::{DocumentOrigin, HistoryLimits},
    identity::SystemIdentities,
    model::{identity::IdentitySource, project::Project},
};
use kernel::{
    Arrival, DiskFiles, Host, Joined, NothingHere, Opened, Ports, Session, Settings, Standing,
    SystemClock,
};
use protocol::{ClientKind, ClientName, Greeting, Refusal, RequestId, SessionId, Subscribe, Topic};
use std::sync::Arc;

/// Как окно представляется ядру: это имя владелец видит среди подключённых.
const WINDOW_NAME: &str = "Fasticreator";

/// Заводит сессию с новым проектом.
pub fn open(
    document: Project,
    limits: &ClientSettings,
    history: HistoryLimits,
) -> anyhow::Result<Host> {
    let opened = Opened {
        document,
        origin: DocumentOrigin::New,
    };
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
        // Действия и кадры чужим клиентам отдаст программа, когда у них появится дверь.
        actions: Arc::new(NothingHere),
        resources: Arc::new(NothingHere),
    };
    Host::open_session(name, opened, settings, ports).map_err(told)
}

/// Подключает окно владельца и просит рассказывать ему о переменах в документе.
pub fn connect_window(session: &Session) -> anyhow::Result<Joined> {
    let name = ClientName::new(WINDOW_NAME).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let joined = session
        .connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name,
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Owner,
            kind: ClientKind::Window,
            deliveries: Vec::new(),
        })
        .map_err(told)?;
    let topics = vec![Topic::Document];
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
