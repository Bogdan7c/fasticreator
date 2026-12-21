//! Запрос медиасервису: что именно просят и на какой версии документа это основано.
//! Служебные поля (идентификатор, поколение сессии, версия документа) ставит служба,
//! а не вызывающий код: иначе устаревший ответ можно было бы принять за свежий.

// Импортируем устойчивый идентификатор источника.
use crate::model::ids::MediaId;
// Импортируем размер кадра и качество preview из настроек проекта.
use crate::model::settings::FrameSize;
// Импортируем точное время и диапазон источника.
use crate::model::time::{Time, TimeRange};
// Импортируем раздел работы: по нему проверяются возможности исполнителя.
use super::capability::MediaFeature;

// Идентификатор запроса: им помечены все ответы и отмена.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(u64);

// Реализация чтения идентификатора запроса.
impl RequestId {
    // Собираем идентификатор из номера: номер выдаёт очередь службы.
    pub(super) const fn of(number: u64) -> Self {
        // Запоминаем выданный номер.
        Self(number)
    }

    // Собираем идентификатор прямо из номера: так его строят тесты, которым не нужна служба.
    #[cfg(test)]
    pub(crate) const fn of_test(number: u64) -> Self {
        // Запоминаем заданный номер.
        Self(number)
    }
}

// Поколение сессии медиасервиса: растёт, когда проект заменён целиком.
// Ответ прежнего поколения к новому проекту не относится и не применяется.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionGeneration(u64);

// Реализация смены поколения сессии.
impl SessionGeneration {
    // Первое поколение: приложение открыло проект и ещё ничего не заменяло.
    pub const FIRST: Self = Self(0);

    // Следующее поколение: проект заменён, прежние расчёты к нему не относятся.
    pub(super) const fn next(self) -> Self {
        // Счётчик растёт на единицу и не повторяет прежние значения.
        Self(self.0 + 1)
    }
}

// Путь к файлу материала, который просят разобрать.
//
// Отдельный тип, а не голая строка: путь приходит из системного диалога и обязан быть непустым.
// Так у запроса не бывает пустого пути, а вызывающий код не проверяет это перед каждым вызовом.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaPath(String);

// Реализация сборки и чтения пути материала.
impl MediaPath {
    // Собираем путь из строки: пустой путь файлом не является.
    pub fn new(path: &str) -> Result<Self, MediaPathError> {
        // Путь из одних пробелов не указывает ни на какой файл.
        if path.trim().is_empty() {
            // Отказ называет причину, а не молча подставляет пустое значение.
            return Err(MediaPathError::Empty);
        }
        // Сохраняем путь как есть: нормализует его тот, кто выбирал файл.
        Ok(Self(path.to_string()))
    }

    // Отдаём путь к файлу материала.
    pub fn as_str(&self) -> &str {
        // Возвращаем путь без копирования.
        &self.0
    }

    // Отдаём имя файла без каталогов: им подписывается карточка библиотеки.
    pub fn file_name(&self) -> &str {
        // Отделяем последний компонент пути; хвостовой разделитель каталогом не считается.
        self.0
            .rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            // Путь из одного разделителя не бывает: он отклоняется при сборке.
            .unwrap_or(&self.0)
    }
}

// Причина отказа собрать путь материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPathError {
    // Путь пустой или состоит из пробелов.
    Empty,
}

// Объём длительной задачи в условных единицах: по нему считается прогресс.
// Снимок и параметры конкретной работы остаются у её владельца (`export` или
// `app::auto_caption`), чтобы общий media service не получил доступ к документу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskWork(u32);
// Реализация чтения объёма задачи.
impl TaskWork {
    // Собираем объём задачи из числа единиц работы.
    pub const fn of_units(units: u32) -> Self {
        // Запоминаем объявленный объём работы.
        Self(units)
    }

    // Отдаём число единиц работы.
    #[cfg(test)]
    pub const fn units(self) -> u32 {
        // Возвращаем объявленный объём.
        self.0
    }
}

// Разрешённый source для работы с отдельным материалом вне контекста проекта.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMediaSource {
    // Устойчивый адрес остаётся ключом кэшей и событий библиотеки.
    media: MediaId,
    // Валидированный путь копируется в запрос, потому что provider не имеет права читать `Project`.
    asset_path: Option<MediaPath>,
    // Подтверждённая геометрия видеопотока, если она известна source.
    frame_size: Option<FrameSize>,
}

// Реализация owned descriptor материала для thumbnail и waveform provider work.
impl ResolvedMediaSource {
    // Начинаем descriptor с устойчивого адреса без выдуманных path или geometry.
    pub const fn new(media: MediaId) -> Self {
        // Старый или вручную созданный source может не иметь дополнительной metadata.
        Self {
            // Адрес всегда известен документу.
            media,
            // Путь добавляется отдельно, когда source привязан к файлу.
            asset_path: None,
            // Геометрия добавляется только после подтверждённого video report.
            frame_size: None,
        }
    }

