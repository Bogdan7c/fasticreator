//! Чем подключение доказывает, чьё оно.
use protocol::{BadSecret, ConnectorId, Knock, OutOfRange, Secret};

#[derive(Clone, Debug)]
pub enum Entrance {
    /// Секретом коннектора, который владелец завёл в настройках редактора.
    Knock(Knock),
    /// Ничем: за клиента ручается тот, кто дал канал. Так говорят со службой, которую запустили сами, и внутри программы.
    Vouched,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BadEntrance {
    #[error("the connector: {0}")]
    Connector(#[from] OutOfRange),
    #[error("the secret: {0}")]
    Secret(#[from] BadSecret),
}

impl Entrance {
    pub fn knock(connector: &str, secret: &str) -> Result<Self, BadEntrance> {
        Ok(Self::Knock(Knock {
            connector: ConnectorId::new(connector)?,
            secret: Secret::new(secret)?,
        }))
    }
}
