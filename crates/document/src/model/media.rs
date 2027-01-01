//! Медиаисточники документа: файлы, из которых берут материал клипы.
//! Источник живёт в документе отдельно от клипа: один файл может дать много клипов,
//! а клип хранит только ссылку на источник по устойчивому `MediaId`.

// Импортируем причину отказа модели: источник тоже валидируется.
use crate::file_stamp::ContentMark;
use crate::model::creative::EffectStack;
use crate::model::difference::{Compare, DocumentObject, Property};
use crate::model::error::ModelError;
use crate::model::inherit::{Inherit, Way, merge_listed, pick};
use crate::model::wanted::{Picked, TakesOrder};
// Импортируем устойчивые идентификаторы: реестр адресует источники, а план удаления — клипы.
use crate::model::ids::{ClipId, MediaId};
// Импортируем размер видеокадра: library thumbnail берёт пропорции из источника, не из проекта.
use crate::model::settings::{FrameRate, FrameSize};

// Сессионные адреса содержимого отделены от данных источника.
mod content;
mod parts;
pub use content::KnownContent;
use content::{ContentRevision, RevisionSequence};
pub use content::{MadeFrom, MediaContentKey, MediaRevision, PictureKey};
// Импортируем точное время: длительность источника — это время документа.
use crate::model::shared::{Shared, points_to_shared};
use crate::model::source_color::SourceColor;
use crate::model::time::Time;
use crate::model::weight::{PartsApart, whole};

// Вид содержимого источника: определяет, что можно делать с материалом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем виды источников нейтральными именами.
pub enum MediaKind {
    // Видеофайл: у него есть собственные кадры и длительность.
    Video,
    // Звуковой файл: у него есть собственная длительность.
    Audio,
}

essence::essence! {
    enum MediaKind { Video, Audio }
}

// Потоки материала: что реально есть в файле.
// У видеозаписи обычно есть и звук, а у звукового файла — только звук. Один источник
// описывает весь файл целиком, а клип выбирает, какой из потоков он берёт со временем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaStreams {
    // В файле есть видеопоток.
    pub video: bool,
    // В файле есть звуковой поток.
    pub audio: bool,
}

// Реализация сборки потоков: правилом пользуется и источник, и отчёт разбора.
impl MediaStreams {
    // Потоки одного вида: так описаны материалы набора данных и чистые файлы.
    pub const fn only(kind: MediaKind) -> Self {
        // Разбираем вид материала по потокам.
        match kind {
            // Видеофайл объявляет только видео.
            MediaKind::Video => Self {
                video: true,
                audio: false,
            },
            // Звуковой файл объявляет только звук.
            MediaKind::Audio => Self {
                video: false,
                audio: true,
            },
        }
    }

    // Есть ли в файле материал такого вида.
    pub const fn has(self, kind: MediaKind) -> bool {
        // Разбираем вид материала по потокам.
        match kind {
            // Видео требует видеопотока.
            MediaKind::Video => self.video,
            // Звук требует звукового потока.
            MediaKind::Audio => self.audio,
        }
    }

    // Основной вид материала: им подписывается карточка в библиотеке.
    pub const fn primary(self) -> MediaKind {
        // Видеопоток важнее звукового: файл с кадрами показывают как ролик.
        if self.video {
            MediaKind::Video
        } else {
            MediaKind::Audio
        }
    }
}

/// Что нашли в файле: всё, что источник знает о нём самом. Имя, путь и профиль цвета сюда не входят: их выбирал человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileContent {
    streams: MediaStreams,
    duration: Time,
    frame_size: Option<FrameSize>,
    frame_rate: Option<FrameRate>,
    mark: Option<ContentMark>,
}

impl FileContent {
    /// Отказы те же, что у нового источника.
    pub fn new(streams: MediaStreams, duration: Time) -> Result<Self, ModelError> {
        if duration.ticks() <= 0 {
            return Err(ModelError::ZeroMediaDuration);
        }
        if !streams.video && !streams.audio {
            return Err(ModelError::EmptyStreams);
        }
        Ok(Self {
            streams,
            duration,
            frame_size: None,
            frame_rate: None,
            mark: None,
        })
    }

    /// По какой примете это содержимое потом узнают. `None` — её не снимали.
    #[must_use]
    pub const fn with_mark(self, mark: Option<ContentMark>) -> Self {
        Self { mark, ..self }
    }

    pub const fn mark(&self) -> Option<ContentMark> {
        self.mark
    }

