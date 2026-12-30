//! Пакет инцидента: папка, которую отдают разбирающемуся. Он читает её без исходной сессии, без проекта и
//! даже без этой программы: опись и причины — обычный JSON, а журнал — тот же формат, что и на диске.
//!
//! * `seal.json` — длина и сумма описи. Пишется последним: без него пакет не закончен.
//! * `manifest.json` — что внутри, что скрыто, чего нет и почему.
//! * `NN-вид.расширение` — сами куски.
//!
//! Появляется пакет только по явной просьбе ([`Draft::export`]), а до неё показывает состав и цену.
//! Контрольные суммы ловят порчу, а не подделку: подписи у пакета нет.
mod draft;
mod export;
mod limits;
mod manifest;
mod open;

pub use draft::{Choice, Draft, Item, ItemId, Total};
pub(crate) use export::unix_milliseconds;
pub use export::{Cancel, ExportError, Exported};
pub use limits::{Conclusion, Limit};
pub use manifest::{Fact, Hidden, Missing, PackedFile, WhyMissing};
pub use open::{OpenError, Package, PackageCheck, PackedFileCheck, Problem};

use crate::{entry::Period, forms::named_kinds};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{self, Write},
};

named_kinds! {
    /// Что за кусок.
    pub enum PieceKind {
        /// Версии программы и библиотек.
        Build = "build",
        System = "system",
        /// Видеокарта и её драйвер.
        Driver = "driver",
        /// Внешние инструменты и модели.
        Tools = "tools",
        /// Согласованный срез документа одной версии.
        Document = "document",
        /// Его строение без слов человека: числа есть, а собрать по нему ту же картинку нельзя.
        Outline = "outline",
        Settings = "settings",
        /// Семена случайных чисел.
        Seeds = "seeds",
        /// Исходники либо ссылки на них и отпечатки.
        Inputs = "inputs",
        /// Записи интервала.
        Records = "records",
        /// Граф причин.
        Causes = "causes",
        /// Кадр картинки.
        Frame = "frame",
        /// Буфер, маска, поле.
        Buffer = "buffer",
        Sound = "sound",
        /// Текстовый журнал: сообщения драйвера, FFmpeg.
        Log = "log",
    }
}

named_kinds! {
    /// Что из куска узнает чужой человек. У куска может быть несколько видов сразу.
    pub enum Sensitivity {
        /// Числа и имена событий, которые придумала сама программа.
        Technical = "technical",
        /// Система, драйвер, устройства.
        SystemDetails = "system_details",
        Settings = "settings",
        /// Полные пути: в них имя пользователя и устройство его папок.
        FilePaths = "file_paths",
        /// Отпечатки исходников. Самого файла по ним не восстановить, но узнает его всякий, у кого есть такой же.
        Fingerprints = "fingerprints",
        /// Титры, субтитры, таблицы, имена дорожек и проекта.
        ProjectText = "project_text",
        /// Сами исходники.
        SourceMedia = "source_media",
        Picture = "picture",
        Sound = "sound",
        /// Содержимое буферов и ресурсов, вид которого не определён.
        ResourceContents = "resource_contents",
        /// Чужой текст, в котором может оказаться что угодно.
        FreeText = "free_text",
    }
}

/// Сколько займёт кусок.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Exactly(u64),
    AtMost(u64),
    Unknown,
}

/// Кусок, который вызывающий готов положить в пакет. Содержимое готовится, только если его возьмут.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Под этим именем кусок попросят записать.
    pub key: String,
    pub kind: PieceKind,
    /// Подпись для списка состава. У скрытого куска в пакет не попадает: в ней бывает имя файла.
    pub title: String,
    /// Как читать байты.
    pub format: String,
    /// Расширение файла: буквы и цифры.
    pub extension: String,
    /// Пусто — вид содержимого не назван. Такой кусок выключен, что бы ни разрешали настройки: включить его
    /// может только человек, поимённо.
    pub sensitivity: BTreeSet<Sensitivity>,
    pub size: Size,
}

/// Порт свидетельств: сведения, которых крейт сам не знает. Вызывающий отвечает из одного неизменного
/// снимка: документ, настройки и версии обязаны относиться к одному мгновению.
pub trait Evidence: Send + Sync {
    /// Короткие сведения: сборка, система, драйвер, инструменты, семена.
    fn facts(&self) -> Vec<Fact>;
    /// Что можно приложить об этом времени.
    fn offers(&self, period: Period) -> Vec<Offer>;
    /// Чего заведомо не будет и почему.
    fn missing(&self) -> Vec<Missing>;
    /// Пишет кусок с таким ключом. Долгая работа заглядывает в `cancel`.
    fn write(&self, key: &str, to: &mut dyn Write, cancel: &Cancel) -> io::Result<()>;
}
