//! Сессия одного проекта: документ, его клиенты и всё, что между ними происходит, под одним коротким замком.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`lock`] | Замок, уборка после него и защита от чужих падений |
//! | [`state`] | Что лежит под замком |
//! | [`package`] | Правка: повтор, права, подготовка снаружи, выпуск, новость, память |
//! | [`history`] | Отмена и повтор |
//! | [`files`] | Файлы, которые называет просьба, и права на них |
//! | [`gestures`], [`hands`], [`commits`] | Живая правка под рукой: проба, чей это жест и как его подтверждают |
//! | [`reads`] | Чтения по снимку |
//! | [`actions`] | Действия вне документа и ресурсы на время |
//! | [`disputes`] | Спор словами клиента |
//! | [`wire`] | Вход чужого клиента: подключение и разбор просьбы |
//! | [`sent`] | Присланная правка, отмена, жест и действие |
//! | [`waiting`] | Просьбы, которым не хватило ответов служб |
//! | [`typed`] | Вход своего кода, без перевода в текст |
//! | [`host`] | Рукоятка самой программы: проект, файлы, службы, сторож |
//! | [`ports`] | Что сессия просит у программы |
//! | [`chores`] | Дела, которые правка оставляет после себя |
//!
//! Входа два, а путь один: адаптеры отличаются только разбором просьбы и видом ответа.
mod actions;
mod chores;
mod commits;
mod disputes;
mod files;
mod gestures;
mod hands;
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

pub use actions::{Piece, own_actions};
pub use files::AllowedFile;
pub use host::{Host, Learned, MayLose, NoEdits, Opened, ProjectTurn, Settings, WeakHost};
pub use lock::{LockCost, is_under_lock};
pub use ports::{
    Acted, Actions, Asked, LentBytes, NothingHere, Ports, Prepared, Reading, ReadingAsked,
    Readings, Resources, Supply, Wanted,
};
pub use reads::{Frozen, View};
pub use typed::{Frame, Once, OnceKey, Package, Refused};
pub use wire::Joined;

use crate::{operations::Fingerprint, reasons};
use lock::Lock;
use protocol::{Capability, OperationId, Refusal, RefusalCode, VariantId};
use std::{
    ops::Range,
    sync::{
        Arc, LazyLock, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

/// Рукоятка сессии: копия стоит одного указателя, и держать её может любой поток. Кто ею пользуется, решает [`Link`]
/// (crate::Link), который выдают при подключении.
#[derive(Clone)]
pub struct Session(Arc<Shared>);

struct Shared {
    lock: Lock,
    ports: Ports,
    /// Всё, что можно попросить, и отпечаток списка. Собирают один раз, при первой нужде: схемы не меняются.
    capabilities: OnceLock<Known>,
    /// Сколько операций без имени сессия уже назвала.
    names_given: AtomicU64,
}

struct Known {
    /// Язык правок и чтений, а за ним то, что умеет программа: действия, ресурсы и её чтения.
    all: Vec<Capability>,
    /// Где в этом списке кто.
    actions: Range<usize>,
    resources: Range<usize>,
    readings: Range<usize>,
    print: String,
}

/// Язык правок и чтений вместе с действиями самой сессии. У всех сессий программы он один, и описывать его для каждой заново
/// незачем: схем в нём сотни.
static LANGUAGE: LazyLock<(Vec<Capability>, Fingerprint)> = LazyLock::new(|| {
    let mut all = operations::capabilities();
    all.extend(actions::own_actions());
    let print = print_of(&all);
    (all, print)
});

fn print_of(list: &[Capability]) -> Fingerprint {
    Fingerprint::of_typed(&serde_json::to_value(list).unwrap_or_default())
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
    /// Имя операции, которую клиент не назвал: по нему её отменяют и находят в журнале.
    fn name_an_operation(&self) -> Result<OperationId, Refusal> {
        let given = self.0.names_given.fetch_add(1, Ordering::Relaxed) + 1;
        let name = OperationId::new(format!("{OWN_OPERATIONS}:{given}"));
        name.map_err(|_| Refusal::new(RefusalCode::Failed))
    }

    fn known(&self) -> &Known {
        self.0.capabilities.get_or_init(|| {
            let (language, print_of_language) = &*LANGUAGE;
            let mut all = language.clone();
            // Свои списки даёт программа. Упала — такого у неё нет, а документ открыт и язык правок на месте
            // (`a_crash_of_the_list_leaves_the_language`). Молча падение не проходит, хотя здесь его и не видно: `shielded`
            // пишет в журнал событие `commands.crashed`, а слова паники уходят в поток ошибок.
            let mut add = |list: Vec<Capability>| {
                let from = all.len();
                all.extend(list);
                from..all.len()
            };
            let ports = &self.0.ports;
            let actions = add(lock::shielded(|| ports.actions.list()).unwrap_or_default());
            let resources = add(lock::shielded(|| ports.resources.list()).unwrap_or_default());
            let readings = add(lock::shielded(|| ports.readings.list()).unwrap_or_default());
            let print = print_of(&all[language.len()..]);
            let print = Fingerprint::of_typed(&(print_of_language, print));
            Known {
                all,
                actions,
                resources,
                readings,
                print: format!("{print:?}"),
            }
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
        &known.all[known.actions.clone()]
    }

    fn resources(&self) -> &[Capability] {
        let known = self.known();
        &known.all[known.resources.clone()]
    }

    /// Чтения, на которые отвечает программа, а не документ.
    fn readings(&self) -> &[Capability] {
        let known = self.known();
        &known.all[known.readings.clone()]
    }
}
