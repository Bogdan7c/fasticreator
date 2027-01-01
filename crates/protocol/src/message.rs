//! Конверты: что клиент шлёт ядру и что получает.
use crate::{
    Availability, Bytes, Capability, ClientId, ClientName, Delivery, Edit, Event, EventNumber,
    GestureId, Grant, Job, Knock, Lease, ObjectId, OperationId, Participant, Place, Preview,
    ProjectId, Question, Receipt, Refusal, RefusalNote, RequestId, ResourceId, Revision, SessionId,
    Topic, VariantId, VariantVersion, WorkVersion,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Версия языка сообщений. Старшее число меняется, когда прежний клиент перестал бы понимать ответы.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

pub const VERSION: Version = Version { major: 0, minor: 7 };

impl Version {
    /// Поймут ли друг друга две стороны. До первой заморозки язык меняется и в младшем числе.
    pub const fn speaks_with(self, other: Self) -> bool {
        self.major == other.major && (self.major > 0 || self.minor == other.minor)
    }
}

/// Первое сообщение клиента. Имя нужно, чтобы показать его человеку, прав оно не даёт.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Greeting {
    pub version: Version,
    pub name: ClientName,
    /// Кем клиент был до обрыва. Пустят ли его обратно, решает подключение, а не эти слова.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<Resume>,
    /// Какими путями клиент умеет брать кадры, звук и буферы.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<Delivery>,
}

/// Прежнее место клиента. Продолжить события ему поможет [`Subscribe::after`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    pub session: SessionId,
    pub client: ClientId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Limits {
    pub largest_message_bytes: u64,
    /// Сколько байтов ресурса приходит одним ответом на `fetch`.
    pub largest_piece_bytes: u64,
    pub commands_in_edit: u32,
    pub requests_at_once: u32,
    pub events_waiting: u32,
    /// Сколько секунд ядро помнит ответ на ключ повтора.
    pub operations_kept_s: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Welcome {
    pub version: Version,
    pub session: SessionId,
    /// Ключи повтора действуют только под этим номером. Номер новый — что стало с операциями, на которые не
    /// пришёл ответ, неизвестно, и состояние надо перечитать.
    pub client: ClientId,
    pub project: ProjectId,
    /// Последнее событие на тот же миг, что и `project`: проект открыт к этому событию. С него подписываются, и смену,
    /// случившуюся позже, клиент услышит, а не примет за увиденную. Номера каждого запуска ядра свои.
    pub event: EventNumber,
    pub grants: Vec<Grant>,
    /// Пути, которые есть и у клиента, и у этого подключения.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<Delivery>,
    pub limits: Limits,
    /// Отпечаток списка возможностей: не изменился — перечитывать список незачем.
    pub capabilities: String,
}

/// Какое состояние документа читают.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DocumentState {
    /// То, что лежит в файле.
    Saved,
    #[default]
    Confirmed,
    /// Подтверждённое вместе с незаконченным жестом спросившего. Чужих проб здесь не бывает.
    WithMyPreview,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub most: u32,
    /// Откуда продолжать: значение `next` прошлого ответа, как есть. Оно помнит и о чём был список, поэтому версии называть не
    /// нужно. Прежнего списка больше нет — отказ `page.moved`, и читают сначала.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// Ответ на чтение списка.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageOf {
    pub place: Place,
    pub revision: Revision,
    /// Событие, после которого подписка не упустит ничего, что случилось после этой версии. У прежней версии и у лежащей в
    /// файле оно тоже прежнее.
    pub event: EventNumber,
    /// Чья проба учтена: жест спросившего и её номер. `None` — в ответе только подтверждённое.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<OpenGesture>,
    /// С какой веткой и в какой её версии сравнивали. Есть только у сравнения веток: место и версия выше — о той, которую
    /// сравнивали.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<VariantVersion>,
    pub items: Value,
    /// `None` — это всё.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub query: String,
    #[serde(default)]
    pub input: Value,
    pub place: Place,
    #[serde(default)]
    pub state: DocumentState,
    /// Версия, которую надо прочитать. `None` — нынешняя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Revision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
}

/// Что можно сделать прямо сейчас. Операции пробуют на копии документа, поэтому ответ не расходится с делом.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub place: Place,
    /// Имена операций. Пусто — все, что знает ядро.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<String>,
    /// К чему операция относится, самое важное первым: выбранный клип, дорожка, файл.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectId>,
    /// Момент монтажа, о котором речь: «1.5s». `None` — начало.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// Лежит ли документ в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Файла ещё нет.
    NeverSaved,
    Unsaved,
    Saving,
    Saved,
    /// Последняя запись не удалась, и файл отстал.
    Failed,
}

