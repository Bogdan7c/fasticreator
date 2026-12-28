//! Дверь для чужих программ: раздел `[door]` файла настроек. Права и секреты лежат отдельно, в файле коннекторов.
use super::super::settings::ClientSettings;
use channel::{DoorLimits, Loopback, WebPlace};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

/// Свой адрес компьютера. Другого не бывает: снаружи к редактору не подключиться.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebAddress {
    #[default]
    #[serde(rename = "127.0.0.1")]
    V4,
    #[serde(rename = "::1")]
    V6,
}

impl From<WebAddress> for Loopback {
    fn from(address: WebAddress) -> Self {
        match address {
            WebAddress::V4 => Self::V4,
            WebAddress::V6 => Self::V6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DoorSettings {
    /// Пускать ли программы этого компьютера.
    pub local: bool,
    /// Пускать ли страницы браузера на этом компьютере.
    pub web: bool,
    pub web_address: WebAddress,
    /// Порт веб-канала. Ноль — любой свободный, но тогда странице его придётся узнавать каждый раз.
    pub web_port: u16,
    /// Где лежит файл локального канала, по которому его находят. Без ключа — личная папка запуска. В Windows папка обязана быть
    /// внутри личной (`%LOCALAPPDATA%`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// Подключений сразу, вместе с теми, кто ещё не представился.
    pub connections: u32,
    /// Сколько из них могут представляться одновременно.
    pub strangers: u32,
    /// За сколько секунд подключившийся обязан представиться.
    pub greeting_seconds: u32,
    /// Сколько секунд ждать продолжения начатого сообщения и того, кто не читает ответов.
    pub stalled_seconds: u32,
    /// Сколько секунд веб-клиент может молчать, прежде чем проверить, на связи ли он.
    pub silence_seconds: u32,
    /// На сколько минут разрешает средняя кнопка плашки с просьбой.
    pub allow_minutes: u32,
}

impl Default for DoorSettings {
    fn default() -> Self {
        Self {
            local: false,
            web: false,
            web_address: WebAddress::default(),
            web_port: 47_810,
            folder: None,
            connections: 64,
            strangers: 16,
            greeting_seconds: 10,
            stalled_seconds: 20,
            silence_seconds: 30,
            allow_minutes: 60,
        }
    }
}

impl DoorSettings {
    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Открыт ли хоть один канал по желанию человека.
    pub const fn lets_someone_in(&self) -> bool {
        self.local || self.web
    }

    pub fn allow_for(&self) -> Duration {
        Duration::from_secs(u64::from(self.allow_minutes.clamp(1, 24 * 60)) * 60)
    }

    pub(super) fn web_place(&self) -> WebPlace {
        WebPlace {
            address: self.web_address.into(),
            port: self.web_port,
        }
    }

    /// Пределы двери. Числа за краем из файла встают на край. Размер сообщения и число просьб — общие для всех клиентов.
    pub(super) fn limits(&self, clients: &ClientSettings) -> DoorLimits {
        let session = clients.of_session();
        let count = |number: u32, most: u32| number.clamp(1, most) as usize;
        let seconds = |number: u32| Duration::from_secs(number.clamp(1, 3_600).into());
        DoorLimits {
            largest_message_bytes: usize::try_from(session.largest_message_bytes)
                .unwrap_or(usize::MAX),
            requests_at_once: session.requests_at_once as usize,
            connections: count(self.connections, 1_024),
            strangers: count(self.strangers, 256),
            greet_within: seconds(self.greeting_seconds),
            stalled_after: seconds(self.stalled_seconds),
            silence: seconds(self.silence_seconds),
        }
    }
}
