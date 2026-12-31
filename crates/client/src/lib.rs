//! Библиотека для программ, которые работают с открытым проектом Fasticreator рядом с человеком.
//!
//! ```no_run
//! use client::{Client, Entrance, Local, Settings, protocol::*};
//! use serde_json::json;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let entrance = Entrance::knock("captions", &std::env::var("FASTICREATOR_SECRET")?)?;
//! let client = Client::connect(Local::newest()?, entrance, Settings::named("Caption helper")?)?;
//!
//! let place = Place::root(VariantId(1));
//! let now = client.situation()?;
//! let receipt = client
//!     .edit(place, now.revision)
//!     .command("marker.add", json!({ "at": "1.5s" }))
//!     .send()?;
//! println!("version {}", receipt.revision);
//! # Ok(())
//! # }
//! ```
//!
//! Рукоятка [`Client`] блокирующая: каждый вызов ждёт ответа. Копия стоит указателя, и просить могут несколько потоков сразу;
//! исполняет их ядро по порядку. О редакторе библиотека знает одно — язык сообщений ([`protocol`]).
//!
//! **Обрывы.** Связь возвращается сама, на прежнее место ([`Settings::reconnect_for`]). Просьба, на которую не успели
//! ответить, уходит ещё раз с тем же ключом, поэтому применяется один раз. Ядро нас уже не помнит — ответ
//! [`Error::OutcomeUnknown`]: состояние надо перечитать.
//!
//! **Молчаливых отказов нет.** Отказ ядра приходит целиком ([`Error::Refused`]), выброшенные события — разрывом
//! ([`News::Gap`]).
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`line`] | Граница с каналом: внутри программы, сокет, stdin и stdout, WebSocket |
//! | `link` | Живая связь: приветствие, ответы по номерам, возвращение, очередь новостей |
//! | `reading`, `editing`, `gesture`, `acting`, `lease`, `media`, `variants`, `window` | О чём можно попросить |
//! | `patience` | Ответы «позже» и «владелец решает» |
#![forbid(unsafe_code)]

mod acting;
mod editing;
mod entrance;
mod error;
mod gesture;
mod keys;
mod lease;
pub mod line;
mod link;
mod media;
mod patience;
mod reading;
mod settings;
mod variants;
mod window;

pub use acting::{Ordered, OrderedAll};
pub use editing::Edit;
pub use entrance::{BadEntrance, Entrance};
pub use error::Error;
pub use gesture::Gesture;
pub use lease::Leased;
pub use line::{Dial, Launch, Line, Local, Web, over_channels};
pub use link::{News, Return, Subscription};
pub use media::{Picture, Sound};
pub use protocol;
pub use reading::{Capabilities, Pages};
pub use settings::{OwnerDecides, Settings};

use link::Link;
use protocol::{ClientId, Resume, Welcome};
use std::sync::Arc;

/// Подключение к редактору. Последняя копия закрывает его.
#[derive(Clone)]
pub struct Client {
    link: Link,
    keys: Arc<keys::Keys>,
}

impl Client {
    /// Подключается и представляется. Дальше связь держится сама.
    pub fn connect(
        dial: impl Dial + 'static,
        entrance: Entrance,
        settings: Settings,
    ) -> Result<Self, Error> {
        Ok(Self {
            link: Link::establish(Box::new(dial), entrance, settings)?,
            keys: Arc::default(),
        })
    }

    /// Чем ядро ответило на приветствие в последний раз: номер клиента, проект, права и пределы.
    pub fn welcome(&self) -> Welcome {
        self.link.welcome()
    }

    pub fn id(&self) -> ClientId {
        self.welcome().client
    }

    /// Прежнее место. С ним программа вернётся и после собственного перезапуска: [`Settings::resume`].
    pub fn place(&self) -> Resume {
        let welcome = self.welcome();
        Resume {
            session: welcome.session,
            client: welcome.client,
        }
    }

    /// Заканчивает разговор. Остальные копии после этого получают [`Error::Closed`].
    pub fn close(&self) {
        self.link.close();
    }
}