    pub fn with_frame_size(self, frame_size: FrameSize) -> Result<Self, ModelError> {
        if !self.streams.video {
            return Err(ModelError::FrameSizeWithoutVideo);
        }
        Ok(Self {
            frame_size: Some(frame_size),
            ..self
        })
    }

    #[must_use]
    pub const fn with_frame_rate(self, frame_rate: FrameRate) -> Self {
        Self {
            frame_rate: Some(frame_rate),
            ..self
        }
    }

    pub const fn streams(&self) -> MediaStreams {
        self.streams
    }

    pub const fn duration(&self) -> Time {
        self.duration
    }

    pub const fn frame_size(&self) -> Option<FrameSize> {
        self.frame_size
    }

    pub const fn frame_rate(&self) -> Option<FrameRate> {
        self.frame_rate
    }
}

/// Сколько материала источника берут его клипы и какие потоки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UsedMaterial {
    pub until: Time,
    pub streams: MediaStreams,
}

/// Медиаисточник: файл и его собственные данные, которые не зависят от монтажа. Копируется указателем: библиотека на
/// тысячи файлов уходит в каждый снимок документа.
#[derive(Clone, PartialEq)]
pub struct MediaSource(Shared<parts::MediaSource>);

points_to_shared!(MediaSource => parts::MediaSource);

// Реализация создания и чтения источника.
impl MediaSource {
    // Создаём источник с проверкой имени и длительности.
    pub fn new(
        // Идентификатор, выданный владельцем документа.
        id: MediaId,
        // Имя источника для интерфейса.
        name: &str,
        // Потоки материала: что реально есть в файле.
        streams: MediaStreams,
        // Полная длительность источника.
        duration: Time,
    ) -> Result<Self, ModelError> {
        // Пустое имя нельзя показать в библиотеке: отказываем честно.
        if name.trim().is_empty() {
            return Err(ModelError::EmptyMediaName);
        }
        // Источник без длительности не содержит материала.
        if duration.ticks() <= 0 {
            return Err(ModelError::ZeroMediaDuration);
        }
        // Источник без потоков не может дать ни одного клипа: ссылаться на него было бы
        // заведомо нечем, поэтому отказываем при сборке, а не при вставке клипа.
        if !streams.video && !streams.audio {
            return Err(ModelError::EmptyStreams);
        }
        // Собираем проверенный источник: потоки приходят из подтверждённого разбора.
        Ok(parts::MediaSource {
            // Идентификатор пришёл от владельца документа.
            id,
            // Имя копируем в owned-строку.
            name: name.to_string(),
            // Потоки материала сохраняются вместе с прочими данными.
            streams,
            // Длительность источника сохраняем как точное время.
            duration,
            // Геометрия появляется только из отчёта разбора или файла проекта.
            frame_size: None,
            frame_rate: None,
            still: false,
            color: SourceColor::AsRecorded,
            // Путь ставится отдельным шагом: он появляется, когда файл выбран и разобран.
            asset_path: None,
            // Новый источник начинает с исходной ревизии: содержимого ещё никто не менял.
            revision: ContentRevision::new(),
            content: KnownContent::default(),
            corrections: EffectStack::default(),
        }
        .into())
    }

    // Записываем в источник путь к файлу материала.
    // Путь хранит документ, а доступность файла — факт окружения: на диске файла может не быть,
    // и это не повод выбрасывать источник из проекта.
    pub fn with_asset_path(mut self, path: &str) -> Result<Self, ModelError> {
        // Пустой путь ни на что не указывает: молча превращать его в «пути нет» нельзя.
        if path.trim().is_empty() {
            return Err(ModelError::EmptyAssetPath);
        }
        // Сохраняем путь как есть: нормализует его тот, кто выбирал файл.
        self.asset_path = Some(path.to_string());
        // Возвращаем источник вместе с записанным путём.
        Ok(self)
    }

    // Перепривязываем источник к выбранному файлу, не меняя его ID, потоки или монтаж.
    // Доступность пути проверяет SaveFlow: модель хранит именно документный факт привязки.
    //
    // Ревизия содержимого растёт ровно тогда, когда привязка действительно изменилась:
    // посчитанное по прежнему файлу перестаёт быть результатом этого источника.
    pub(crate) fn relink_asset_path(&mut self, path: &str) -> Result<bool, ModelError> {
        if path.trim().is_empty() {
            return Err(ModelError::EmptyAssetPath);
        }
        if self.asset_path.as_deref() == Some(path) {
            return Ok(false);
        }
        self.asset_path = Some(path.to_owned());
        // Прежние миниатюра и форма волны относятся к другому файлу и больше не актуальны.
        self.revision.advance();
        // Что за файл там лежит, скажет тот, кто его прочтёт.
        self.content.moves();
        Ok(true)
    }

