//! Полезная нагрузка ответов, которая не является кадром: отчёт об источнике и форма волны.

// Импортируем потоки материала и вид содержимого: их называет документ, а не медиасервис.
use super::request::MediaPath;
use crate::model::error::ModelError;
use crate::model::media::{FileContent, MediaKind, MediaSourceSpec, MediaStreams};
// Импортируем размер кадра: его тоже описывает модель проекта.
use crate::model::settings::{FrameRate, FrameSize};
use crate::model::source_color::SourceColor;
// Импортируем точное время и интервал: длительность источника и диапазон формы волны.
use crate::model::time::{Time, TimeRange};
use document::file_stamp::ContentMark;
use media_engine::analysis::LoudnessProfile;
use std::sync::Arc;

// Отчёт об источнике: что сервис узнал о материале при разборе.
// Это данные сервиса, а не документа: документ получает их командой `AddMediaSource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceReport {
    // Вид содержимого: видео или звук.
    kind: MediaKind,
    // Длительность материала.
    duration: Time,
    // Есть ли в материале видеопоток.
    has_video: bool,
    // Есть ли в материале звуковой поток.
    has_audio: bool,
    // Размер кадра видеопотока: у звукового файла его нет.
    frame_size: Option<FrameSize>,
    frame_rate: Option<FrameRate>,
    /// Неподвижная картинка.
    still: bool,
    color: SourceColor,
    mark: Option<ContentMark>,
}

// Реализация сборки и чтения отчёта об источнике.
// Потоки называются методами, а не позиционными признаками: вызов читается без справки.
impl SourceReport {
    // Начинаем отчёт о материале: потоков пока не найдено.
    pub const fn of(kind: MediaKind, duration: Time) -> Self {
        // Отчёт без потоков: сервис добавит то, что действительно нашёл.
        Self {
            // Вид содержимого.
            kind,
            // Длительность материала.
            duration,
            // Видеопотока нет.
            has_video: false,
            // Звукового потока нет.
            has_audio: false,
            // Размер кадра появится вместе с видеопотоком.
            frame_size: None,
            frame_rate: None,
            still: false,
            color: SourceColor::AsRecorded,
            mark: None,
        }
    }

    // Объявляем видеопоток найденным: его размер кадра становится частью отчёта.
    pub const fn with_video(self, frame_size: FrameSize) -> Self {
        // Отчёт запоминает и признак видео, и размер его кадра.
        Self {
            // Видеопоток есть: у него есть размер кадра.
            has_video: true,
            // Размер кадра видеопотока.
            frame_size: Some(frame_size),
            // Остальные поля отчёта не меняются.
            ..self
        }
    }

    /// Называет измеренную частоту кадров видео.
    pub const fn with_frame_rate(self, frame_rate: FrameRate) -> Self {
        Self {
            frame_rate: Some(frame_rate),
            ..self
        }
    }

    pub const fn frame_rate(&self) -> Option<FrameRate> {
        self.frame_rate
    }

    // Объявляем звуковой поток найденным.
    pub const fn with_audio(self) -> Self {
        // Отчёт запоминает признак звука.
        Self {
            // Звуковой поток есть.
            has_audio: true,
            // Остальные поля отчёта не меняются.
            ..self
        }
    }

    // Отдаём вид содержимого.
    /// Профиль, который назвала сама камера.
    pub const fn with_color(self, color: SourceColor) -> Self {
        Self { color, ..self }
    }

    pub const fn color(&self) -> SourceColor {
        self.color
    }

    /// По какой примете это содержимое потом узнают.
    #[must_use]
    pub const fn with_mark(self, mark: Option<ContentMark>) -> Self {
        Self { mark, ..self }
    }

    /// Неподвижная картинка: длительность в отчёте условная.
    pub const fn into_still_image(self) -> Self {
        Self {
            still: true,
            ..self
        }
    }

    pub const fn is_still(&self) -> bool {
        self.still
    }

    /// Что нашлось в самом файле: этим обновляют источник, файл которого переписали. Отказ — материала в нём нет.
    pub fn content(&self) -> Result<FileContent, ModelError> {
        let content = FileContent::new(self.streams(), self.duration())?;
        let content = content.with_mark(self.mark);
        let content = match self.frame_size {
            Some(size) => content.with_frame_size(size)?,
            None => content,
        };
        Ok(match self.frame_rate {
            Some(rate) => content.with_frame_rate(rate),
            None => content,
        })
    }

