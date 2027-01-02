//! Что такое служба: одно действие, один вид работы и расчёт под ним.
//!
//! Всё общее — номера, очередь, отмена, доля, падения, приём правки — делает ряд ([`super::row`]). Служба говорит только о своём:
//! что у неё просят ([`Craft::order`]), от чего зависит результат ([`Craft::inputs`]) и как его получить ([`Craft::make`]).
pub use super::target::Replaced;
use super::{
    drafts::{Ready, Replacement},
    recipe::SourceFiles,
    standing::Situation,
    target::Kept,
    tools::{Chosen, Memory},
    underway::Underway,
};
use crate::model::{
    knowledge::Knowledge,
    media::MediaSource,
    project::{Place, Project},
};
use document::editor::{Batch, CommandOutcome};
use kernel::{Asked, Frozen, NotMade, Over, Reading, ReadingAsked, Warrant, WhileInHand, reasons};
use model_store::Catalogue;
use protocol::{
    ActsOn, HistoryEffect, InputVersions, Priority, Refusal, RefusalCode, Revision, Right, Value,
    VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Map;
use std::{
    any::Any,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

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
    /// Дело, которое готовят впрок, под своим именем: «masks». Рука у каждого такого своя и одна. Пока идёт показ, она спит и держит только себя, а не ту работу,
    /// которой ждёт человек; и пишет в свои плёнки всегда кто-то один.
    Ahead(&'static str),
}

impl Occupation {
    /// Имя потока.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Files => "works-files",
            Self::Downloads => "works-downloads",
            Self::Sound => "works-sound",
            Self::Networks => "works-networks",
            Self::Helpers => "works-helpers",
            Self::Ahead(_) => "works-ahead",
        }
    }
}

/// Подаёт ли работа признаки жизни. Замолчавшую дольше настройки её рода останавливают, а долгой и живой это не мешает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignsOfLife {
    /// Доля ([`Underway::report`]), шаг ([`Underway::step`]) или вопрос, не пора ли бросить ([`Underway::steps`]).
    Given,
    /// Взять их неоткуда. Причину называют вслух: зависшую такую работу остановит только человек.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "такой службы пока нет, и хорошо бы не было")
    )]
    Unknowable(&'static str),
}

/// О чём служба.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// Об открытом проекте. Открыли другой — просьба и работа к нему не относятся.
    Project,
    /// Проект ни при чём: модель одна на все. Просить о таком можно, какой бы ни был открыт.
    Beside,
    /// Работа не о проекте и его смену переживёт, но задеть открытый не вправе: чьи файлы он держит, она спрашивает вплотную к делу ([`Underway::open_documents`]).
    BesideOpen,
}

/// Как служба описана клиентам, ядру и человеку.
pub struct Described {
    /// Имя действия, оно же вид работы: «sound.balance».
    pub id: &'static str,
    pub summary: &'static str,
    /// Чем она занята, для человека, пока он ждёт: «Balancing sound». Больше служба о своей работе в окне не говорит ничего: место, долю, очередь и
    /// «Stop» рисует образец.
    pub doing: &'static str,
    pub occupation: Occupation,
    pub signs: SignsOfLife,
    pub about: About,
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

/// Чтение, на которое служба отвечает из своей памяти: ход ввоза, расслышанные слова.
pub struct Telling {
    /// Первое слово то же, что в имени службы: `models.list` у `models.fetch`. По нему видно, у кого спрашивать дальше, и два одинаковых имени не соберутся.
    pub id: &'static str,
    pub summary: &'static str,
    /// Схемы входа и ответа.
    pub input: Value,
    pub output: Value,
    /// Те же, что у чтения документа о таком же: слова человека — [`Right::ReadContent`], устройство программы — [`Right::ReadTelemetry`].
    pub rights: &'static [Right],
    pub acts_on: ActsOn,
    pub refusals: &'static [&'static str],
}

/// Кто просит и что для этого под рукой. Ни диска, ни видеокарты, ни готового с полок здесь нет, и это нарочно: заказчик ждёт номера
/// работы, а всё небыстрое делает [`Craft::make`], у которого есть [`Tools`](super::Tools).
pub struct Asking<'a> {
    pub asked: &'a Asked,
    /// Какие бывают модели.
    pub models: &'a Catalogue,
    /// Настройки человека в миг просьбы. Просьба называет числа сама, а отсюда берут то, чего она не назвала. Дальше их везут с работой:
    /// [`Underway::settings`].
    pub settings: &'a Chosen,
    /// Что службы уже помнят. Посчитать по этому нечего, только спросить.
    pub memory: &'a Memory,
    /// Которая по счёту эта просьба. Номер выдан в тот миг, когда её приняли: составляют их каждую в своём потоке, и вторая бывает готова раньше первой. Кто решает, чья просьба
    /// последняя, смотрит сюда.
    pub number: RequestNumber,
    pub(super) kept: &'a Kept,
}