    /// Примета содержимого, каким файл видели в последний раз. `None` — ещё не знаем.
    pub fn content_mark(&self) -> Option<ContentMark> {
        self.content.now()
    }

    /// К какому содержимому относится посчитанное, у которого своей приметы нет.
    pub fn first_content_mark(&self) -> Option<ContentMark> {
        self.content.first()
    }

    /// По этому ли содержимому посчитано то, что помнит примету `mark`. `None` — посчитали раньше, чем приметы стали записывать.
    pub fn made_from(&self, mark: Option<ContentMark>) -> MadeFrom {
        self.content.made_from(mark)
    }

    /// Файл не меняли, а примету с него сняли только теперь. Известной это не меняет, и посчитанное остаётся верным.
    pub(crate) fn recognize(&mut self, mark: ContentMark) -> bool {
        let is_new = self.content.now().is_none();
        if is_new {
            self.content.is_seen(mark);
        }
        is_new
    }

    /// Каким содержимое видно сейчас, что бы о нём ни знали раньше.
    pub(crate) fn sees(&mut self, now: ContentMark) {
        self.content.is_seen(now);
    }

    /// Каким стал файл, который подменили под прежним именем. `None` — в нём то же, что и в первый раз, или его ещё не смотрели.
    pub fn replaced_by(&self) -> Option<ContentMark> {
        self.content.replaced_by()
    }

    /// Что о содержимом записано в файле проекта.
    pub(crate) fn known_content(&self) -> KnownContent {
        self.content
    }

    #[must_use]
    pub(crate) fn with_content(mut self, content: KnownContent) -> Self {
        self.content = content;
        self
    }

    /// Файл под прежним путём теперь другой: посчитанное по нему больше не о нём, что бы внутри ни оказалось. `found` — что в нём нашли; `None` — прочесть его не вышло,
    /// и описание остаётся прежним.
    pub(crate) fn renew(&mut self, found: Option<FileContent>) {
        self.revision.advance();
        self.content
            .is_rewritten(found.and_then(|found| found.mark));
        let Some(found) = found else {
            return;
        };
        self.streams = found.streams;
        // У картинки это привычная длина её клипа, а не длина файла.
        if !self.still {
            self.duration = found.duration;
        }
        self.frame_size = found.frame_size;
        self.frame_rate = found.frame_rate;
    }

    /// Материала не меньше, чем до этого места, и эти потоки в нём есть.
    pub(crate) fn reaches(&mut self, used: UsedMaterial) {
        self.duration = self.duration.max(used.until);
        self.streams.video |= used.streams.video;
        self.streams.audio |= used.streams.audio;
    }

    /// Другой ли это файл: путь, устройство или само содержимое под прежним именем.
    fn has_other_file_than(&self, other: &Self) -> bool {
        self.content_key() != other.content_key()
            || (self.streams, self.duration, self.still)
                != (other.streams, other.duration, other.still)
            || (self.frame_size, self.frame_rate) != (other.frame_size, other.frame_rate)
            || self.asset_path != other.asset_path
    }

    #[must_use]
    pub(crate) fn with_corrections(mut self, corrections: EffectStack) -> Self {
        self.corrections = corrections;
        self
    }

    /// Правки, которые получает каждый клип этого файла.
    pub fn corrections(&self) -> &EffectStack {
        &self.corrections
    }

    pub(crate) fn corrections_mut(&mut self) -> &mut EffectStack {
        &mut self.corrections
    }

    pub fn with_color(mut self, color: SourceColor) -> Self {
        self.color = color;
        self
    }

    pub(crate) fn set_color(&mut self, color: SourceColor) {
        self.color = color;
    }

    /// Каким профилем проявляется картинка файла.
    pub fn color(&self) -> SourceColor {
        self.color
    }

    /// Помечает источник неподвижной картинкой.
    pub fn into_still_image(mut self) -> Self {
        self.still = true;
        self
    }

    /// Неподвижная картинка: её клипы — стоп-кадры любой длины.
    pub fn is_still(&self) -> bool {
        self.still
    }

    pub fn with_frame_rate(mut self, frame_rate: FrameRate) -> Self {
        self.frame_rate = Some(frame_rate);
        self
    }

