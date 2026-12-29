//! Окно редактора глазами программы: что в нём открыто, выбрано и играет — и о чём его можно попросить.
//!
//! Хозяин всего этого — окно: ядро его выбора не хранит, а в документ и в файл проекта он не попадает. Имена говорят о смысле, а
//! не о кнопках и панелях: новая раскладка их не меняет.
//!
//! Время пишут как везде: «1.5s» или точной дробью секунды «1001/30000s», считая от начала открытого монтажа.
use crate::{ObjectId, Place};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Окно, каким его видит человек. Открыто оно на своей ветке, а не на той, которую выбрал клиент.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WindowState {
    /// Растёт с каждой переменой, о которой окно рассказало, и считается с запуска программы. То же число — в событии
    /// `window_changed`.
    pub version: u64,
    /// Открытое место: ветка, монтаж, вид графики и формат кадра.
    pub place: Place,
    pub player: PlayerState,
    /// Выделенный отрезок времени: его вырезают, выводят и проигрывают.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<TimeSpan>,
    pub chosen: ChosenObjects,
    pub open: OpenObjects,
    pub tools: WindowTools,
    /// Что введено в форму вывода видео. Есть, только пока она открыта.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<ExportForm>,
    /// Чем человек занят прямо сейчас. Пока это так, просьбы сменить место и управлять показом получают `window.busy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<WindowBusy>,
}

/// Показ.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerState {
    /// Где стоит плейхед в миг чтения. Пока показ идёт, место считают заново для каждого чтения, и `version` от этого не
    /// растёт.
    pub at: String,
    pub is_playing: bool,
    /// Скорость последнего пуска: 1 — обычная, отрицательная — назад.
    pub rate: f64,
    /// Где показ остановится сам, если раньше конца монтажа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    pub sound: PlayerSound,
    /// Играет проба: монтаж без найденных пауз и запинок. В самом документе они на месте.
    pub is_without_gaps: bool,
}

/// Слышен ли звук показа.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlayerSound {
    Heard,
    /// Выключил человек. Громкости монтажа это не касается.
    Muted,
    /// На такой скорости звука не бывает.
    TooFast,
    /// Звук выводить некуда: показ идёт молча.
    NoDevice,
}

/// Отрезок открытого монтажа.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeSpan {
    pub from: String,
    pub to: String,
}

/// Что выбрал человек. К этому относятся его клавиши; программы этого не меняют.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenObjects {
    /// Главный — последний: его свойства показаны.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ObjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<ChosenKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<ChosenWords>,
}

/// Ключ ручки: зовут его так же, как в команде `key.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChosenKey {
    pub clip: ObjectId,
    /// «opacity», «text.size» или `{"effect": "effect:4", "knob": "radius"}`.
    pub knob: Value,
    /// Момент от начала клипа.
    pub at: String,
}

/// Слова речи, выбранные в расшифровке.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChosenWords {
    /// Где они звучат на монтаже.
    pub from: String,
    pub to: String,
    /// `None` — на тексты нет права `read_content`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Что открыто: чьи ручки видны на кадре и в свойствах.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenObjects {
    /// Правка выбранного клипа, чьи ручки показаны.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<ObjectId>,
    /// Зона копий выбранного клипа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<ObjectId>,
    /// Сила, которая действует на частицы выбранного клипа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<ObjectId>,
    /// Предмет, чей путь виден на кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_object: Option<ObjectId>,
    /// Таблица на месте монтажа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<ObjectId>,
}

/// Чем человек сейчас работает: от этого зависит, что сделает его следующее движение.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowTools {
    pub on_clips: ClipTool,
    /// `None` — на кадре двигают сами клипы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_frame: Option<FrameTool>,
    /// Правка клипа касается и связанных с ним.
    pub links_clips: bool,
    /// Главная дорожка сама закрывает дыры.
    pub closes_gaps: bool,
    /// Клип, движение которого запишет рука, как только возьмётся за него.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records_motion_of: Option<ObjectId>,
}

/// Что делает нажатие на клип монтажа.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipTool {
    Select,
    Split,
    Trim,
}

/// Что делает нажатие на кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameTool {
    /// Правит открытую маску.
    Mask,
    /// Рисует контур новой маски.
    DrawMask,
    /// Показывает предмет, который надо вырезать.
    PointAtObject,
    Pins,
    /// Тянет цвет прямо на картинке.
    Color,
    DrawShape,
    /// Обводит предмет, за которым следить.
    BoxObject,
    /// Поправляет рамку предмета.
    FixBox,
    /// Ставит углы поверхности.
    FitSurface,
    Crop,
    WriteText,
}

