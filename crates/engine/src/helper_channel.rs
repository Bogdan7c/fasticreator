//! Канал между редактором и его помощником: по одной строке JSON на сообщение.
//!
//! Помощников два: один пишет ролик, другой считает кадры впрок. Задания у них свои, а рассказывают о работе
//! они одинаково, поэтому ни один из них не знает о другом ради общего языка.
use crate::refusal::{EngineRefusal, FILE_MISSING};
use media_engine::{error::EngineError, export::DraftFile};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Сколько помощнику дают доделать начатое, когда его вход закрылся. Больше, чем терпение живого редактора (`CANCEL_PATIENCE` у обоих помощников): пока редактор
/// есть, решает он. Не настройка: это не выбор человека, а предел для процесса, о котором никто не знает.
const LEAVES_WITHIN: Duration = Duration::from_secs(10);

/// Вход закрылся, и работе велено кончать, но услышать это она может и не успеть: стоит на мёртвом диске или в драйвере. Убить помощника мог бы редактор, а его,
/// может быть, уже нет. Поэтому последнее дело потока, который слушал вход, — уйти вместе со всем процессом. Молча: канал ошибок читал тот же редактор, и слово в забитый
/// канал держало бы помощника вечно.
pub(crate) fn leave_anyway() -> ! {
    std::thread::sleep(LEAVES_WITHIN);
    end_now()
}

/// Кончает процесс, не прибирая за ним: прощальные дела драйвера ждали бы того же, на чём стоит работа.
pub(crate) fn end_now() -> ! {
    #[cfg(unix)]
    {
        use rustix::process::{Signal, getpid, kill_process};
        // Не вышло — ниже есть и обычный выход.
        let _ = kill_process(getpid(), Signal::KILL);
    }
    // Обычный выход выгружал бы библиотеки драйвера и ждал бы их.
    std::process::abort()
}

/// Что помощник сообщает в stdout. Кончается рассказ итогом: `Finished`, `Cancelled` или `Failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HelperMessage {
    /// Доля готового от 0 до 1.
    Progress(f64),
    /// Заведён временный файл: упадёт помощник — убирать его редактору.
    Draft(DraftFile),
    Finished,
    Cancelled,
    Failed(HelperFailure),
}

/// Почему помощник не доделал работу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperFailure {
    /// Отказал движок: слова подберёт тот, кто показывает.
    Engine(EngineRefusal),
    /// Исходников нет на месте, и работу не начинали. Названы все сразу: искать их по одному человеку пришлось бы дольше.
    MissingFiles(Vec<String>),
    /// Причину назвал сам помощник: задание не разобрано, кодер не принял ключи.
    #[serde(untagged)]
    Told(String),
}

impl HelperFailure {
    /// Постоянное имя беды без имён файлов. `None` — причину помощник сказал только словами.
    pub const fn name(&self) -> Option<&'static str> {
        match self {
            Self::Engine(refusal) => Some(refusal.name()),
            Self::MissingFiles(_) => Some(FILE_MISSING),
            Self::Told(_) => None,
        }
    }
}

impl From<String> for HelperFailure {
    fn from(reason: String) -> Self {
        Self::Told(reason)
    }
}

impl From<EngineRefusal> for HelperFailure {
    fn from(refusal: EngineRefusal) -> Self {
        Self::Engine(refusal)
    }
}

impl From<&EngineError> for HelperFailure {
    fn from(error: &EngineError) -> Self {
        EngineRefusal::from(error).into()
    }
}

/// Одна строка канала. Перевод строки внутри JSON всегда экранирован.
pub(crate) fn to_line(message: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(message)
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}