    pub fn frame_rate(&self) -> Option<FrameRate> {
        self.frame_rate
    }

    // Записываем подтверждённую геометрию видеопотока.
    pub fn with_frame_size(mut self, frame_size: FrameSize) -> Result<Self, ModelError> {
        // Звуковой источник не может владеть размером видеокадра.
        if !self.streams.video {
            return Err(ModelError::FrameSizeWithoutVideo);
        }
        // Сохраняем точную геометрию источника для preview assets и сериализации.
        self.frame_size = Some(frame_size);
        // Возвращаем источник с подтверждённой геометрией.
        Ok(self)
    }

    // Отдаём идентификатор источника.
    pub fn id(&self) -> MediaId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём имя источника для библиотеки и подписей.
    pub fn name(&self) -> &str {
        // Возвращаем имя без копирования: оно принадлежит документу.
        &self.name
    }

    // Отдаём длительность источника: это длительность источника, а не длина клипа.
    pub fn duration(&self) -> Time {
        // Возвращаем полное время материала.
        self.duration
    }

    // Отдаём основной вид материала: им подписывается карточка библиотеки.
    pub fn kind(&self) -> MediaKind {
        // Основной вид выводится из потоков: файл с кадрами показывают как ролик.
        self.streams.primary()
    }

    // Отдаём потоки материала: по ним клип выбирает, какой материал он берёт.
    pub fn streams(&self) -> MediaStreams {
        // Потоки называет источник: один материал может дать много клипов.
        self.streams
    }

    // Отдаём подтверждённую геометрию видеопотока, если разбор её назвал.
    pub fn frame_size(&self) -> Option<FrameSize> {
        // Optional значение сохраняет совместимость со старыми и вручную созданными источниками.
        self.frame_size
    }

    // Отдаём путь к файлу материала, если он записан.
    pub fn asset_path(&self) -> Option<&str> {
        // Отсутствие пути значит «источник ещё не привязан к файлу».
        self.asset_path.as_deref()
    }

    // Отдаём адрес содержимого: им подписывается результат расчёта по источнику.
    pub fn content_key(&self) -> MediaContentKey {
        // Адрес складывается из устойчивого идентификатора и ревизии привязки.
        let revision: MediaRevision = self.revision.current();
        MediaContentKey::new(self.id, revision)
    }
    /// Адрес картинки: кроме содержимого, она зависит от профиля цвета.
    pub fn picture_key(&self) -> PictureKey {
        PictureKey::new(self.content_key(), self.color)
    }
}

// Описание нового медиаисточника: то, что команда добавления передаёт владельцу документа.
//
// Описание нужно потому, что источник собирается из четырёх разных величин, и позиционный
// вызов из четырёх значений читался бы как загадка. Путь к файлу необязателен: источник без пути
// (наборы данных и тесты) описывает материал, файла у которого ещё нет.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSourceSpec {
    // Имя источника для библиотеки и подписей.
    name: String,
    // Потоки материала: что подтвердил разбор, а не имя файла.
    streams: MediaStreams,
    // Полная длительность материала: её подтвердил разбор, а не имя файла.
    duration: Time,
    // Геометрия видеопотока, если её подтвердил разбор.
    frame_size: Option<FrameSize>,
    /// Средняя частота кадров видео, как её измерил разбор.
    frame_rate: Option<FrameRate>,
    /// Неподвижная картинка.
    still: bool,
    color: SourceColor,
    // Путь к файлу материала, если источник пришёл из файла.
    asset_path: Option<String>,
    mark: Option<ContentMark>,
}

// Реализация сборки описания источника.
impl MediaSourceSpec {
    // Описываем источник без файла: так собираются материалы наборов данных и тестов.
    pub fn new(
        // Имя источника для интерфейса.
        name: &str,
        // Потоки материала: что подтвердил разбор.
        streams: MediaStreams,
        // Полная длительность материала.
        duration: Time,
    ) -> Self {
        // Собираем описание без пути: файл за источником не закреплён.
        Self {
            // Копируем имя в owned-строку.
            name: name.to_string(),
            // Потоки материала определяют, какие клипы вправе ссылаться на источник.
            streams,
            // Длительность материала пришла от вызывающего кода.
            duration,
            // Источник без отчёта не придумывает собственную геометрию.
            frame_size: None,
            frame_rate: None,
            still: false,
            color: SourceColor::AsRecorded,
            // Пути нет: источник не привязан к файлу.
            asset_path: None,
            mark: None,
        }
    }