    // Приписываем descriptor валидированный путь, по которому настоящий provider откроет материал.
    pub fn with_asset_path(mut self, asset_path: MediaPath) -> Self {
        // Тип MediaPath уже исключил пустую или состоящую из пробелов строку.
        self.asset_path = Some(asset_path);
        // Возвращаем descriptor для намерения запроса.
        self
    }

    // Приписываем descriptor intrinsic geometry видеопотока.
    pub const fn with_video_frame_size(mut self, frame_size: FrameSize) -> Self {
        // Отсутствие geometry выражается тем, что этот intent-method не вызван.
        self.frame_size = Some(frame_size);
        // Возвращаем descriptor для намерения запроса.
        self
    }

    // Отдаём стабильный адрес source.
    pub const fn media(&self) -> MediaId {
        // Идентификатор нужен consumer-у результата и provider-кэшу.
        self.media
    }

    // Отдаём валидированный путь к файлу, если документ им располагает.
    pub const fn asset_path(&self) -> Option<&MediaPath> {
        // Provider получает только owned snapshot, а не заимствование Project.
        self.asset_path.as_ref()
    }

    // Отдаём подтверждённую geometry видеопотока, если она была в отчёте.
    #[cfg(test)]
    pub const fn frame_size(&self) -> Option<FrameSize> {
        // Legacy source без metadata честно сохраняет отсутствие geometry.
        self.frame_size
    }
}

// Что просят у медиасервиса: только намерение, без служебных полей.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaIntent {
    // Разобрать файл материала: длительность, потоки и пригодность.
    //
    // Разбор идёт по **пути**, а не по идентификатору источника: до разбора источника в документе
    // ещё нет. Так расширение файла не выдаётся за подтверждённый кодек — вид содержимого
    // и длительность называет исполнитель после настоящей (сегодня — синтетической) проверки.
    AnalyzeSource {
        // Путь к файлу материала, выбранному пользователем.
        path: MediaPath,
    },
    // Отдать миниатюру разрешённого source на заданном времени.
    Thumbnail {
        // Owned snapshot даёт provider-у путь и intrinsic geometry без доступа к Project.
        source: ResolvedMediaSource,
        // Время внутри источника.
        at: Time,
        // Размер миниатюры, который просит вызывающий код.
        size: FrameSize,
    },
    // Отдать форму волны разрешённого source по заданному диапазону.
    Waveform {
        // Owned snapshot даёт provider-у путь без доступа к Project.
        source: ResolvedMediaSource,
        // Диапазон источника, для которого нужна форма волны.
        range: TimeRange,
    },
    // Запустить длительную задачу: прогресс, отмена и итог приходят событиями.
    LongTask {
        // Объявленный объём работы.
        work: TaskWork,
    },
}

// Реализация свойств намерения.
impl MediaIntent {
    // Отдаём раздел работы: по нему служба проверяет возможности исполнителя.
    pub const fn feature(&self) -> MediaFeature {
        // Разбираем намерение по видам: каждое относится к своему разделу.
        match self {
            // Разбор источника.
            Self::AnalyzeSource { .. } => MediaFeature::SourceAnalysis,
            // Миниатюры.
            Self::Thumbnail { .. } => MediaFeature::Thumbnails,
            // Форма волны.
            Self::Waveform { .. } => MediaFeature::Waveform,
            // Длительные задачи.
            Self::LongTask { .. } => MediaFeature::LongTasks,
        }
    }
}

// Запрос медиасервису: намерение вместе со служебной актуальностью.
// Поле версии документа здесь всегда одно: релевантные ревизии источника появятся вместе
// с изменяемыми источниками, а не «на будущее» сейчас.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRequest {
    // Идентификатор запроса: им помечены ответы и отмена.
    id: RequestId,
    // Поколение сессии: ответ прежнего проекта не применяется к новому.
    session: SessionGeneration,
    // Что именно просят у исполнителя.
    intent: MediaIntent,
}

// Реализация сборки и чтения запроса.
impl MediaRequest {
    // Собираем запрос: служебные поля ставит служба в момент постановки в очередь.
    pub(super) const fn new(
        // Идентификатор, выданный очередью.
        id: RequestId,
        // Поколение сессии на момент запроса.
        session: SessionGeneration,
        // Намерение вызывающего кода.
        intent: MediaIntent,
    ) -> Self {
        // Запрос хранит намерение вместе с актуальностью момента.
        Self {
            // Идентификатор запроса.
            id,
            // Поколение сессии.
            session,
            // Намерение.
            intent,
        }
    }

    // Отдаём идентификатор запроса.
    pub const fn id(&self) -> RequestId {
        // Возвращаем выданный идентификатор.
        self.id
    }

    // Отдаём поколение сессии, в котором запрос поставлен.
    pub const fn session(&self) -> SessionGeneration {
        // Возвращаем поколение на момент запроса.
        self.session
    }

    // Отдаём намерение запроса.
    pub const fn intent(&self) -> &MediaIntent {
        // Возвращаем намерение без копирования.
        &self.intent
    }
}
