//! Запрос медиасервису: что именно просят и на какой версии документа это основано.
//! Служебные поля (идентификатор, поколение сессии, версия документа) ставит служба,
//! а не вызывающий код: иначе устаревший ответ можно было бы принять за свежий.

// Импортируем устойчивый идентификатор источника.
use crate::model::ids::{ClipId, MediaId};
// Импортируем вид потока: снимок называет, какой поток источника должен дать картинку.
use crate::model::media::MediaKind;
// Импортируем размер кадра и качество preview из настроек проекта.
use crate::model::settings::{FrameSize, PreviewQuality};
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

// Версия документа, на которой основан запрос.
// Это значение ревизии владельца документа: служба не хранит документ и не считает его версии.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentStamp(u64);

// Реализация чтения версии документа.
impl DocumentStamp {
    // Начальная версия: документ ещё не менялся.
    pub const INITIAL: Self = Self(0);

    // Собираем версию из значения ревизии владельца документа.
    pub const fn of(revision: u64) -> Self {
        // Запоминаем значение ревизии без толкования.
        Self(revision)
    }
}

// Актуальность расчёта: какие изменения делают ответ неприменимым.
// Ревизии источника здесь пока нет: источник в документе неизменяем, поэтому и отменять
// расчёт по источнику нечему. Когда источник научится меняться, у него появится своя версия.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actuality {
    // Расчёт относится к материалу источника: смена монтажа его не отменяет.
    SessionOnly,
    // Расчёт относится к изображению проекта: смена документа делает ответ неприменимым.
    SessionAndDocument,
}

// Состояние транспорта, которое просят у сервиса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportState {
    // Воспроизведение идёт.
    Playing,
    // Воспроизведение остановлено.
    Paused,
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
    pub const fn units(self) -> u32 {
        // Возвращаем объявленный объём.
        self.0
    }
}

// Неизменяемый срез композиции проекта для одного кадра preview.
//
// Снимок передаётся вместо всего `Project`: медиаконтракт видит только активные слои,
// поэтому не получает права менять документ и не зависит от выделения интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewComposition {
    // Видимые слои в порядке от нижнего к верхнему.
    layers: Vec<PreviewLayer>,
}

// Реализация снимка композиции preview.
impl PreviewComposition {
    // Собираем снимок из уже отфильтрованных и разрешённых активных слоёв.
    pub fn new(layers: Vec<PreviewLayer>) -> Self {
        // Сохраняем список без дополнительного копирования.
        Self { layers }
    }

    // Собираем пустую композицию для проекта без видимого видео.
    pub fn empty() -> Self {
        // Пустой список не выделяет память.
        Self { layers: Vec::new() }
    }

    // Отдаём слои исполнителю только на чтение.
    pub fn layers(&self) -> &[PreviewLayer] {
        // Возвращаем срез без выделения памяти.
        &self.layers
    }
}

// Полностью разрешённый слой композиции preview.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewLayer {
    // Идентификатор экземпляра сохраняется для диагностики и различимости split-клипов.
    clip: ClipId,
    // Полностью разрешённое содержимое слоя: медиа или текст.
    content: PreviewContent,
    // Время внутри источника с учётом trim и точной скорости клипа.
    source_time: Time,
    // Преобразование и смешивание слоя из стиля клипа.
    transform: PreviewTransform,
}

// Реализация чтения слоя композиции preview.
impl PreviewLayer {
    // Собираем слой из уже разрешённых данных документа.
    pub fn new(
        // Идентификатор экземпляра на таймлайне.
        clip: ClipId,
        // Содержимое слоя, уже разрешённое из документа.
        content: PreviewContent,
        // Точка кадра внутри источника или момент появления текста.
        source_time: Time,
        // Преобразование слоя.
        transform: PreviewTransform,
    ) -> Self {
        // Сохраняем снимок без обращения к документу.
        Self {
            // Адрес экземпляра нужен для кэша и диагностики.
            clip,
            // Медиа или текст не требуют доступа к `Project` у provider.
            content,
            // Точное вычисленное время остаётся частью снимка.
            source_time,
            // Визуальные параметры применяет будущий compositor.
            transform,
        }
    }

    // Отдаём идентификатор экземпляра клипа.
    pub const fn clip(&self) -> ClipId {
        // Возвращаем адрес слоя на таймлайне.
        self.clip
    }

    // Отдаём разрешённое содержимое слоя.
    pub fn content(&self) -> &PreviewContent {
        // Возвращаем содержимое без копирования строки текста или пути.
        &self.content
    }

    // Отдаём точное время чтения источника.
    pub const fn source_time(&self) -> Time {
        // Возвращаем время из снимка.
        self.source_time
    }

    // Отдаём преобразование слоя.
    pub const fn transform(&self) -> PreviewTransform {
        // Возвращаем компактное copy-значение.
        self.transform
    }
}

// Содержимое полностью разрешённого слоя preview.
#[derive(Debug, Clone, PartialEq)]
pub enum PreviewContent {
    // Кадр из источника материала.
    Media(PreviewSource),
    // Текст, который будущий compositor нарисует поверх кадра.
    Text(String),
}
// Разрешённый источник слоя preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSource {
    // Устойчивый адрес источника для диагностики и кэша декодера.
    media: MediaId,
    // Имя источника: полезно для понятной ошибки декодера.
    name: String,
    // Путь к материалу, если проект его знает.
    asset_path: Option<String>,
    // Выбранный клипом поток источника.
    stream: MediaKind,
}