    /// По какой примете содержимое файла потом узнают. `None` — её не снимали.
    #[must_use]
    pub const fn with_mark(mut self, mark: Option<ContentMark>) -> Self {
        self.mark = mark;
        self
    }

    pub const fn mark(&self) -> Option<ContentMark> {
        self.mark
    }

    // Приписываем описанию путь к файлу материала.
    pub fn with_path(
        mut self,
        // Путь к файлу материала.
        path: &str,
    ) -> Self {
        // Сохраняем путь как есть: он проверяется при сборке источника.
        self.asset_path = Some(path.to_string());
        // Возвращаем описание для цепочки вызовов.
        self
    }

    pub const fn with_frame_rate(mut self, frame_rate: FrameRate) -> Self {
        self.frame_rate = Some(frame_rate);
        self
    }

    pub const fn frame_rate(&self) -> Option<FrameRate> {
        self.frame_rate
    }

    // Приписываем описанию подтверждённую геометрию видеопотока.
    pub const fn with_video_frame_size(mut self, frame_size: FrameSize) -> Self {
        // Отсутствие geometry выражается тем, что этот intent-method не вызван.
        self.frame_size = Some(frame_size);
        // Возвращаем описание для цепочки вызовов.
        self
    }

    pub const fn with_color(mut self, color: SourceColor) -> Self {
        self.color = color;
        self
    }

    pub const fn color(&self) -> SourceColor {
        self.color
    }

    /// Помечает материал неподвижной картинкой.
    pub const fn into_still_image(mut self) -> Self {
        self.still = true;
        self
    }

    pub const fn is_still(&self) -> bool {
        self.still
    }

    // Отдаём имя источника.
    pub fn name(&self) -> &str {
        // Возвращаем имя без копирования: владелец описания решает, что с ним делать.
        &self.name
    }

    // Отдаём потоки материала: по ним описывают дорожки, на которые встанут клипы.
    pub const fn streams(&self) -> MediaStreams {
        // Потоки сохранены в описании вместе с прочими данными.
        self.streams
    }

    // Отдаём длительность материала.
    pub const fn duration(&self) -> Time {
        // Возвращаем подтверждённую длительность, а не длину клипа.
        self.duration
    }

    // Отдаём геометрию видеопотока, если она пришла из разбора или файла проекта.
    pub const fn frame_size(&self) -> Option<FrameSize> {
        // Optional значение не заставляет старые документы выдумывать пропорции источника.
        self.frame_size
    }

    // Отдаём путь к файлу материала, если он известен.
    pub fn asset_path(&self) -> Option<&str> {
        // Отсутствие пути значит «файл ещё не закреплён за источником».
        self.asset_path.as_deref()
    }
}

// Причина отказа при удалении источника из документа.
// Причины не сливаются в один общий отказ: «нет источника» и «источник занят» требуют
// от интерфейса разных слов и разных действий.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaOpError {
    // Источника с таким идентификатором в документе нет.
    SourceNotFound,
    // На источник ссылаются клипы: политика удаления запретила его убирать.
    SourceInUse,
    // Новый путь пуст: источник оставлен без изменений.
    EmptyAssetPath,
    /// Профиль цвета назначают файлу без картинки.
    NoPicture,
}

// Политика удаления источника из библиотеки.
//
// Это единственное место, где записано, что делать, когда материал уже стоит на таймлайне.
// Поведение безопасное: пока политика одна, монтаж невозможно разрушить случайным удалением.
// Новый вариант (например, «удалять вместе с клипами») добавляется одним местом:
// планирование в [`MediaRemovalPlan`] и исполнение в `Project::remove_media_source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaRemovalPolicy {
    // Источник, на который ссылаются клипы, не удаляется: интерфейс объяснит причину.
    #[default]
    RefuseWhenInUse,
}

// Итог проверки перед удалением источника: свободен он или занят клипами.
//
// Это read-only ответ модели: интерфейс показывает по нему причину, а решение принимает
// политика удаления. Клипы перечисляются точно, а не счётчиком: по ним интерфейс называет
// пользователю, что именно держит источник. Отсутствующий источник в этот перечень не входит:
// «источника нет» — отдельный ответ, а не разновидность свободного источника.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaRemovalPlan {
    // На источник никто не ссылается: удаление пройдёт.
    Free,
    // На источник ссылаются клипы: их идентификаторы и решают судьбу удаления.
    InUse {
        // Клипы всех дорожек, которые берут материал из этого источника.
        clips: Vec<ClipId>,
    },
}

