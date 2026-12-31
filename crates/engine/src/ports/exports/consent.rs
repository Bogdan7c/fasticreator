//! Согласие заменить файл, который уже лежит на месте видео.
//!
//! Соглашаются не на имя, а на файл: пока видео ждёт очереди и пишется, под тем же именем успевает появиться другой, и о нём никто не спрашивал. Поэтому отказ называет вид лежащего, а просьба
//! возвращает его обратно.
use media_engine::export::{FileMark, IfTaken};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{fmt::Write as _, path::Path};

/// Вид файла в миг, когда на него посмотрели. Строка непрозрачная: приходит в отказе `file.exists`, поле `lies`, и возвращается в `agreed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileView(String);

impl FileView {
    /// Человек сам выбрал это место в системном окне и согласился заменить то, что там лежит. Зовут в потоке, который ответа ждал: идти надо на диск. `None` — заменять нечего.
    pub fn agreed_by_person(place: &Path) -> Option<Self> {
        Self::at(place)
    }

    pub(super) fn at(place: &Path) -> Option<Self> {
        Some(Self::of(place, &FileMark::at(place)?))
    }

    fn of(place: &Path, lies: &FileMark) -> Self {
        // Приметы называют устройство и номер файла, а чужой программе это ни к чему.
        let sum = Sha256::digest(format!("{}/{place:?}", lies.written_out()));
        let mut text = String::new();
        for byte in sum {
            // В строку пишется всегда.
            let _ = write!(text, "{byte:02x}");
        }
        Self(text)
    }

    /// На каких условиях видео займёт это место. `agreed` — на что согласились: лежит там уже другое — согласия нет.
    pub(super) fn consent(agreed: Option<&Self>, place: &Path) -> IfTaken {
        let lies = FileMark::at(place);
        let agreed = lies.filter(|lies| agreed == Some(&Self::of(place, lies)));
        agreed.map_or(IfTaken::Refuse, IfTaken::ReplaceThis)
    }
}
