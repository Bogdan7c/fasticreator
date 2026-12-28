//! Кадр, буфер или звук, который ядро отдаёт на время.
use crate::{ResourceId, Revision, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Дошёл ли кадр до глаз. Отправка карте показом не считается.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    Submitted,
    /// Очередь показа приняла кадр.
    Queued,
    /// Система подтвердила показ.
    OnScreen,
    Dropped,
    /// Система о показе не сообщает.
    Unknown,
}

/// Что означают числа картинки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ColorMeaning {
    /// Стадия: «source», «working», «graded», «composited», «display».
    pub stage: String,
    pub primaries: String,
    pub transfer: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum ResourceShape {
    Picture {
        width: u32,
        height: u32,
        pixel: String,
        color: ColorMeaning,
    },
    Sound {
        first_frame: i64,
        frames: u32,
        rate: u32,
        channels: u16,
    },
    Buffer {
        bytes: u64,
        stride: u32,
        meaning: String,
    },
}

/// Каким путём данные дойдут до клиента.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Та же память видеокарты в этом процессе.
    Shared,
    /// Память видеокарты, открытая другому процессу.
    Exported,
    /// Сырые числа после чтения с карты.
    Raw,
    /// Сжатая картинка или звук.
    Encoded,
}

/// Чего стоит отдать ресурс таким путём.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopyCost {
    /// Копий внутри видеопамяти.
    pub on_card: u32,
    /// Чтений с карты в память процессора.
    pub to_processor: u32,
    pub bytes: u64,
}

/// Ресурс в аренде. Кончился срок, отозвано право или отключился клиент — ядро забирает его само.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lease {
    pub id: ResourceId,
    pub variant: VariantId,
    pub revision: Revision,
    #[serde(flatten)]
    pub shape: ResourceShape,
    pub delivery: Delivery,
    pub cost: CopyCost,
    /// Черновик ли это: снято качество, физика не досчитана, показана проба.
    pub is_draft: bool,
    /// Отпечаток всего, из чего ресурс посчитан: момента, размера, качества и самого содержимого. Отпечаток прежний — таким же
    /// будет и ресурс, хотя версия документа уже другая. Пусто — отдавший его не считает.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inputs: String,
    /// Чего не хватило до готового вида, постоянными именами: «steady_path», «detail_copy», «source».
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lacking: Vec<String>,
    pub expires_in_ms: u64,
}