// Реализация чтения плана удаления.
impl MediaRemovalPlan {
    // Отдаём клипы, которые держат источник: у свободного источника их нет.
    pub fn blocking_clips(&self) -> &[ClipId] {
        // Разбираем оба состояния честно, без сравнения значений перечисления в панели.
        match self {
            // Свободный источник ничего не держит.
            Self::Free => &[],
            // Занятый источник возвращает точный список клипов.
            Self::InUse { clips } => clips,
        }
    }

    // Применяем политику удаления к состоянию источника.
    pub fn allows_removal(&self, policy: MediaRemovalPolicy) -> bool {
        // Разбираем политику по видам: каждый вариант сам решает, что делать с занятым источником.
        match policy {
            // Безопасная политика: занятый источник не удаляется.
            MediaRemovalPolicy::RefuseWhenInUse => self.blocking_clips().is_empty(),
        }
    }
}

// Реестр источников документа: владеет источниками и следит за уникальностью идентификаторов.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaLibrary {
    // Источники в порядке добавления: порядок не влияет на адресацию, она идёт по идентификатору.
    sources: Shared<Vec<MediaSource>>,
    // Снимки реестра разделяют выдачу адресов: ни relink, ни новый source после Undo
    // не переиспользуют ключ результата оставленной ветки истории.
    content_revisions: RevisionSequence,
}

// Реализация наполнения и поиска по реестру.
impl MediaLibrary {
    // Отдаём все источники в порядке добавления: файлу проекта нужен полный список.
    pub fn sources(&self) -> &[MediaSource] {
        // Порядок добавления сохраняется: он же попадает в файл проекта.
        &self.sources
    }

    // Добавляем источник, не допуская повторного идентификатора.
    pub(crate) fn add(&mut self, mut source: MediaSource) -> Result<(), ModelError> {
        // Повторный идентификатор сломал бы адресацию клипов на источник.
        if self.get(source.id()).is_some() {
            return Err(ModelError::DuplicateMediaId);
        }
        // Только принятый источник получает новый адрес содержимого текущей сессии.
        source.revision = ContentRevision::allocated_by(&self.content_revisions);
        // Кладём источник в конец списка.
        self.sources.push(source);
        // Явно подтверждаем успешное добавление.
        Ok(())
    }

    // Находим источник по идентификатору.
    pub fn get(&self, id: MediaId) -> Option<&MediaSource> {
        // Линейный поиск достаточен: реестр небольшой, а порядок добавления сохраняется.
        self.sources.iter().find(|source| source.id() == id)
    }

    // Находим источник для document-owned операции; UI не получает mutable source напрямую.
    pub(crate) fn get_mut(&mut self, id: MediaId) -> Option<&mut MediaSource> {
        let place = self.sources.iter().position(|source| source.id() == id)?;
        self.sources.get_mut(place)
    }