// Реализация разрешённого источника preview.
impl PreviewSource {
    // Собираем источник из данных документа.
    pub fn new(
        // Устойчивый адрес материала.
        media: MediaId,
        // Подпись материала из библиотеки.
        name: String,
        // Путь к материалу остаётся отсутствующим, если источник ещё не привязан.
        asset_path: Option<String>,
        // Поток, который выбрал клип.
        stream: MediaKind,
    ) -> Self {
        // Сохраняем все данные, которые нужны провайдеру без доступа к документу.
        Self {
            media,
            name,
            asset_path,
            stream,
        }
    }

    // Отдаём устойчивый адрес материала.
    pub const fn media(&self) -> MediaId {
        // Возвращаем адрес источника.
        self.media
    }

    // Отдаём имя материала.
    pub fn name(&self) -> &str {
        // Возвращаем строку без копирования.
        &self.name
    }

    // Отдаём путь к материалу, если он известен.
    pub fn asset_path(&self) -> Option<&str> {
        // Отсутствие пути остаётся честным состоянием снимка.
        self.asset_path.as_deref()
    }

    // Отдаём выбранный поток материала.
    pub const fn stream(&self) -> MediaKind {
        // Возвращаем поток из снимка.
        self.stream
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
    pub const fn frame_size(&self) -> Option<FrameSize> {
        // Legacy source без metadata честно сохраняет отсутствие geometry.
        self.frame_size
    }
}

// Визуальные параметры слоя, перенесённые из стиля клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewTransform {
    // Масштаб слоя в процентах.
    pub scale: f32,
    // Горизонтальное смещение в пикселях кадра.
    pub pos_x: f32,
    // Вертикальное смещение в пикселях кадра.
    pub pos_y: f32,
    // Поворот в градусах.
    pub rotation: f32,
    // Непрозрачность в процентах.
    pub opacity: f32,
    // Равномерное масштабирование.
    pub uniform_scale: bool,
    // Включено ли смешивание с нижними слоями.
    pub blend: bool,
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
    // Отдать кадр изображения проекта на заданное время.
    PreviewFrame {
        // Время на таймлайне проекта.
        at: Time,
        // Размер кадра проекта: геометрия приходит из настроек, а не из константы.
        frame_size: FrameSize,
        // Качество preview берётся из настроек проекта и реально влияет на работу исполнителя.
        quality: PreviewQuality,
        // Снимок активных слоёв: изображение определяется документом и временем, не выделением.
        composition: PreviewComposition,
    },
    // Передать транспорту состояние, позицию и настройку аудиомониторинга preview.
    Transport {
        // Позиция, на которой сервис должен стоять.
        at: Time,
        // Воспроизведение идёт или остановлено.
        state: TransportState,
        // Включён ли звук preview: это не громкость какого-либо клипа.
        monitor_audio: bool,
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
            // Кадры превью.
            Self::PreviewFrame { .. } => MediaFeature::PreviewFrames,
            // Транспорт.
            Self::Transport { .. } => MediaFeature::Transport,
            // Длительные задачи.
            Self::LongTask { .. } => MediaFeature::LongTasks,
        }
    }

    // Отдаём актуальность расчёта: от неё зависит, отменяет ли ответ смена документа.
    pub const fn actuality(&self) -> Actuality {
        // Разбираем намерение по видам: монтаж влияет не на всякий расчёт.
        match self {
            // Разбор источника относится к материалу, а не к монтажу.
            Self::AnalyzeSource { .. } => Actuality::SessionOnly,
            // Миниатюра показывает материал, а не изображение проекта.
            Self::Thumbnail { .. } => Actuality::SessionOnly,
            // Форма волны относится к звуку источника.
            Self::Waveform { .. } => Actuality::SessionOnly,
            // Кадр превью изображает проект: он зависит от монтажа на это время.
            Self::PreviewFrame { .. } => Actuality::SessionAndDocument,
            // Транспорт — команда, а не расчёт: смена документа её не отменяет.
            Self::Transport { .. } => Actuality::SessionOnly,
            // Длительная задача работает со своим снимком документа.
            Self::LongTask { .. } => Actuality::SessionOnly,
        }
    }

    // Вытесняет ли этот запрос прежний: кадр и транспорт описывают только последнее состояние.
    pub fn replaces(&self, older: &Self) -> bool {
        // Вытеснение бывает только внутри вида запроса с единственным актуальным состоянием.
        matches!(
            // Новый кадр preview или новая команда транспорта вытесняет свою предшественницу.
            (older, self),
            (Self::PreviewFrame { .. }, Self::PreviewFrame { .. })
                | (Self::Transport { .. }, Self::Transport { .. })
        )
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
    // Версия документа, на которой основан запрос.
    document: DocumentStamp,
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
        // Версия документа на момент запроса.
        document: DocumentStamp,
        // Намерение вызывающего кода.
        intent: MediaIntent,
    ) -> Self {
        // Запрос хранит намерение вместе с актуальностью момента.
        Self {
            // Идентификатор запроса.
            id,
            // Поколение сессии.
            session,
            // Версия документа.
            document,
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

    // Отдаём версию документа, на которой основан запрос.
    pub const fn document(&self) -> DocumentStamp {
        // Возвращаем версию на момент запроса.
        self.document
    }

    // Отдаём намерение запроса.
    pub const fn intent(&self) -> &MediaIntent {
        // Возвращаем намерение без копирования.
        &self.intent
    }

    // Отдаём актуальность расчёта: её определяет намерение.
    pub const fn actuality(&self) -> Actuality {
        // Переспрашиваем актуальность у намерения.
        self.intent.actuality()
    }
}