/// Всё, что ядро знает для этого клиента, кроме самого документа. С него начинают и к нему возвращаются после
/// [`Gap`]: конец работы, отказ и показ в нём есть всегда.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Situation {
    pub project: ProjectId,
    pub variant: VariantId,
    pub revision: Revision,
    /// Событие, после которого подписка ничего не упустит.
    pub event: EventNumber,
    /// Версия всей работы. Её называют, соглашаясь потерять несохранённое (`project.open`, `project.new`).
    pub work: WorkVersion,
    pub file: FileState,
    /// Почему в файл сейчас не записать: имя из общего словаря, как в событии `file_trouble`. `None` — ничто не мешает.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_trouble: Option<String>,
    /// Есть ли этому клиенту что отменить и что повторить.
    pub can_undo: bool,
    pub can_redo: bool,
    /// Открытый жест этого клиента и номер последней показанной пробы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gesture: Option<OpenGesture>,
    pub grants: Vec<Grant>,
    pub jobs: Vec<Job>,
    pub leases: Vec<Lease>,
    /// Показ каждого варианта, который клиент видит.
    pub playback: Vec<PlaybackOf>,
    /// Вопросы без ответа: владельцу — все, остальным — свои.
    pub questions: Vec<Question>,
    /// В чём этому клиенту отказали.
    pub refusals: Vec<RefusalNote>,
    /// Кто ещё работает с проектом. Видит только владелец.
    pub participants: Vec<Participant>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybackOf {
    pub variant: VariantId,
    pub state: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenGesture {
    pub gesture: GestureId,
    pub number: u64,
}

/// Действие вне документа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub operation: OperationId,
    /// Последнее событие, которое клиент видел, когда решил это сделать. Ответы хранятся ограниченно, и поздний повтор
    /// отличают от новой просьбы по нему, как у правки — по `expected`. Действиям самой программы, а не проекта, оно не нужно:
    /// настройки меняют и без него.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<EventNumber>,
    pub action: String,
    #[serde(default)]
    pub input: Value,
}

/// Ответ на `project.open` и `project.new`: что открылось и каким событием стала смена.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectOpened {
    /// Событие самой смены. Годится в `seen` следующего действия: сменят проект ещё раз — с этим числом откажут.
    pub event: EventNumber,
    pub project: ProjectId,
    /// Где лежит копия прежней работы, если её просили отложить (`unsaved = keep_copy`) и было что откладывать.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_copy: Option<String>,
    /// Просили самую свежую копию, а столько папок, где она могла бы лежать, не ответили или не прочлись: там может найтись и новее. Прочли все — поля нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_places: Option<u32>,
    /// Клипы главной ветки, которые в файле держались друг за друга по кругу: родитель, сосед или маска. Такую связь не удержать, и её сняли: клипы стоят,
    /// где их нарисовали. До конца работы с проектом о них помнит и `project.problems`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untied: Vec<String>,
}

/// Ответ на `project.save` и `project.save_as`: как теперь называется открытый проект. Записанный отдельной копией меняет
/// личность.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSaved {
    /// Событие, к которому это так.
    pub event: EventNumber,
    pub project: ProjectId,
}