    /// Одна ли это память: ответ стоит сравнения указателей.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.sources.is_same(&other.sources)
    }

    /// Байты источников, которых у `other` нет.
    pub(crate) fn weight_apart(&self, other: &Self, parts: &mut PartsApart) -> usize {
        if self.sources.is_same(&other.sources) {
            return 0;
        }
        let own = self.sources.iter().enumerate();
        let own = own.map(|(place, source)| {
            let known = other.sources.get(place);
            if known.is_some_and(|known| known.is_same(source)) {
                return 0;
            }
            parts.compare(&**source, known.map(|known| &**known));
            whole(&**source)
        });
        let list = self.sources.capacity() * size_of::<MediaSource>();
        list + own.sum::<usize>()
    }

    /// Возвращает общими с `before` источники, которые правка не изменила. Файл, переписанный под прежним именем, с виду равен прежнему, а содержимое у него другое: таким его и
    /// оставляют.
    pub(crate) fn rejoin(&mut self, before: &Self) {
        if self.sources.is_same(&before.sources) {
            return;
        }
        for place in 0..self.sources.len() {
            if let Some(known) = before.sources.get(place)
                && !self.sources[place].is_same(known)
                && self.sources[place] == *known
                && self.sources[place].content_key() == known.content_key()
                && self.sources[place].content.is_same(known.content)
            {
                self.sources[place] = known.clone();
            }
        }
        let has_all = self.sources.len() == before.sources.len();
        let mut pairs = self.sources.iter().zip(before.sources.iter());
        if has_all && pairs.all(|(own, known)| own.is_same(known)) {
            self.sources = before.sources.clone();
        }
    }

    /// Берёт у `now` выбранное: новые и убранные файлы, имя, общие правки. Остальное приходит от разбора вместе с самим
    /// файлом, поэтому и берётся вместе.
    pub(crate) fn take(&mut self, now: &Self, picked: Picked<'_>) {
        if self.is_same(now) {
            return;
        }
        let take = |own: &MediaSource, now: &MediaSource| {
            let object = DocumentObject::Media(own.id());
            let is_of_file = |property: &Property| *property != Property::Field("name");
            let changed = now.changed_since(own).into_iter().filter(is_of_file);
            let is_relinked = changed.into_iter().any(|own| picked.takes(object, own));
            let mut taken = if is_relinked { now } else { own }.clone();
            let takes_name = picked.takes(object, Property::Field("name"));
            let name = if takes_name { now } else { own }.name.clone();
            let mut corrections = own.corrections.clone();
            corrections.take(&now.corrections, picked.order_of(object, "effects"), picked);
            if taken.name != name || taken.corrections != corrections {
                taken.name = name;
                taken.corrections = corrections;
            }
            taken
        };
        let lists = [self.sources(), now.sources()];
        let sources = picked.listed(
            lists,
            MediaSource::id,
            DocumentObject::Media,
            TakesOrder::No,
            take,
        );
        self.sources = sources.into();
    }

    /// Файлы двух правок. Имя, профиль цвета и общие правки файла меняют порознь, а остальное приходит от разбора вместе с самим файлом: его берут у того, кто указал другой путь, а
    /// если путь прежний — у того, кто застал под ним другое содержимое.
    pub(crate) fn merged(&self, then: &Self, now: &Self) -> Self {
        if self.is_same(then) {
            return now.clone();
        }
        let lists = [self, then, now].map(|library| library.sources.as_slice());
        let merge = |own: &MediaSource, was: &MediaSource, now: &MediaSource| {
            let is_moved = |side: &MediaSource| side.asset_path != was.asset_path;
            let is_other = |side: &MediaSource| side.has_other_file_than(was);
            let takes_own = match (is_moved(own), is_moved(now)) {
                (true, _) => true,
                (false, true) => false,
                // Один и тот же файл застали оба: верят тому, кто смотрел позже.
                (false, false) if is_other(own) && is_other(now) => {
                    own.content_key().revision() >= now.content_key().revision()
                }
                (false, false) => is_other(own),
            };
            let (taken, other) = if takes_own { (own, now) } else { (now, own) };
            let mut merged = taken.clone();
            // Файл тот же, а примету с него успел снять только один.
            if merged.content_key() == other.content_key() {
                let known = merged.content.or(other.content);
                if !known.is_same(merged.content) {
                    merged.content = known;
                }
            }
            let color = pick(&own.color, &was.color, &now.color);
            if merged.color != color {
                merged.color = color;
            }
            let name = pick(&own.name, &was.name, &now.name);
            let corrections =
                own.corrections
                    .inherited(&was.corrections, &now.corrections, Way::Edits);
            if merged.name != name || merged.corrections != corrections {
                merged.name = name;
                merged.corrections = corrections;
            }
            merged
        };
        Self {
            sources: merge_listed(lists, MediaSource::id, merge).into(),
            content_revisions: self.content_revisions.clone(),
        }
    }

    pub(crate) fn sources_mut(&mut self) -> impl Iterator<Item = &mut MediaSource> {
        self.sources.iter_mut()
    }

    // Убираем источник из реестра и возвращаем его вызывающему коду.
    //
    // Реестр не решает, можно ли удалять источник: это дело политики удаления
    // (`Project::remove_media_source`), которая сначала проверяет ссылки клипов.
    pub(crate) fn remove(&mut self, id: MediaId) -> Option<MediaSource> {
        // Ищем позицию источника: удаление идёт по идентификатору, а не по номеру в списке.
        let position = self.sources.iter().position(|source| source.id() == id)?;
        // Извлекаем источник из реестра: порядок остальных сохраняется.
        Some(self.sources.remove(position))
    }
}