    /// Описание источника для документа: файл `path` со всем, что в нём нашлось.
    pub fn into_source(self, path: &MediaPath) -> MediaSourceSpec {
        let spec = MediaSourceSpec::new(path.file_name(), self.streams(), self.duration())
            // По пути библиотека отличит доступный файл.
            .with_path(path.as_str())
            .with_mark(self.mark)
            .with_color(self.color());
        // У звука размера кадра нет, и выдумывать его незачем.
        let spec = match self.frame_size() {
            Some(frame_size) => spec.with_video_frame_size(frame_size),
            None => spec,
        };
        let spec = match self.frame_rate() {
            Some(frame_rate) => spec.with_frame_rate(frame_rate),
            None => spec,
        };
        if self.is_still() {
            spec.into_still_image()
        } else {
            spec
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn kind(&self) -> MediaKind {
        // Возвращаем вид, названный сервисом.
        self.kind
    }

    // Отдаём длительность материала.
    pub const fn duration(&self) -> Time {
        // Возвращаем измеренную сервисом длительность.
        self.duration
    }

    // Отдаём признак видеопотока.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn has_video(&self) -> bool {
        // Возвращаем признак наличия видео.
        self.has_video
    }

    // Отдаём признак звукового потока.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn has_audio(&self) -> bool {
        // Возвращаем признак наличия звука.
        self.has_audio
    }

    // Отдаём потоки материала: по ним из отчёта собирают источник документа.
    pub const fn streams(self) -> MediaStreams {
        // Потоки названы при сборке отчёта: это подтверждение разбора, а не догадка по имени.
        MediaStreams {
            video: self.has_video,
            audio: self.has_audio,
        }
    }

    // Отдаём размер кадра видеопотока.
    pub const fn frame_size(&self) -> Option<FrameSize> {
        // Возвращаем размер кадра или отсутствие видео.
        self.frame_size
    }
}

// Одна точка формы волны: размах амплитуды на равной доле диапазона.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveformPeak {
    // Наименьшая амплитуда в доле диапазона.
    min: f32,
    // Наибольшая амплитуда в доле диапазона.
    max: f32,
}

// Реализация чтения точки формы волны.
impl WaveformPeak {
    // Собираем точку формы волны.
    pub const fn new(min: f32, max: f32) -> Self {
        // Запоминаем размах амплитуды.
        Self { min, max }
    }

    // Отдаём наименьшую амплитуду.
    pub const fn min(&self) -> f32 {
        // Возвращаем нижнюю границу размаха.
        self.min
    }

    // Отдаём наибольшую амплитуду.
    pub const fn max(&self) -> f32 {
        // Возвращаем верхнюю границу размаха.
        self.max
    }
}

// Форма волны: размах амплитуды по равным долям запрошенного диапазона источника.
#[derive(Debug, Clone, PartialEq)]
pub struct Waveform {
    // Диапазон источника, к которому относится форма волны.
    range: TimeRange,
    // Размах амплитуды по долям диапазона, от начала к концу.
    peaks: Vec<WaveformPeak>,
    /// Громкость того же файла: его слушают один раз и для картинки, и для автоматики.
    loudness: Arc<LoudnessProfile>,
}

// Реализация сборки и чтения формы волны.
impl Waveform {
    // Собираем форму волны из готовых точек.
    pub fn new(range: TimeRange, peaks: Vec<WaveformPeak>) -> Self {
        // Запоминаем диапазон и точки: порядок точек задаёт сервис.
        Self {
            range,
            peaks,
            loudness: Arc::default(),
        }
    }

    pub fn with_loudness(self, loudness: LoudnessProfile) -> Self {
        Self {
            loudness: Arc::new(loudness),
            ..self
        }
    }

    pub const fn loudness(&self) -> &Arc<LoudnessProfile> {
        &self.loudness
    }

    // Отдаём диапазон источника.
    pub const fn range(&self) -> TimeRange {
        // Возвращаем диапазон, к которому относится расчёт.
        self.range
    }

    // Отдаём точки формы волны.
    pub fn peaks(&self) -> &[WaveformPeak] {
        // Возвращаем точки без копирования.
        &self.peaks
    }
}
