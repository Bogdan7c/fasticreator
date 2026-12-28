//! События медиасервиса: готовый результат, промежуточный прогресс, отказ и отмена.
//! Событие всегда называет запрос, к которому относится: применяет его служба, а не исполнитель.

// Импортируем устойчивый идентификатор источника.
use crate::model::ids::MediaId;
// Импортируем точное время и диапазон источника.
use crate::model::time::Time;
// Импортируем кадр: он приходит как пиксели, а не как ресурс отображения.
use super::frame::FramePicture;
// Импортируем полезную нагрузку ответов, которая не является кадром.
use super::payload::{SourceReport, Waveform};
// Импортируем идентификатор запроса, путь материала и состояние транспорта.
use super::request::{MediaPath, RequestId};
use media_engine::analysis::SoundBands;
use std::sync::Arc;

// Причина отказа исполнителя: интерфейс объясняет отказ словами, а не общим «не получилось».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaFailure {
    // Источника нет в документе или его файл недоступен.
    SourceMissing,
    // Данные материала прочитать не удалось.
    DecodeFailed,
    // Исполнитель недоступен: настоящего движка нет или он не отвечает.
    ProviderUnavailable,
}

// Причина отмены запроса: она приходит и исполнителю, и обратно вместе с подтверждением.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    // Отмену попросил пользователь.
    RequestedByUser,
    // Расчёт по источнику перестал попадать в видимую часть интерфейса: он ещё может
    // понадобиться при обратной прокрутке, поэтому отменяется без terminal-состояния.
    OutOfView,
    // Проект заменён целиком: расчёты прежнего проекта больше не нужны.
    SessionReplaced,
}

// Итог работы медиасервиса над запросом.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaEvent {
    // Готов кадр: превью проекта или миниатюра источника.
    FrameReady {
        // Запрос, на который отвечает кадр.
        request: RequestId,
        // Время, которое изображает кадр.
        at: Time,
        // Пиксели кадра.
        frame: FramePicture,
    },
    // Файл материала разобран.
    //
    // Ответ называет **путь**, а не идентификатор: разбор идёт до появления источника
    // в документе, поэтому идентификатора у него ещё нет. Кто именно просил разбор,
    // знает по идентификатору запроса.
    SourceAnalyzed {
        // Запрос, на который отвечает отчёт.
        request: RequestId,
        // Путь разобранного файла.
        path: MediaPath,
        // Что сервис узнал о материале.
        report: SourceReport,
    },
    // Готова форма волны.
    WaveformReady {
        // Запрос, на который отвечает форма волны.
        request: RequestId,
        // Источник, к которому относится форма волны.
        media: MediaId,
        // Размах амплитуды по диапазону источника.
        waveform: Waveform,
    },
    /// Звук файла разложен по частотам.
    BandsHeard {
        request: RequestId,
        media: MediaId,
        bands: Arc<SoundBands>,
    },
    // Запрос отклонён с причиной.
    Failed {
        // Запрос, который не удалось выполнить.
        request: RequestId,
        // Причина отказа.
        error: MediaFailure,
    },
    // Исполнитель подтвердил отмену запроса.
    Cancelled {
        // Отменённый запрос.
        request: RequestId,
        // Причина отмены.
        reason: CancelReason,
    },
}

// Реализация чтения события.
impl MediaEvent {
    // Отдаём запрос, к которому относится событие.
    pub const fn request(&self) -> RequestId {
        // Разбираем событие по видам: каждое называет свой запрос.
        match self {
            // Готовый кадр.
            Self::FrameReady { request, .. } => *request,
            // Разбор источника.
            Self::SourceAnalyzed { request, .. } => *request,
            // Форма волны.
            Self::WaveformReady { request, .. } => *request,
            Self::BandsHeard { request, .. } => *request,
            // Отказ.
            Self::Failed { request, .. } => *request,
            // Отмена.
            Self::Cancelled { request, .. } => *request,
        }
    }
}