/// Живая правка: ползунок под рукой, клип в движении. В истории она станет одной записью.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum GestureStep {
    Begin {
        gesture: GestureId,
        /// Версия, которую клиент видел. Правки после неё не помеха, а вот в другой проект жест не попадёт.
        expected: Revision,
        place: Place,
    },
    /// Новая проба целиком заменяет прошлую. `number` растёт: опоздавшая проба не затрёт свежую.
    Show {
        gesture: GestureId,
        number: u64,
        commands: Vec<crate::Command>,
    },
    /// Подтверждает пробу с этим номером, а не ту, что пришла последней.
    Commit {
        gesture: GestureId,
        number: u64,
        operation: OperationId,
    },
    Cancel {
        gesture: GestureId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Subscribe {
    pub topics: Vec<Topic>,
    /// Последнее известное событие. `None` — только новые.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<EventNumber>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Request {
    Capabilities,
    Availability(Ask),
    /// Права, работы, аренды, вопросы и показ одним снимком.
    Situation,
    Read(Read),
    Edit(Edit),
    /// Снимает последнюю операцию этого клиента, не трогая чужих. `expected` — версия, которую он видел: опоздавшая просьба
    /// не снимет того, что клиент сделал позже.
    Undo {
        operation: OperationId,
        variant: VariantId,
        expected: Revision,
    },
    Redo {
        operation: OperationId,
        variant: VariantId,
        expected: Revision,
    },
    Gesture(GestureStep),
    Act(Action),
    Subscribe(Subscribe),
    Unsubscribe,
    /// Взять кадр, звук или буфер в аренду.
    Acquire {
        resource: String,
        #[serde(default)]
        input: Value,
        place: Place,
    },
    Release {
        resource: ResourceId,
    },
    /// Прочитать байты своей аренды, отданной как `raw` или `encoded`. Сколько их придёт, решает ядро; следующий кусок просят с
    /// того места, где кончился этот. Срок и право проверяются при каждом чтении.
    Fetch {
        resource: ResourceId,
        #[serde(default)]
        offset: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Чьё это подключение. Первым шлёт его тот, кто пришёл снаружи; ядро этого сообщения не видит.
    Knock(Knock),
    Hello(Greeting),
    Request {
        id: RequestId,
        #[serde(flatten)]
        request: Box<Request>,
    },
}

/// Событий, которых клиент ждал, уже не будет. Названное в `topics` надо перечитать; дальше события идут после
/// `resume_after`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Gap {
    /// `None` — сколько их было, уже не узнать.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost: Option<u64>,
    pub topics: Vec<Topic>,
    pub resume_after: EventNumber,
    /// Открыт другой проект: всё, что клиент знал о прежнем, к нему не относится. `None` — проект тот же.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Открытый проект записали отдельной копией, и об этом могло быть не рассказано: личность у него теперь такая. `None` —
    /// прежняя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<ProjectId>,
    /// Только вместе с `project`: как за этот запуск переименовывали прежние проекты, по порядку. Смена проекта выбрасывает
    /// вести о записи копией, а клиенту важно, чем стал тот проект, о котором он знал.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamings: Vec<Renaming>,
}

/// Проект записали отдельной копией, и его личность сменилась с `from` на `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Renaming {
    /// Номер события `project_renamed` об этой записи.
    pub at: EventNumber,
    pub from: ProjectId,
    pub to: ProjectId,
}

/// До этого места клиенту рассказано всё, что ему положено. Приходит вслед за событиями; с этим номером
/// подписываются заново после обрыва.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Told {
    pub up_to: EventNumber,
    /// Сколько мимолётных новостей выброшено с прошлого раза: клиент не успевал их читать.
    #[serde(default)]
    pub thinned: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ServerMessage {
    Welcome(Welcome),
    Capabilities {
        id: RequestId,
        list: Vec<Capability>,
        /// Все причины отказа и что они значат: и те, что названы у самих возможностей, и общие для любой просьбы.
        reasons: BTreeMap<String, String>,
    },
    Availability {
        id: RequestId,
        /// Версия, на которой операции пробовали.
        revision: Revision,
        list: BTreeMap<String, Availability>,
    },
    Situation {
        id: RequestId,
        situation: Box<Situation>,
    },
    /// Подписка действует. События, которые клиент ещё не видел, идут после `event`.
    Subscribed {
        id: RequestId,
        event: EventNumber,
        /// Темы, на которые у клиента нет права. Из них придёт только его собственное.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        closed: Vec<Topic>,
    },
    Page {
        id: RequestId,
        page: PageOf,
    },
    Receipt {
        id: RequestId,
        receipt: Receipt,
    },
    /// Жест идёт, и вот что под ним видно.
    Preview {
        id: RequestId,
        preview: Preview,
    },
    /// Действие выполнено. Если оно завело долгую работу, её номер лежит в ответе.
    Done {
        id: RequestId,
        #[serde(default)]
        output: Value,
    },
    Lease {
        id: RequestId,
        lease: Lease,
    },
    Piece {
        id: RequestId,
        resource: ResourceId,
        offset: u64,
        /// Сколько байтов в ресурсе всего.
        total: u64,
        bytes: Bytes,
    },
    Refused {
        /// `None` — отказ не на вопрос: приветствие не принято или сообщение не разобралось.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<RequestId>,
        refusal: Refusal,
    },
    Event(Event),
    Gap(Gap),
    Told(Told),
}