/// Порядок, в котором просили: у принятой позже номер больше. Счёт один на всю программу.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestNumber(u64);

impl RequestNumber {
    pub fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

impl Asking<'_> {
    /// Держит это, пока просьбу помнят. Заказчик, который повторяет сам, помнит её до самого конца; чужая программа ничего не держит, и службе решать, сколько помнить за неё.
    pub fn keep(&self, own: Arc<dyn Any + Send + Sync>) {
        self.kept.keep(own);
    }

    /// Документ той ветки, о которой просили, каким он был в миг просьбы. По нему и считают: вышедшее позже — уже перемена входа. Служба обо всём
    /// проекте ([`ActsOn::Whole`]) получает здесь главную ветку, а остальные — в [`everywhere`](Self::everywhere). Нет его только у той, которой до
    /// проекта нет дела ([`About::Beside`]).
    pub fn frozen(&self) -> Result<Frozen, Refusal> {
        let frozen = self.asked.frozen.first().cloned();
        frozen.ok_or_else(|| Refusal::new(RefusalCode::Failed).because(reasons::CRASHED))
    }

    /// Все ветки, о которых просили, главная первой, все одного мига.
    ///
    /// Входы и правка у работы всё равно одной ветки. Служба, которая правит сразу несколько, — отдельное решение: пока такой нет.
    pub fn everywhere(&self) -> &[Frozen] {
        &self.asked.frozen
    }
}

/// Просьба, которую служба поняла. Долгого в ней ещё ничего не делали.
pub struct Ordered<Errand> {
    pub errand: Errand,
    /// Документ, для которого считают. `None` — ни документа, ни проекта результат не касается ([`About::Beside`], [`About::BesideOpen`]).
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

    /// То же, когда никто не ждёт: готовят впрок.
    pub fn ahead(frozen: Frozen, errand: Errand) -> Self {
        Self {
            priority: Priority::Background,
            ..Self::about(frozen, errand)
        }
    }
}

/// Сколько работ выходит из одной просьбы.
pub enum Yields<Input> {
    /// Одна. В ответе её номер: `job`.
    One,
    /// Сколько назвали: файлы, ролики. Просьбу делят, и каждая часть становится своей работой: сорвалась одна — остальные дойдут до конца. Заводят их все или ни одной,
    /// а в ответе номера, `jobs`, в том же порядке; того, что служба хотела сказать сразу о каждой, в нём нет.
    Many(fn(Input) -> Vec<Input>),
}

/// Дело, за которое служба взялась бы сама.
pub struct Wanted<'a, Errand> {
    /// Из чего и как это делают, словами, которые не меняются зря: отпечаток, рецепт, номер куска. По ключу помнят, чем кончилось, и второй раз ни готового,
    /// ни неудачного не заказывают. Ревизии документа здесь не место: одна неудача стала бы заказом после каждой правки.
    pub key: String,
    /// Ради него бросают то, за что эта служба уже взялась.
    pub overtakes: bool,
    /// Продолжение чьей-то просьбы идёт на её праве: пропало оно — продолжать некому. `None` — дело самого редактора.
    pub on_behalf: Option<Warrant>,
    /// Составляет просьбу. Зовут, только когда до дела дошла очередь.
    pub order: Box<dyn FnOnce() -> Ordered<Errand> + 'a>,
}

impl<'a, Errand> Wanted<'a, Errand> {
    pub fn new(key: impl Into<String>, order: impl FnOnce() -> Ordered<Errand> + 'a) -> Self {
        Self {
            key: key.into(),
            overtakes: false,
            on_behalf: None,
            order: Box::new(order),
        }
    }

    /// Это продолжение просьбы, на чьём праве оно идёт.
    pub fn on_behalf(self, warrant: Option<Warrant>) -> Self {
        Self {
            on_behalf: warrant,
            ..self
        }
    }

