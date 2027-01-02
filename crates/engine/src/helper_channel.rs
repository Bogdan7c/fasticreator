//! Канал между редактором и его помощником: по одной строке JSON на сообщение.
//!
//! Помощников два: один пишет ролик, другой считает кадры впрок. Задания у них свои, а рассказывают о работе
//! они одинаково, поэтому ни один из них не знает о другом ради общего языка.
use crate::{
    cache_kind::CacheKind,
    refusal::{EngineRefusal, FILE_MISSING},
};
use media_engine::{
    denoise::CleanPart, detail::DetailPart, error::EngineError, export::DraftFile,
    smooth::SmoothPart, steady::EdgePart,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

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

/// Чем пополнили общую полку. Кто бы это ни сделал, рисуют по ней и окно, и экспорт, и кадр от этого меняется: в окне он обязан быть таким же, каким уйдёт в файл.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelved {
    /// Края кадров одного куска файла.
    Edges(EdgePart),
    /// Кусок файла без шума.
    Clean(CleanPart),
    /// Кусок файла с прибавленными деталями.
    Detail(DetailPart),
    /// Плавные кадры.
    Smooth(SmoothPart),
    /// Вырезанные предметы и накидки. Какие именно, видно на самой полке. Замеры движения служба тоже ищет там, прежде чем мерить.
    Objects,
}

/// Что помощник сообщает в stdout. Кончается рассказ итогом: `Finished`, `Skipped`, `Rests`, `Cancelled` или `Failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HelperMessage {
    /// Доля готового от 0 до 1.
    Progress(f64),
    /// Заведён временный файл: упадёт помощник — убирать его редактору.
    Draft(DraftFile),
    /// Ролик дописан: помощник ждёт слова редактора, прежде чем поставить его на место. Говорит только экспорт.
    ReadyToPlace,
    /// Готовое встало поверх лежавшего там файла: прежнего больше нет. Говорит только экспорт, сразу после переезда.
    Replaced,
    /// Эти клипы улучшить не вышло, и в файл они пойдут какими сняты. Говорит только экспорт, до того как начнёт писать.
    Unimproved(Vec<Unimproved>),
    /// Это дело сделано по дороге, и плоды его лежат на общей полке: по ней рисует и окно. Говорит только экспорт.
    Shelved(Box<Shelved>),
    Finished,
    /// Дело кончилось, но ничего не записано: что писать нечего или рано, помощник увидел, только собрав монтаж. Говорит только тот, кто рисует кадры впрок.
    Skipped(Skipped),
    /// Дело кончилось, а помощник не уходит: кодер у него открыт, падение посчитано, и он ждёт следующего куска. Внутри — почему ничего не записано; `None` — записано.
    /// Говорит только тот, кто рисует кадры впрок.
    Rests(Option<Skipped>),
    Cancelled,
    Failed(HelperFailure),
}

/// Почему помощник ничего не записал, хотя ничего и не сломалось.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skipped {
    /// В этом месте монтажа ничего не нарисовано.
    Empty,
    /// Не всё, что должно быть в кадре, посчитано: таким его показали бы и потом.
    TooEarly,
}

/// Клип, который пойдёт в файл не таким, каким его просили: без улучшения или с тем, что посчитано по прежнему видео.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unimproved {
    /// Номер клипа.
    pub clip: u64,
    /// Имя, под которым его знает человек. Чужой программе его не называют: клип она найдёт по номеру.
    pub name: String,
    /// Чего ему не хватило: по имени полки, на которую легло бы готовое.
    pub lacks: Vec<CacheKind>,
    /// Файл подменили, а путь предмета или вырезанный предмет остались от прежнего видео.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_from_former_video: bool,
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

/// Чаще сообщать незачем: полоса в окне сдвинется меньше чем на точку.
const PROGRESS_STEP: f64 = 0.005;
/// Но и молчать дольше нельзя: по голосу редактор отличает долгую работу от зависшей, а полпроцента длинного видео на слабой машине — это
/// десятки минут. Не настройка: самое короткое терпение, которое можно выбрать, вдвое больше.
const SIGN_OF_LIFE: Duration = Duration::from_secs(5);

/// Что о ходе уже сказано и когда.
#[derive(Default)]
pub(crate) struct Spoken {
    share: f64,
    at: Option<Instant>,
}

impl Spoken {
    /// Что сказать теперь. `None` — ничего нового, и молчат недолго. Назад полоса не ходит.
    pub fn next(&mut self, done: f64, now: Instant) -> Option<f64> {
        let is_silent = self.at.is_none_or(|at| now - at >= SIGN_OF_LIFE);
        if done - self.share < PROGRESS_STEP && !is_silent {
            return None;
        }
        *self = Self {
            share: done.max(self.share),
            at: Some(now),
        };
        Some(self.share)
    }
}

/// Одна строка канала. Перевод строки внутри JSON всегда экранирован.
pub(crate) fn to_line(message: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(message)
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Полпроцента долгого видео на слабой машине — десятки минут. Помощник всё это время работает, и редактор обязан об этом слышать.
    #[test]
    fn a_slow_film_gives_signs_of_life() {
        let mut told = Spoken::default();
        let start = Instant::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        assert_eq!(told.next(0.0, at(0.0)), Some(0.0), "первое слово сразу");
        assert_eq!(told.next(0.001, at(1.0)), None);
        assert_eq!(told.next(0.006, at(1.1)), Some(0.006), "полоса сдвинулась");
        assert_eq!(told.next(0.007, at(6.0)), None);
        assert_eq!(told.next(0.007, at(6.2)), Some(0.007), "просто жив");
        assert_eq!(told.next(0.002, at(12.0)), Some(0.007), "назад не ходит");
    }
}
