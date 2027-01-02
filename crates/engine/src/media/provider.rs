//! Контракт исполнителя медиасервисов: как служба разговаривает с движком.
//! Исполнителем сегодня является управляемый мок; при интеграции на его место встанет
//! настоящий медиадвижок. Контракт неблокирующий: подать запрос — поставить работу,
//! забрать события — вычитать готовое, не ожидая нового.

// Импортируем длительность задержек, по которым исполнитель планирует работу.
#[cfg(any(test, feature = "test-support"))]
use std::time::Duration;

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

// Импортируем таблицу возможностей исполнителя.
use super::capability::MediaCapabilities;
// Импортируем события и причину отмены.
use super::event::{CancelReason, MediaEvent};
// Импортируем запрос и идентификатор, которым помечены ответы.
use super::request::{MediaRequest, RequestId};

// Часы, по которым исполнитель планирует работу.
// Часы приходят снаружи, а не берутся из системы: поэтому поведение исполнителя воспроизводимо
// в тестах. Настоящий движок пользуется собственными часами и переданное значение игнорирует.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MediaClock {
    // Секунды от начала работы окна.
    seconds: f64,
}

// Реализация чтения и сдвига часов.
impl MediaClock {
    // Начало отсчёта: запрос подан до первого кадра окна.
    pub const ZERO: Self = Self { seconds: 0.0 };

    // Собираем часы из секунд, которые отдают часы окна или теста.
    pub fn from_secs(seconds: f64) -> Self {
        // Нечисловые часы сравнить нельзя: такому значению не соответствует ни один срок.
        debug_assert!(
            // Конечное число — обязательное условие сопоставимых сроков.
            seconds.is_finite(),
            // Называем нарушенное условие прямо в сообщении.
            "часы медиасервиса должны быть конечным числом"
        );
        // Нечисловое значение заменяется началом отсчёта: срок такого запроса не наступит раньше срока.
        Self {
            seconds: if seconds.is_finite() { seconds } else { 0.0 },
        }
    }

    // Сдвигаем часы на задержку: так исполнитель назначает срок ответа.
    #[cfg(any(test, feature = "test-support"))]
    pub fn advanced(self, after: Duration) -> Self {
        // Прибавляем задержку к текущему моменту.
        Self {
            // Новый момент времени в секундах.
            seconds: self.seconds + after.as_secs_f64(),
        }
    }

    // Проверяем, наступил ли назначенный срок.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reached(self, deadline: Self) -> bool {
        // Срок наступил, если часы дошли до него или перешли его.
        self.seconds >= deadline.seconds
    }
}

/// Читает ли исполнитель файлы прямо сейчас. Спрашивают из любого потока: окно могли свернуть, и ответов оно не заберёт, а видеокарта уже свободна.
#[derive(Debug, Clone, Default)]
pub struct Reading(Arc<AtomicUsize>);

impl Reading {
    pub fn is_going_on(&self) -> bool {
        self.0.load(Ordering::Acquire) > 0
    }

    /// Просьбу отдали исполнителю. Держат ответ, пока она у него.
    pub fn begins(&self) -> BeingRead {
        self.0.fetch_add(1, Ordering::AcqRel);
        BeingRead(self.clone())
    }
}

/// Просьба, с которой исполнитель ещё не кончил.
#[derive(Debug)]
pub struct BeingRead(Reading);

impl Drop for BeingRead {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::AcqRel);
    }
}

// Исполнитель запросов медиасервиса.
// Все методы обязаны возвращаться быстро: интерфейс не ждёт медиаработы, он только подаёт
// запросы и забирает готовое. По часам он за ним не смотрит: появилось событие, хоть бы и об отмене, — исполнитель обязан
// разбудить окно сам.
pub trait MediaProvider {
    // Отдаём возможности исполнителя: что он умеет и почему остальное недоступно.
    fn capabilities(&self) -> MediaCapabilities;

    // Принимаем запрос и начинаем работу: вызов не ждёт результата.
    fn submit(&mut self, request: &MediaRequest, now: MediaClock);

    /// Занят ли он чтением. Подставной файлов не читает.
    fn reading(&self) -> Reading {
        Reading::default()
    }

    // Забираем готовые события, не дожидаясь новых: вызов не блокирует кадр интерфейса.
    fn drain(&mut self, now: MediaClock, out: &mut Vec<MediaEvent>);

    // Просим прекратить работу над запросом: подтверждение придёт событием `MediaEvent::Cancelled`.
    fn cancel(&mut self, request: RequestId, reason: CancelReason, now: MediaClock);
}
