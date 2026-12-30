//! Что такое служба: одно действие, один вид работы и расчёт под ним.
//!
//! Всё общее — номера, очередь, отмена, доля, падения, приём правки — делает ряд ([`super::row`]). Служба говорит только о своём:
//! что у неё просят ([`Craft::order`]), от чего зависит результат ([`Craft::inputs`]) и как его получить ([`Craft::make`]).
use super::{drafts::Draft, underway::Underway};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};
use document::editor::Batch;
use kernel::{Asked, Frozen, NotMade, WhileInHand, reasons};
use model_store::Catalogue;
use protocol::{
    ActsOn, HistoryEffect, InputVersions, Priority, Refusal, RefusalCode, Right, Value, VariantId,
};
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
    /// меньшее. Той, что откроет названный заказчиком файл, — [`Right::ReadFiles`]: на который именно, сверят, когда она до него дойдёт
    /// ([`Underway::enter`]).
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
    /// Какие бывают модели.
    pub models: &'a Catalogue,
}

impl<'a> Asking<'a> {
    pub(super) const fn new(asked: &'a Asked, models: &'a Catalogue) -> Self {
        Self { asked, models }
    }

    /// Документ той ветки, о которой просили, каким он был в миг просьбы. По нему и считают: вышедшее позже — уже перемена входа. Нет его только
    /// у службы, которой до веток нет дела ([`ActsOn::Whole`]).
    pub fn frozen(&self) -> Result<Frozen, Refusal> {
        let frozen = self.asked.frozen.clone();
        frozen.ok_or_else(|| Refusal::new(RefusalCode::Failed).because(reasons::CRASHED))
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

/// Рассказывает о документе, каким он выйдет: числа и номера, а не слова.
pub type Told = Box<dyn Fn(&Project) -> Map<String, Value> + Send>;

/// Последний взгляд перед тем, как правка выйдет. Здесь ещё можно сходить на диск: под замком ядра и рядом с ним уже нельзя.
pub type LastLook = Box<dyn Fn() -> Result<(), Refusal> + Send>;

/// Готовая правка: пакет, который выйдет одной записью истории от имени заказчика.
pub struct Edit {
    pub place: Place,
    pub while_in_hand: WhileInHand,
    /// Что ответить вместе с итогом. Версию ядро допишет само.
    pub told: Told,
    /// То ли ещё на диске, что проверяли. Зовут перед каждой попыткой сдать: заказчик мог долго вести рукой.
    pub last_look: LastLook,
    pub commands: Commands,
}

/// Готовые файлы. Место им даёт образец, а не служба: под замком сверит входы и отмену, поставит и только тогда скажет «готово».
pub struct Files {
    pub drafts: Vec<Box<dyn Draft>>,
    pub told: Map<String, Value>,
}

/// Ответы для всех служб: что документ теперь знает о своих файлах.
pub struct Answers {
    /// Что было известно, когда за дело взялись: [`Frozen::knowledge`].
    pub seen: Knowledge,
    /// Тот же набор вместе с новым.
    pub known: Knowledge,
    pub told: Map<String, Value>,
}

/// Чем кончился расчёт.
///
/// Нужно и то и другое — по дороге ставят на место файлы ([`Underway::publish`]), а кончают остальным.
pub enum Made {
    /// Посчитанное целиком в ответе. На диске и в документе служба ничего не оставила.
    Told(Map<String, Value>),
    Files(Files),
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится разбору звука и физике")
    )]
    Learned(Answers),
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

    /// Разбирает просьбу, находит в документе то, о чём она, и снимает всё, что понадобится расчёту. Отказывают здесь только в том, что видно
    /// сразу. Заказчик ждёт ответа, поэтому считать нельзя, а инструментов для этого [`Asking`] и не даёт. Путь к файлу кладут в поручение, каким его
    /// прислали: куда он ведёт, узнают в [`make`](Self::make). Окно не ждёт и этого: его просьбы составляют в стороне ([`super::Clerk`]).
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
