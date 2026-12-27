//! Сессия одного проекта: документ, его клиенты и всё, что между ними происходит, под одним коротким замком.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`lock`] | Замок, уборка после него и защита от чужих падений |
//! | [`state`] | Что лежит под замком |
//! | [`package`] | Правка: повтор, права, подготовка снаружи, выпуск, новость, память |
//! | [`history`] | Отмена и повтор |
//! | [`gestures`] | Живая правка под рукой |
//! | [`reads`] | Чтения по снимку |
//! | [`actions`] | Действия вне документа и ресурсы на время |
//! | [`disputes`] | Спор словами клиента |
//! | [`wire`] | Вход чужого клиента |
//! | [`sent`] | Присланный пакет команд |
//! | [`waiting`] | Просьбы, которым не хватило ответов служб |
//! | [`typed`] | Вход своего кода, без перевода в текст |
//! | [`host`] | Рукоятка самой программы: проект, файлы, службы, сторож |
//! | [`ports`] | Что сессия просит у программы |
//! | [`chores`] | Дела, которые правка оставляет после себя |
//!
//! Входа два, а путь один: адаптеры отличаются только разбором просьбы и видом ответа.
mod actions;
mod chores;
mod disputes;
mod gestures;
mod history;
mod host;
mod lock;
mod package;
mod ports;
mod reads;
mod sent;
mod state;
#[cfg(test)]
mod tests;
mod typed;
mod waiting;
mod wire;

pub use host::{Host, Opened, ProjectTurn, Settings};
pub use lock::LockCost;
pub use ports::{Acted, Actions, Asked, NothingHere, Ports, Resources, Supply};
pub use reads::View;
pub use typed::{Frame, Once, Package, Refused};
pub use wire::Joined;

use crate::{operations::Fingerprint, reasons};
use lock::Lock;
use protocol::{Capability, Refusal, RefusalCode, VariantId};
use std::sync::{Arc, OnceLock};

/// Рукоятка сессии: копия стоит одного указателя, и держать её может любой поток. Кто ею пользуется, решает [`Link`]
/// (crate::Link), который выдают при подключении.
#[derive(Clone)]
pub struct Session(Arc<Shared>);

struct Shared {
    lock: Lock,
    ports: Ports,
    /// Всё, что можно попросить, и отпечаток списка. Собирают один раз, при первой нужде: схемы не меняются.
    capabilities: OnceLock<Known>,
}

struct Known {
    /// Язык правок и чтений, а за ним действия.
    all: Vec<Capability>,
    /// Сколько первых принадлежит языку и самой сессии.
    own: usize,
    print: String,
}

/// Главный вариант проекта. Пока он один; остальные придут вместе с ветками.
const MAIN: VariantId = VariantId(1);

/// Начало имён, которые сессия даёт операциям без имени.
const OWN_OPERATIONS: &str = "kernel";

fn check_variant(variant: VariantId) -> Result<(), Refusal> {
    if variant == MAIN {
        return Ok(());
    }
    Err(Refusal::new(RefusalCode::NotFound)
        .because(reasons::VARIANT_NOT_FOUND)
        .in_field("variant")
        .with("variant", variant.0))
}

impl Session {
    fn known(&self) -> &Known {
        self.0.capabilities.get_or_init(|| {
            let mut all = operations::capabilities();
            all.extend(actions::own_actions());
            let own = all.len();
            // Список действий даёт программа. Упала — действий нет, а документ открыт.
            all.extend(lock::shielded(|| self.0.ports.actions.list()).unwrap_or_default());
            let printed = serde_json::to_value(&all).unwrap_or_default();
            let print = format!("{:?}", Fingerprint::of_typed(&printed));
            Known { all, own, print }
        })
    }

    /// Всё, что можно попросить у этой сессии, и отпечаток списка.
    pub fn capabilities(&self) -> (&[Capability], &str) {
        let known = self.known();
        (&known.all, &known.print)
    }

    /// Действия, которые умеет программа.
    fn actions(&self) -> &[Capability] {
        let known = self.known();
        &known.all[known.own..]
    }
}
