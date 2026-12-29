//! Что такое служба: одно действие, один вид работы и расчёт под ним.
//!
//! Всё общее — номера, очередь, отмена, доля, падения, приём правки — делает ряд ([`super::row`]). Служба говорит только о своём:
//! что у неё просят ([`Craft::order`]), от чего зависит результат ([`Craft::inputs`]) и как его получить ([`Craft::make`]).
use super::{tools::Tools, underway::Underway};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};
use document::editor::Batch;
use kernel::{Asked, Frozen, Host, NotMade, WhileInHand};
use operations::Access;
use protocol::{ActsOn, HistoryEffect, InputVersions, Refusal, Right, Value, VariantId};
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

/// Кто просит и что для этого под рукой.
pub struct Asking<'a> {
    pub asked: &'a Asked,
    pub host: &'a Host,
    pub tools: &'a Tools,
}

impl Asking<'_> {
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
}

impl<Errand> Ordered<Errand> {
    /// Работа для этого документа.
    pub fn about(frozen: Frozen, errand: Errand) -> Self {
        Self {
            errand,
            about: Some(frozen),
            answer: Map::new(),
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

    /// Разбирает просьбу и снимает всё, что понадобится. Зовут в потоке клиента, и клиентом бывает окно: ни диска, ни видеокарты.
    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<Ordered<Self::Errand>, Refusal>;

    /// Версии того, от чего зависит результат, по именам: «media:7». Зовут при заказе и ещё раз перед приёмом: разошлись — работа
    /// кончается `outdated`, и не применяется ничего. Чего здесь нет, то менять можно, пока идёт расчёт.
    fn inputs(
        &self,
        errand: &Self::Errand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> InputVersions {
        let (_, _, _) = (errand, document, knowledge);
        InputVersions::new()
    }

    /// Сам расчёт. Зовут в потоке своего рода. Остановиться велят через [`Underway`], и что вернуть после этого, неважно.
    fn make(&self, errand: &Self::Errand, underway: &Underway<'_>) -> Result<Made, Refusal>;
}