// Тесты медиаисточников: валидация и уникальность идентификаторов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля источников.
    use super::*;
    // Импортируем счётчик идентификаторов документа.
    use crate::model::ids::IdAllocator;

    // Проверяем, что источник с пустым именем или нулевой длительностью отклоняется.
    #[test]
    // Тест валидации источника.
    fn invalid_sources_are_rejected() {
        // Создаём счётчик идентификаторов.
        let mut ids = IdAllocator::default();
        // Собираем корректную длительность для проверок.
        let duration = Time::try_from_secs_f64(4.0).unwrap();
        // Пустое имя не описывает источник.
        assert_eq!(
            MediaSource::new(
                ids.media(),
                "   ",
                MediaStreams::only(MediaKind::Video),
                duration,
            ),
            Err(ModelError::EmptyMediaName)
        );
        // Нулевая длительность не описывает материал.
        assert_eq!(
            MediaSource::new(
                ids.media(),
                "clip.mp4",
                MediaStreams::only(MediaKind::Video),
                Time::ZERO
            ),
            Err(ModelError::ZeroMediaDuration)
        );
    }

    // Проверяем, что geometry сохраняется только у source с видеопотоком.
    #[test]
    fn source_frame_size_requires_a_video_stream() {
        // Создаём валидный portrait размер видеокадра.
        let portrait = FrameSize::new(1080, 1920).expect("positive source frame size");
        // Видеоматериал сохраняет geometry для thumbnail requests.
        let video = MediaSource::new(
            MediaId::from_value(1),
            "portrait.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(1),
        )
        .expect("valid video source")
        .with_frame_size(portrait)
        .expect("video source accepts its geometry");
        assert_eq!(video.frame_size(), Some(portrait));
        // Звуковой source не может притворяться носителем video geometry.
        let audio = MediaSource::new(
            MediaId::from_value(2),
            "sound.wav",
            MediaStreams::only(MediaKind::Audio),
            Time::from_ticks(1),
        )
        .expect("valid audio source")
        .with_frame_size(portrait);
        assert_eq!(audio, Err(ModelError::FrameSizeWithoutVideo));
    }

    // Проверяем, что перепривязка к другому файлу меняет адрес содержимого источника.
    #[test]
    fn relink_changes_the_content_key_only_when_the_file_changes() {
        // Источник с путём: так выглядит материал, пришедший из импорта.
        let mut source = MediaSource::new(
            MediaId::from_value(1),
            "shot.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(1),
        )
        .expect("valid video source")
        .with_asset_path("/media/shot.mp4")
        .expect("non-empty path is valid");
        // Адрес содержимого до перепривязки.
        let before = source.content_key();
        // Идентификатор источника при перепривязке не меняется: клипы остаются на месте.
        assert_eq!(before.revision(), MediaRevision::INITIAL);
        // Перепривязка на тот же путь ничего не меняет: это не изменение документа.
        assert_eq!(source.relink_asset_path("/media/shot.mp4"), Ok(false));
        assert_eq!(source.content_key(), before);
        // Перепривязка на другой файл даёт новый адрес: прежняя миниатюра не актуальна.
        assert_eq!(
            source.relink_asset_path("/media/shot-restored.mp4"),
            Ok(true)
        );
        let after = source.content_key();
        assert_ne!(after, before);
        // Тот же идентификатор с новой ревизией: адресация клипов не пострадала.
        assert_eq!(after.media(), before.media());
        assert_eq!(after.revision().value(), MediaRevision::INITIAL.value() + 1);
        // Пустой путь отклоняется: источник остаётся привязанным к прежнему файлу.
        assert_eq!(
            source.relink_asset_path("  "),
            Err(ModelError::EmptyAssetPath)
        );
        assert_eq!(source.content_key(), after);
    }

    // Проверяем, что реестр не принимает источник с занятым идентификатором.
    #[test]
    // Тест уникальности идентификаторов источников.
    fn duplicate_source_id_is_rejected() {
        // Создаём счётчик и один идентификатор.
        let mut ids = IdAllocator::default();
        // Запоминаем идентификатор первого источника.
        let media_id = ids.media();
        // Готовим длительность для обоих источников.
        let duration = Time::try_from_secs_f64(4.0).unwrap();
        // Создаём реестр источников.
        let mut library = MediaLibrary::default();
        // Первый источник добавляется успешно.
        let first = MediaSource::new(
            media_id,
            "first.mp4",
            MediaStreams::only(MediaKind::Video),
            duration,
        )
        .unwrap();
        assert_eq!(library.add(first), Ok(()));
        // Второй источник с тем же идентификатором отклоняется.
        let second = MediaSource::new(
            media_id,
            "second.mp4",
            MediaStreams::only(MediaKind::Audio),
            duration,
        )
        .unwrap();
        assert_eq!(library.add(second), Err(ModelError::DuplicateMediaId));
        // В реестре остался ровно один источник.
        assert!(library.get(media_id).is_some());
    }
}
