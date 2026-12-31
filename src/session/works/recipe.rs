//! Из чего и как делают файл. По этим словам повтор того же заказа узнаёт готовое, которое прежний запуск поставил, а принять не успел.
//!
//! Собирает их образец, а не служба: забудь она настройку или подменённый исходник, чужой файл сошёл бы за свой. Поэтому здесь всё, от чего зависит результат: чья это
//! работа, что просили, настройки в миг просьбы, входы, прочитанные файлы и место.
//!
//! Версия файла библиотеки — счётчик: после перезапуска он начинается сначала, и «media:7» с версией 1 — уже другой файл. Вместо неё здесь путь и приметы.
use super::{
    drafts::{FileSeen, Place},
    tools::Chosen,
};
use document::file_stamp::FileStamp;
use protocol::{InputVersions, Value};
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Файлы библиотеки среди входов: под каким именем и где лежит.
pub(super) type SourceFiles = BTreeMap<String, Option<PathBuf>>;

/// Поле просьбы, которым заказчик соглашается заменить лежащее: в нём вид из отказа [`FileSeen`], а у списка — по виду на каждую часть, в порядке работ. Имя
/// занято образцом, и согласие ищут только в этом поле: тот же вид в любом другом мог быть просто переписан из отказа.
const CONSENT_FIELD: &str = "agreed";

/// Просьба, какой её прислали. Она одна на все работы, которые из неё вышли: у списка в десять тысяч файлов своя копия у каждой заняла бы гигабайты.
pub(super) struct Request {
    /// С чем согласились, по частям заказа.
    agreed: Vec<Option<String>>,
    /// В словах о файле стоит он, а не сама просьба: слова пишут заново для каждого файла.
    print: String,
}

impl Request {
    pub fn of(input: &Value) -> Arc<Self> {
        let sum = Sha256::digest(input.to_string());
        let print = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        let agreed = consents(input);
        Arc::new(Self { agreed, print })
    }
}

/// Одно согласие — про единственную (первую) работу, список — по согласию на работу; всё прочее не согласие.
fn consents(input: &Value) -> Vec<Option<String>> {
    let seen = |value: &Value| value.as_str().map(str::to_owned);
    match input.get(CONSENT_FIELD) {
        Some(Value::Array(parts)) => parts.iter().map(seen).collect(),
        one => one.map(seen).into_iter().collect(),
    }
}

/// Откуда взялась работа.
pub(super) enum Origin {
    /// Попросили. Работ из просьбы могло выйти и несколько, а файлы у них разные: `part` — которая это из них. По нему и узнают, чей из файлов остался от упавшего запуска.
    Asked { request: Arc<Request>, part: usize },
    /// Служба взялась сама: ключ дела.
    Own { key: String },
}

impl Origin {
    /// Согласился ли заказчик заменить файл этого вида в этой части заказа. Ищут согласие в самой просьбе, в своём поле, а не спрашивают службу: вид лежащего ей называет и
    /// отказ, и выдать его за согласие ничего не стоило бы.
    pub fn agrees_to_replace(&self, seen: &FileSeen) -> bool {
        match self {
            // О каком он месте, в самом виде уже сказано.
            Self::Asked { request, part } => {
                let agreed = request.agreed.get(*part).and_then(Option::as_deref);
                agreed == Some(seen.as_str())
            }
            // Заказчика нет, и соглашаться некому.
            Self::Own { .. } => false,
        }
    }

    fn told(&self) -> (&str, usize) {
        match self {
            Self::Asked { request, part } => (&request.print, *part),
            Self::Own { key } => (key, 0),
        }
    }
}

/// Что известно о работе, ещё когда её заказали.
pub(super) struct Order<'a> {
    /// Имя её действия.
    pub service: &'a str,
    pub origin: &'a Origin,
    pub settings: &'a Chosen,
    /// Входы, которые назвала служба. Каким по счёту открыт проект, среди них нет: после перезапуска счёт другой.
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
    part: usize,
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
    let (asked, part) = order.origin.told();
    let words = Words {
        service: order.service,
        asked,
        part,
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
        job: usize,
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
            let origin = Origin::Asked {
                request: Request::of(&serde_json::from_str(change.asked.unwrap_or("{}")).unwrap()),
                part: change.job,
            };
            let order = Order {
                service: change.service.unwrap_or("film.split"),
                origin: &origin,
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
            Change {
                job: 1,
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

    /// Согласие — дело одной части заказа: у списка оно своё у каждого файла, по порядку работ. Согласие соседней части не годится, и строка без списка — только про
    /// единственную (первую) работу.
    #[test]
    fn consent_is_taken_from_its_own_part_of_the_order() {
        let folder = TempDir::new("consent-parts");
        let film = folder.file("film.mov");
        std::fs::write(&film, "film").unwrap();
        let seen = FileSeen::at(&film).unwrap();
        let agrees = |input: Value, part| {
            let request = Request::of(&input);
            Origin::Asked { request, part }.agrees_to_replace(&seen)
        };
        let one = serde_json::json!({ "agreed": &seen });
        assert!(agrees(one.clone(), 0));
        assert!(!agrees(one, 1), "строка сошла за согласие второй части");
        let many = serde_json::json!({ "agreed": [null, &seen] });
        assert!(agrees(many.clone(), 1));
        assert!(!agrees(many, 0), "согласие соседней части сошло за своё");
        assert!(!agrees(serde_json::json!({}), 0));
        assert!(!agrees(Value::Null, 0));
    }
}