    /// Ждать, пока кончится начатое, этому делу нельзя: человек смотрит на него прямо сейчас. Начатое бросают, а когда дойдёт очередь — берутся за него снова, и посчитанного
    /// на полке уже не считают. Остальные дела служба называет по-прежнему: не выйдет это — возьмутся за них.
    pub fn overtaking(self) -> Self {
        Self {
            overtakes: true,
            ..self
        }
    }
}

/// Собирает пакет готовой правки. Зовут её не один раз, поэтому собирать надо по документу из самого пакета.
pub type Commands = Box<dyn Fn(&mut Batch) -> Result<(), NotMade> + Send>;

/// Рассказывает о документе, каким он выйдет: числа и номера, а не слова.
pub type Told = Box<dyn Fn(&Project) -> Map<String, Value> + Send>;

/// Последний взгляд перед тем, как правка выйдет. Здесь ещё можно сходить на диск: под замком ядра и рядом с ним уже нельзя.
pub type LastLook = Box<dyn Fn() -> Result<(), Refusal> + Send>;

/// Правка, к которой просят дописать итог: клип бросили на лицо, а путь лица нашёлся потом. Называет её заказчик, во входе просьбы: версию ему вернула его же
/// команда. Иначе её и не взять. Версия из снимка документа сюда не годится: между командой и заказом мог успеть кто-то ещё, и отмена сняла бы вместе с итогом
/// постороннее.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PriorEdit(Revision);

impl PriorEdit {
    /// Та, которой кончилась эта команда: так её называет окно. `None` — записи в истории у команды нет: она ничего не изменила или была шагом жеста. Версию ей вернули
    /// прежнюю, от чужой правки, и дописывать к ней нечего.
    pub fn of(outcome: &CommandOutcome) -> Option<Self> {
        let own = outcome.is_recorded().then(|| outcome.revision());
        own.map(|revision| Self(Revision(revision.value())))
    }

    pub(super) const fn revision(self) -> Revision {
        self.0
    }
}

/// Готовая правка: пакет, который выйдет одной записью истории от имени заказчика.
pub struct Edit {
    pub place: Place,
    pub while_in_hand: WhileInHand,
    /// Правка, к которой это продолжение. Отменятся они вместе, если в этой ветке с тех пор никто не правил. Иначе у итога своя отмена, а не отказ.
    pub completes: Option<PriorEdit>,
    /// Что ответить вместе с итогом. Версию ядро допишет само.
    pub told: Told,
    /// То ли ещё на диске, что проверяли. Зовут на каждой попытке, когда правка уже готова: заказчик мог долго вести рукой, а готовить её могли и заново.
    pub last_look: LastLook,
    pub commands: Commands,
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
pub(super) enum End {
    /// Посчитанное целиком в ответе.
    Told(Map<String, Value>),
    Learned(Answers),
    Edit(Edit),
}

/// Готовое: конец и файлы к нему. Конец один на всех: не приняли его — нет и файлов.
///
/// Место файлам даёт образец, а не служба: под замком сверит входы и отмену, поставит и только тогда сдаст остальное. Файлы, которые нужны и без конца,
/// ставят по дороге: [`Underway::publish`].
///
/// Собирают его только способами отсюда, и поля закрыты нарочно: файл поверх прежнего назад не взять, и окажись рядом с ним правка, отказ ей стоил бы человеку
/// прежнего файла.
pub struct Made(Goods);

/// Что внутри готового. Нужно это тому, кто ставит и сдаёт; обратно в [`Made`] отсюда не попасть.
pub(super) enum Goods {
    Usual {
        files: Vec<Ready>,
        end: End,
    },
    /// Файл поверх прежнего, и больше ничего.
    Replacing {
        told: Map<String, Value>,
        file: Replacement,
    },
}

impl Made {
    pub fn told(told: Map<String, Value>) -> Self {
        Self::of(End::Told(told))
    }

    pub fn edit(edit: Edit) -> Self {
        Self::of(End::Edit(edit))
    }

    pub fn learned(answers: Answers) -> Self {
        Self::of(End::Learned(answers))
    }

    /// Файл поверх прежнего, и больше ничего: ни правки, ни других файлов рядом. Прежнего не вернуть, поэтому после такого переезда отказывать уже некому.
    pub fn replacing(told: Map<String, Value>, file: Replacement) -> Self {
        Self(Goods::Replacing { told, file })
    }

    fn of(end: End) -> Self {
        let files = Vec::new();
        Self(Goods::Usual { files, end })
    }