/// Форма вывода видео, как она заполнена. Недописанное число остаётся текстом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportForm {
    /// `None` — на имена файлов нет права `read_content`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Сколько файлов выйдет.
    pub files: usize,
    /// Секунды отрезка.
    pub from: String,
    pub to: String,
    pub width: String,
    pub height: String,
    /// Кадров в секунду, числитель и знаменатель.
    pub frame_rate: [u32; 2],
    /// Контейнер и кодек словами формы.
    pub format: String,
    pub quality: String,
    pub has_sound: bool,
}

/// Чем человек занят. Просьба этого не прерывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowBusy {
    /// Ведёт что-то рукой или не закончил начатого на кадре.
    Gesture,
    Crop,
    Typing,
    /// Отвечает на вопрос окна или заполняет его форму.
    Question,
    VoiceRecording,
    /// Приготовился записать движение рукой.
    MotionRecording,
}

impl WindowBusy {
    /// Имя, под которым это стоит в подробностях отказа `window.busy`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Gesture => "gesture",
            Self::Crop => "crop",
            Self::Typing => "typing",
            Self::Question => "question",
            Self::VoiceRecording => "voice_recording",
            Self::MotionRecording => "motion_recording",
        }
    }
}

/// Часть снимка: по ней решают, перечитывать ли его.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WindowPart {
    Place,
    Player,
    Range,
    Chosen,
    Open,
    Tools,
    Export,
    Busy,
}

/// Показать другое место: ветку, монтаж, вид графики, формат кадра, таблицу. То же, что сделал бы человек щелчком, и вернуться
/// он сможет тоже одним.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WindowShow {
    /// Ветка, монтаж, вид и формат. Не названо — прежнее.
    pub place: Option<Place>,
    /// Таблица на месте монтажа. Не названа — виден сам монтаж.
    pub table: Option<ObjectId>,
    /// Номер снимка окна, на который вы смотрели. С тех пор человек ушёл в другое место — ответ `window.moved`. Не назван —
    /// нынешний.
    pub version: Option<u64>,
}

/// Указать человеку на что-то. Окно подсвечивает это и подписывает именем программы, а выбирает и открывает сам человек, кнопкой
/// Show. Выбранного им это не меняет. Подсветка у программы одна: новая гасит прежнюю.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointAt {
    /// Где это стоит. Не названо — в месте, которое вы видели открытым.
    #[serde(default)]
    pub place: Option<Place>,
    pub at: PointTarget,
    /// Зачем: несколько слов одной строкой, не длиннее 200 знаков.
    #[serde(default)]
    pub why: Option<String>,
    /// Номер снимка окна, на который вы смотрели.
    #[serde(default)]
    pub version: Option<u64>,
}

/// На что указать.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PointTarget {
    /// Клип, переход, маркер, правка, маска, булавка, зона копий, сила или отслеженный предмет.
    Object(ObjectId),
    Key(ChosenKey),
    /// Слова, которые звучат в этом отрезке хотя бы частью.
    Words(TimeSpan),
    Span(TimeSpan),
    /// Погасить свою подсветку.
    Nothing,
}

/// Пустить показ. Без условий — с нынешнего места, а если он уже идёт, ничего не меняется.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerPlay {
    /// Не названо — с места, где стоит плейхед, а из самого конца монтажа — с начала.
    pub from: Option<String>,
    /// Где остановиться. Не названо — в конце монтажа. Назад играют до места, которое раньше `from`.
    pub until: Option<String>,
    /// 1 — обычная скорость, отрицательная — назад. Не названа — прежняя, если показ идёт, иначе обычная.
    pub rate: Option<f64>,
    /// Номер снимка окна, на который вы смотрели: время отсчитывают от начала открытого монтажа.
    pub version: Option<u64>,
}

/// Встать на время. Показ останавливается.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayerSeek {
    pub at: String,
    /// Номер снимка окна, на который вы смотрели: время отсчитывают от начала открытого монтажа.
    #[serde(default)]
    pub version: Option<u64>,
}

/// Просьба к показу без условий.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SeenWindow {
    /// Номер снимка окна, на который вы смотрели.
    pub version: Option<u64>,
}
