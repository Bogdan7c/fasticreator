//! Что такое служба: одно действие, один вид работы и расчёт под ним.
//!
//! Всё общее — номера, очередь, отмена, доля, падения, приём правки — делает ряд ([`super::row`]). Служба говорит только о своём:
//! что у неё просят ([`Craft::order`]), от чего зависит результат ([`Craft::inputs`]) и как его получить ([`Craft::make`]).
use super::underway::Underway;
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};
use document::editor::Batch;
use kernel::{Asked, Frozen, Host, NotMade, WhileInHand};
use model_store::Catalogue;
use operations::Access;
use protocol::{ActsOn, HistoryEffect, InputVersions, Priority, Refusal, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Map;

/// Чем занят поток, пока делает работу. Работы одного рода стоят в одной очереди и друг другу мешают, разных — нет: скачивание гигабайта
/// не должно держать разбор файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occupation {
    /// Короткая работа с файлом: прочитать, проверить, переложить.
    Files,
    /// Долгий разговор с сетью.
    Downloads,
    /// Сведение и разбор звука процессором.
    Sound,
    /// Нейросети. Сами сети считаются по очереди, одной на программу ([`Kit::neural`](crate::engine::ports::Kit::neural)), а здесь — сколько
    /// работ кормят её разом.
    Networks,
    /// Помощник в отдельном процессе: его ждут и слушают.
    Helpers,
}

impl Occupation {
    pub const ALL: [Self; 5] = [
        Self::Files,
        Self::Downloads,
        Self::Sound,
        Self::Networks,
        Self::Helpers,
    ];

    /// Имя потока.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Files => "works-files",
            Self::Downloads => "works-downloads",
            Self::Sound => "works-sound",
            Self::Networks => "works-networks",
            Self::Helpers => "works-helpers",
        }
    }
}

/// Как служба описана клиентам и ядру.
pub struct Described {
    /// Имя действия, оно же вид работы: «sound.balance».
    pub id: &'static str,
    pub summary: &'static str,
    pub occupation: Occupation,
    /// Права, без которых действие не начать. Той, что правит документ, нужно [`Right::EditDirectly`]: в своей ветке клиента его заменит
    /// меньшее. Файлы добавляет [`Craft::access`].
    pub rights: &'static [Right],
    pub acts_on: ActsOn,
    pub history: HistoryEffect,
    /// Что приходит в ответе вместе с номером работы: схемы полей.
    pub answer: Map<String, Value>,
    /// Свои причины отказа. Общие для всех работ ряд допишет сам.
    pub refusals: &'static [&'static str],
}

/// Кто просит и что для этого под рукой. Ни диска, ни видеокарты, ни готового с полок здесь нет, и это нарочно: заказчик ждёт номера
/// работы, а всё небыстрое делает [`Craft::make`], у которого есть [`Tools`](super::Tools).
pub struct Asking<'a> {
    pub asked: &'a Asked,
    /// Какие бывают модели. Скачаны ли они, знает только диск.
    pub models: &'a Catalogue,
    host: &'a Host,
}

impl<'a> Asking<'a> {
    pub(super) const fn new(asked: &'a Asked, models: &'a Catalogue, host: &'a Host) -> Self {
        Self {
            asked,
            models,
            host,
        }
    }

    /// Подтверждённый документ той ветки и того проекта, о которых просили. По нему и считают: вышедшее позже результата не касается.
    pub fn frozen(&self) -> Result<Frozen, Refusal> {
        self.host.frozen(self.asked.project, self.asked.variant)
    }
}

/// Просьба, которую служба поняла. Долгого в ней ещё ничего не делали.
pub struct Ordered<Errand> {
    pub errand: Errand,
    /// Документ, для которого считают. `None` — ни документа, ни проекта результат не касается: скачанная модель годится любому.
    pub about: Option<Frozen>,
    /// Что заказчику надо знать сразу.
    pub answer: Map<String, Value>,
    /// Ждут ли её. Готовое впрок уступает очередь тому, чего ждут.
    pub priority: Priority,
}