    /// Файлы к этому концу. Рядом с заменой их не бывает: служба, которая так просит, падает здесь, пока на диске ещё ничего не тронуто.
    #[must_use]
    pub fn with_files(self, files: impl IntoIterator<Item = Ready>) -> Self {
        let Goods::Usual {
            files: mut all,
            end,
        } = self.0
        else {
            unreachable!("рядом с заменой файлов не ставят");
        };
        all.extend(files);
        Self(Goods::Usual { files: all, end })
    }

    pub(super) fn open(self) -> Goods {
        self.0
    }

    /// То же, не забирая: проверка сравнивает два готовых.
    #[cfg(test)]
    pub(super) const fn goods(&self) -> &Goods {
        &self.0
    }
}

/// От чего зависит результат: имена и версии, «media:7» и 4.
#[derive(Default)]
pub struct Inputs {
    versions: InputVersions,
    /// Среди них — файлы библиотеки.
    files: SourceFiles,
    /// Что их нет, сказано вслух.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "спрашивает об этом только проверка входов")
    )]
    are_none: bool,
}

impl Inputs {
    /// Версия здесь — отпечаток самого содержимого: он тот же и после перезапуска. У файла библиотеки версия другая, счётчик, и называют его через
    /// [`with_files`](Self::with_files). Имя «project» занято самим ядром: с ним работу не закажут.
    pub fn of(versions: impl IntoIterator<Item = (String, u64)>) -> Self {
        Self {
            versions: versions.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Файлы библиотеки, которые читают или чьи свойства важны. Другой файл на том же месте — другой вход.
    #[must_use]
    pub fn with_files<'a>(mut self, sources: impl IntoIterator<Item = &'a MediaSource>) -> Self {
        for source in sources {
            let name = format!("media:{}", source.id().value());
            let version = source.content_key().revision().value();
            self.versions.insert(name.clone(), version);
            self.files
                .insert(name, source.asset_path().map(PathBuf::from));
        }
        self
    }

    /// Добавляет к входам то, что работа заменит: [`Craft::replaces`].
    pub(super) fn replacing(mut self, replaced: Vec<Replaced>) -> Self {
        self.versions
            .extend(replaced.into_iter().map(Replaced::into_input));
        self
    }

    /// Результат ни от чего в документе не зависит. Причину называют вслух: «входов нет» и «забыл назвать» с виду одно и то же, а второе
    /// кладёт на монтаж посчитанное по прежнему.
    pub fn none(why: &'static str) -> Self {
        let _ = why;
        Self {
            are_none: true,
            ..Self::default()
        }
    }

    pub(super) fn versions(self) -> InputVersions {
        self.versions
    }

    #[cfg(test)]
    pub(super) fn are_none(&self) -> bool {
        self.are_none && self.versions.is_empty()
    }

    /// Назван ли среди входов хоть один файл библиотеки.
    #[cfg(test)]
    pub(super) fn names_files(&self) -> bool {
        !self.files.is_empty()
    }

    pub(super) fn into_parts(self) -> (InputVersions, SourceFiles) {
        (self.versions, self.files)
    }
}

/// Все входы работы: и то, что она читает, и то, что заменит.
pub(super) fn inputs_of<Own: Craft>(
    own: &Own,
    errand: &Own::Errand,
    (document, knowledge): (&Project, &Knowledge),
) -> Inputs {
    let replaced = own.replaces(errand, document, knowledge);
    own.inputs(errand, document, knowledge).replacing(replaced)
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

    /// Где службе отметить, что работа об этом поручении кончилась. Отметку ставит ядро в один миг с концом работы; само поручение живёт дольше, и по нему о конце не судят.
    fn marked_when_over(&self, _: &Self::Errand) -> Option<Over> {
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

    /// Сколько работ выходит из просьбы. [`order`](Self::order) составляет одну из них.
    fn yields(&self) -> Yields<Self::Input> {
        Yields::One
    }

    /// Чего не хватает прямо сейчас, от нужного к менее нужному, для службы, которую никто не просит. Чего здесь не назвали, то бросают, даже если уже
    /// считают; что назвали, а ещё не заказывали, заказывают, но не больше, чем у службы рук. Обгоняет одно дело другое — называют только его.
    ///
    /// Зовут после каждой перемены, в общем на всех потоке: ни диска, ни видеокарты, ни плана монтажа заново. Лежит ли готовое на полке, узнаёт
    /// [`make`](Self::make) и сразу кончает.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, Self::Errand>> {
        let _ = now;
        #[cfg(test)]
        super::proof::halted::never_begins_itself();
        Vec::new()
    }

    /// Дело, за которое служба взялась сама, не вышло, и ключ его ряд запомнил: больше за него не возьмутся. Работа отказала, упала, зависла, или её остановил человек; сама она
    /// сказать об этом успевает не всегда. Служба, чья память отвечает «ещё идёт», обязана узнать об этом здесь: иначе её ждали бы вечно.
    /// Умолчания у этого метода нет нарочно: забытый, он молча оставил бы просьбу ждать. Сказать нечего — служба так и пишет, и почему.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal);

    /// Всё, от чего зависит результат: и в документе, и среди ответов других служб (`knowledge`). Зовут при заказе, по ходу дела и ещё раз
    /// перед приёмом. Хоть один вход стал другим, пропал или прибавился — работа кончается `outdated`, и не применяется ничего. Чего здесь
    /// нет, то менять можно, пока идёт расчёт. Умолчания у этого метода нет нарочно: [`Inputs::none`].
    fn inputs(&self, errand: &Self::Errand, document: &Project, knowledge: &Knowledge) -> Inputs;

    /// Что из лежащего в документе эта работа заменит своим, каким бы оно ни было сейчас. Входами это становится само, называть второй раз не надо.
    ///
    /// Просьба, которая остаётся в силе ([`Clerk::pursue`](super::Clerk::pursue)), повторяется без человека. Поэтому поправленное, убранное или отменённое после неё повтор не тронет:
    /// `job.target_changed`. Чужая правка рядом ему не мешает. Пусто — работа только добавляет.
    ///
    /// Называют здесь ровно то, что заменят: лишнее остановило бы нужное дело зря. Сейчас не заменят, а посчитав заново, могли бы — [`Replaced::spared`]. Отвечать обязано то же место, которое и
    /// решает, что ставить.
    fn replaces(
        &self,
        errand: &Self::Errand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Vec<Replaced> {
        let _ = (errand, document, knowledge);
        Vec::new()
    }

    /// Каким было то, что она заменит, когда об этом деле попросили впервые. Просьба бывает продолжением другой, и отсчёт у них один: поправили это, убрали или отменили между ними — продолжать
    /// нельзя, `job.target_changed`. `None` — просьбы этой службы ничего не продолжают. Повтор той же просьбы сверяют и без этого: [`Clerk::pursue`](super::Clerk::pursue).
    fn replaced_at_first(&self, errand: &Self::Errand) -> Option<Vec<Replaced>> {
        let _ = errand;
        None
    }

    /// Отпечаток решения человека, которое работу не отменяет: найденное ложится вокруг него, а само оно остаётся, каким его приняли по ходу дела. Не вход: искать предмет минуты заново из-за
    /// того, что титр сдвинули, незачем. Служба его читает, и молчать об этом нельзя: [`proof`](super::proof) проверяет, что итог его и правда не тронул. `None` — таких решений нет.
    #[cfg(test)]
    fn keeps(
        &self,
        errand: &Self::Errand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Option<u64> {
        let _ = (errand, document, knowledge);
        None
    }

    /// Сам расчёт, вместе с диском, видеокартой и планом монтажа. Зовут в потоке своего рода. Остановиться велят через [`Underway`], и что
    /// вернуть после этого, неважно.
    fn make(&self, errand: &Self::Errand, underway: &Underway<'_>) -> Result<Made, Refusal>;

    /// О чём ещё спрашивают службу. Список не меняется.
    fn readings(&self) -> Vec<Telling> {
        Vec::new()
    }

    /// Отвечает на чтение из [`readings`](Self::readings). Права уже проверены, а замка ядра здесь нет. Спросить могут когда угодно и сколько угодно раз, поэтому
    /// отвечают тем, что помнят ([`Memory`]): ни диска, ни видеокарты.
    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let _ = memory;
        Err(Refusal::new(RefusalCode::UnknownOperation).with("got", asked.query))
    }

    /// Исполнитель дошёл вот до этого места. Слушают это только ворота проверок ([`halted`](super::proof::halted)), а службе сказать здесь нечего.
    #[cfg(test)]
    fn passes(&self, _: super::proof::halted::Passing, _: protocol::JobId) {}

    /// На чём проверить, что [`inputs`](Self::inputs) назвали всё прочитанное. Проверку зовут сами, у каждой службы из `services::all`, а без этого
    /// метода служба не соберётся: забытый вход молча кладёт на монтаж посчитанное по прежнему.
    #[cfg(test)]
    fn trial(&self) -> super::proof::Trial;
}
