//! Из чего и как делают файл. По этим словам повтор того же заказа узнаёт готовое, которое прежний запуск поставил, а принять не успел.
//!
//! Собирает их образец, а не служба: забудь она настройку или подменённый исходник, чужой файл сошёл бы за свой. Поэтому здесь всё, от чего зависит результат: чья это
//! работа, что просили, настройки в миг просьбы, входы, прочитанные файлы и место.
//!
//! Версия файла библиотеки — счётчик: после перезапуска он начинается сначала, и «media:7» с версией 1 — уже другой файл. Вместо неё здесь путь и приметы.
use super::{drafts::Place, tools::Chosen};
use document::file_stamp::FileStamp;
use protocol::InputVersions;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Файлы библиотеки среди входов: под каким именем и где лежит.
pub(super) type SourceFiles = BTreeMap<String, Option<PathBuf>>;

/// Что известно о работе, ещё когда её заказали.
pub(super) struct Order<'a> {
    /// Имя её действия.
    pub service: &'a str,
    /// Вход просьбы, каким его прислали, или ключ дела, за которое служба взялась сама.
    pub asked: &'a str,
    pub settings: &'a Chosen,
    pub inputs: &'a InputVersions,
    pub files: &'a SourceFiles,
}

/// Файл, который читали: где лежал и каким был.
#[derive(Clone, Serialize)]
pub(super) struct ReadFile {
    path: String,
    look: Option<String>,
}

impl ReadFile {
    /// Ходит на диск.
    pub fn at(path: &Path) -> Self {
        Self {
            // Так видны и имена, которые не записать текстом.
            path: format!("{path:?}"),
            look: FileStamp::at(path).map(|stamp| stamp.written_out()),
        }
    }
}

/// Приметы файлов библиотеки, от которых зависит работа. Ходит на диск.
pub(super) fn look_at(files: &SourceFiles) -> Vec<ReadFile> {
    let paths = files.values().flatten();
    paths.map(|path| ReadFile::at(path)).collect()
}

#[derive(Serialize)]
struct Words<'a> {
    service: &'a str,
    asked: &'a str,
    settings: String,
    inputs: BTreeMap<&'a str, u64>,
    sources: &'a [ReadFile],
    /// Файлы, которые назвал заказчик.
    entered: &'a [ReadFile],
    place: String,
}

/// Слова об одном файле этой работы.
pub(super) fn words(
    order: &Order<'_>,
    (sources, entered): (&[ReadFile], &[ReadFile]),
    place: &Place,
) -> String {
    let inputs = order.inputs.iter();
    let inputs = inputs.filter(|(name, _)| !order.files.contains_key(name.as_str()));
    let words = Words {
        service: order.service,
        asked: order.asked,
        settings: format!("{:?}", order.settings),
        inputs: inputs
            .map(|(name, version)| (name.as_str(), *version))
            .collect(),
        sources,
        entered,
        place: format!("{place:?}"),
    };
    // Одни строки и числа: не записать их нельзя.
    serde_json::to_string(&words).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{session::works::fake, test_support::TempDir};
    use std::time::Duration;

    /// Что из сказанного о работе сменили.
    #[derive(Default)]
    struct Change<'a> {
        service: Option<&'a str>,
        asked: Option<&'a str>,
        calm: Option<Duration>,
        sound: u64,
        counter: u64,
        source: Option<PathBuf>,
        entered: Vec<PathBuf>,
        part: u32,
    }

    /// Меняется любое из того, на чём держится результат, — меняются и слова. Счётчик версии сам по себе не меняет ничего: после перезапуска он другой у того же файла.
    #[test]
    fn the_words_change_with_everything_the_file_is_made_from() {
        let folder = TempDir::new("recipe");
        let film = folder.file("film.mov");
        let other = folder.file("other.mov");
        for path in [&film, &other] {
            std::fs::write(path, "film").unwrap();
        }
        let words_of = |change: Change<'_>| {
            let mut settings = fake::settings().now();
            settings.calm = change.calm.unwrap_or(settings.calm);
            let source = change.source.unwrap_or_else(|| film.clone());
            let files = SourceFiles::from([("media:7".to_owned(), Some(source))]);
            let inputs = [
                ("media:7".to_owned(), change.counter),
                ("sound".to_owned(), change.sound),
            ];
            let order = Order {
                service: change.service.unwrap_or("film.split"),
                asked: change.asked.unwrap_or("{}"),
                settings: &settings,
                inputs: &InputVersions::from(inputs),
                files: &files,
            };
            let entered = change.entered.iter().map(|path| ReadFile::at(path));
            let entered: Vec<ReadFile> = entered.collect();
            let place = Place::ByContent {
                folder: "/cache".into(),
                extension: "mov".to_owned(),
                part: change.part,
            };
            words(&order, (&look_at(&files), &entered), &place)
        };
        let usual = || words_of(Change::default());
        let first = usual();
        assert_eq!(first, usual());
        let restarted = Change {
            counter: 1,
            ..Default::default()
        };
        assert_eq!(first, words_of(restarted), "счётчик вошёл в слова");
        let changes = [
            Change {
                service: Some("film.join"),
                ..Default::default()
            },
            Change {
                asked: Some(r#"{"from":1}"#),
                ..Default::default()
            },
            Change {
                calm: Some(Duration::from_secs(9)),
                ..Default::default()
            },
            Change {
                sound: 1,
                ..Default::default()
            },
            Change {
                source: Some(other.clone()),
                ..Default::default()
            },
            Change {
                entered: vec![other.clone()],
                ..Default::default()
            },
            Change {
                part: 1,
                ..Default::default()
            },
        ];
        let mut known = std::collections::HashSet::from([first]);
        for (number, change) in changes.into_iter().enumerate() {
            assert!(known.insert(words_of(change)), "перемена {number} не видна");
        }
        // И тот же путь, но файл уже другой.
        std::fs::write(&film, "film, but another").unwrap();
        assert!(known.insert(usual()), "подменённый исходник не заметили");
    }
}