impl<Errand> Ordered<Errand> {
    /// Работа для этого документа, которой ждут.
    pub fn about(frozen: Frozen, errand: Errand) -> Self {
        Self {
            errand,
            about: Some(frozen),
            answer: Map::new(),
            priority: Priority::Interactive,
        }
    }
}

/// Собирает пакет готовой правки. Зовут её не один раз, поэтому собирать надо по документу из самого пакета.
pub type Commands = Box<dyn Fn(&mut Batch) -> Result<(), NotMade> + Send>;

/// Готовая правка: пакет, который выйдет одной записью истории от имени заказчика.
pub struct Edit {
    pub place: Place,
    pub while_in_hand: WhileInHand,
    /// Что ответить вместе с итогом: числа, а не слова. Версию ядро допишет само.
    pub told: Map<String, Value>,
    pub commands: Commands,
}

/// Чем кончился расчёт.
pub enum Made {
    /// Всё уже случилось вне документа, а это рассказ о том.
    Told(Map<String, Value>),
    Edit(Edit),
}

/// От чего зависит результат: имена и версии, «media:7» и 4.
pub struct Inputs(InputVersions);

impl Inputs {
    pub fn of(versions: impl IntoIterator<Item = (String, u64)>) -> Self {
        Self(versions.into_iter().collect())
    }

    /// Результат ни от чего в документе не зависит. Причину называют вслух: «входов нет» и «забыл назвать» с виду одно и то же, а второе
    /// кладёт на монтаж посчитанное по прежнему.
    pub fn none(why: &'static str) -> Self {
        let _ = why;
        Self(InputVersions::new())
    }

    pub(super) fn versions(self) -> InputVersions {
        self.0
    }
}

pub trait Craft: Send + Sync + 'static {
    /// Вход действия. Из этого же типа выводится схема, которую видят клиенты.
    type Input: DeserializeOwned + JsonSchema;
    /// Всё, что нужно расчёту, одним значением.
    type Errand: Send + Sync + 'static;

    fn described(&self) -> Described;

    /// Ветка, которую называет вход. `None` — та, которую показывает клиент.
    fn variant_of(&self, input: &Self::Input) -> Option<VariantId> {
        let _ = input;
        None
    }

    /// Файлы, на которые нужно право. Открывать их потом надо по настоящим путям: [`Asked::real`].
    fn access(&self, input: &Self::Input) -> Result<Vec<Access>, Refusal> {
        let _ = input;
        Ok(Vec::new())
    }

    /// Разбирает просьбу, находит в документе то, о чём она, и снимает всё, что понадобится расчёту. Отказывают здесь только в том, что видно
    /// сразу. Заказчик ждёт ответа, поэтому считать нельзя, а инструментов для этого [`Asking`] и не даёт. Окно не ждёт и этого: его просьбы
    /// составляют в стороне ([`super::Clerk`]).
    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<Ordered<Self::Errand>, Refusal>;

    /// Всё, от чего зависит результат: и в документе, и среди ответов других служб (`knowledge`). Зовут при заказе, по ходу дела и ещё раз
    /// перед приёмом. Хоть один вход стал другим, пропал или прибавился — работа кончается `outdated`, и не применяется ничего. Чего здесь
    /// нет, то менять можно, пока идёт расчёт. Умолчания у этого метода нет нарочно: [`Inputs::none`].
    fn inputs(&self, errand: &Self::Errand, document: &Project, knowledge: &Knowledge) -> Inputs;

    /// Сам расчёт, вместе с диском, видеокартой и планом монтажа. Зовут в потоке своего рода. Остановиться велят через [`Underway`], и что
    /// вернуть после этого, неважно.
    fn make(&self, errand: &Self::Errand, underway: &Underway<'_>) -> Result<Made, Refusal>;
}
