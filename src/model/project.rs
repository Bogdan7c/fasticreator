//! Проект и таймлайн: дорожки, клипы и правила монтажа как чистые данные.
//! Никакого egui здесь нет: панели получают эти типы и меняют документ только через методы владельца.
//!
//! Два правила времени, на которых держится вся модель:
//! 1. У клипа хранится диапазон на таймлайне, точка входа в источник и скорость.
//! 2. Диапазон источника не хранится отдельным полем, а выводится из первых двух,
//!    поэтому в документе нет двух противоречащих друг другу значений времени.

// Импортируем стиль клипа: внешний вид живёт отдельно от времени.
use crate::model::clip_style::ClipStyle;
// Импортируем причину отказа модели: производные величины клипа тоже проверяются.
use crate::model::error::ModelError;
// Импортируем устойчивые идентификаторы документа.
use crate::model::ids::{ClipId, IdAllocator, MediaId, TrackId};
// Импортируем реестр медиаисточников и вид содержимого.
use crate::model::media::{MediaKind, MediaLibrary, MediaSource};
// Импортируем точную дробь для скорости клипа.
use crate::model::rational::Rational;
// Импортируем настройки проекта: размер кадра, частоту кадров и звук.
use crate::model::settings::ProjectSettings;
// Импортируем точную модель времени и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Тип дорожки: чем она является по смыслу монтажа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем виды дорожек нейтральными именами.
pub enum TrackKind {
    // Основная видеодорожка с миниатюрами.
    Video,
    // Узкая дорожка подписей и заголовков.
    Text,
    // Аудиодорожка с волной.
    Audio,
}

// Сколько тысячных долей множителя хранит скорость: слайдер не должен давать «мусорные» дроби.
const SPEED_SCALE: u64 = 1000;

// Постоянная положительная скорость клипа.
// Значение означает, сколько секунд источника приходится на одну секунду таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Speed {
    // Точное отношение «секунды источника / секунды таймлайна», всегда положительное.
    ratio: Rational,
}

// Реализация создания и чтения скорости.
impl Speed {
    // Обычная скорость: секунда источника равна секунде таймлайна.
    pub const NORMAL: Self = Self {
        // Скорость 1x как точная дробь.
        ratio: Rational::whole(1),
    };

    // Создаём скорость из множителя интерфейса: 0.5x, 1.25x, 2x.
    pub fn from_multiplier(multiplier: f32) -> Result<Self, ModelError> {
        // Нечисловой, нулевой и отрицательный множитель скоростью не является.
        if !multiplier.is_finite() || multiplier <= 0.0 {
            return Err(ModelError::InvalidSpeed);
        }
        // Переводим множитель в тысячные доли: так слайдер даёт предсказуемые значения.
        let thousandths = (multiplier * SPEED_SCALE as f32).round();
        // Значение меньше половины тысячной не задаёт положительную скорость.
        if thousandths < 1.0 {
            return Err(ModelError::InvalidSpeed);
        }
        // Собираем точную дробь скорости из тысячных долей.
        let ratio = Rational::new(thousandths as u64, SPEED_SCALE)
            // Дробь нуля уже отсечена проверкой выше.
            .filter(|ratio| !ratio.is_zero())
            .ok_or(ModelError::InvalidSpeed)?;
        // Возвращаем скорость с точным отношением.
        Ok(Self { ratio })
    }

    // Отдаём точное отношение для арифметики времени.
    pub const fn ratio(self) -> Rational {
        // Возвращаем сохранённую дробь.
        self.ratio
    }

    // Отдаём множитель для интерфейса.
    pub fn multiplier(self) -> f32 {
        // Переводим точную дробь в число: инспектору нужны проценты, а не тики.
        self.ratio.as_f64() as f32
    }

    // Готовим подпись скорости без округления до целого: "0.5x", "1.25x", "2x".
    pub fn label(self) -> String {
        // Показываем точное отношение как десятичную подпись.
        format!("{}x", self.ratio.as_label())
    }
}

// Содержимое клипа: на что именно ссылается экземпляр на таймлайне.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipContent {
    // Экземпляр медиаисточника документа: сам файл остаётся отдельным объектом.
    Media(MediaId),
    // Собственный текст проекта: он не притворяется файлом и не требует источника.
    Text {
        // Текст, который покажет клип.
        text: String,
    },
}

// Описание нового клипа: то, что команда вставки передаёт владельцу документа.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipSpec {
    // Подпись клипа: имя источника или название текста.
    name: String,
    // Содержимое клипа: медиаисточник или собственный текст.
    content: ClipContent,
    // Диапазон клипа на таймлайне: полуоткрытый `[начало, конец)`.
    timeline: TimeRange,
    // Точка входа в содержимое.
    source_start: Time,
    // Постоянная положительная скорость.
    speed: Speed,
}

// Реализация описаний для двух видов содержимого.
impl ClipSpec {
    // Описываем медиаклип: экземпляр уже существующего источника.
    pub fn media(
        // Подпись клипа в интерфейсе.
        name: &str,
        // Источник, из которого берётся материал.
        source: MediaId,
        // Диапазон клипа на таймлайне.
        timeline: TimeRange,
        // Точка входа в источник.
        source_start: Time,
        // Скорость воспроизведения.
        speed: Speed,
    ) -> Self {
        // Собираем описание медиаклипа.
        Self {
            // Копируем подпись в owned-строку.
            name: name.to_string(),
            // Ссылка на источник вместо копии файла.
            content: ClipContent::Media(source),
            // Диапазон уже проверен типом.
            timeline,
            // Точка входа в источник.
            source_start,
            // Постоянная скорость клипа.
            speed,
        }
    }

    // Описываем текстовый клип: источника и точки входа у него нет.
    pub fn text(
        // Подпись клипа в интерфейсе.
        name: &str,
        // Текст, который покажет клип.
        text: &str,
        // Диапазон клипа на таймлайне.
        timeline: TimeRange,
    ) -> Self {
        // Собираем описание текстового клипа.
        Self {
            // Копируем подпись в owned-строку.
            name: name.to_string(),
            // Текст живёт прямо в документе, а не в мнимом файле.
            content: ClipContent::Text {
                // Копируем текст в owned-строку.
                text: text.to_string(),
            },
            // Диапазон уже проверен типом.
            timeline,
            // У текста нет материала, поэтому точка входа нулевая.
            source_start: Time::ZERO,
            // Текст идёт с обычной скоростью.
            speed: Speed::NORMAL,
        }
    }
}

// Клип: экземпляр содержимого на таймлайне плюс его внешний вид.
// Сравнение нужно проверкам: простая отрисовка не должна менять документ.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    // Устойчивый идентификатор: не меняется при разрезе, перемещении и сохранении.
    id: ClipId,
    // Человекочитаемая подпись клипа.
    name: String,
    // На что ссылается клип: медиаисточник или собственный текст.
    content: ClipContent,
    // Диапазон клипа на таймлайне.
    timeline: TimeRange,
    // Точка входа в содержимое.
    source_start: Time,
    // Постоянная положительная скорость.
    speed: Speed,
    // Внешний вид клипа, который крутит инспектор.
    style: ClipStyle,
}

// Реализация чтения клипа и его времени.
impl Clip {
    // Собираем клип по описанию и идентификатору, выданному документом.
    fn from_spec(id: ClipId, spec: ClipSpec) -> Self {
        // Переносим поля описания в клип и даём ему нейтральный внешний вид.
        Self {
            // Идентификатор пришёл от владельца документа.
            id,
            // Подпись из описания.
            name: spec.name,
            // Содержимое из описания.
            content: spec.content,
            // Диапазон на таймлайне из описания.
            timeline: spec.timeline,
            // Точка входа в содержимое.
            source_start: spec.source_start,
            // Постоянная скорость.
            speed: spec.speed,
            // Новый клип стартует с нейтральным видом.
            style: ClipStyle::default(),
        }
    }

    // Отдаём устойчивый идентификатор клипа.
    pub const fn id(&self) -> ClipId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём подпись клипа.
    pub fn name(&self) -> &str {
        // Возвращаем подпись как срез без копирования.
        &self.name
    }

    // Отдаём содержимое клипа: медиаисточник или собственный текст.
    #[allow(dead_code)]
    // Разрешаем неиспользование: текстовую панель подключит шаг 17.
    pub fn content(&self) -> &ClipContent {
        // Возвращаем содержимое без копирования.
        &self.content
    }

    // Отдаём источник, на который ссылается клип, если он медийный.
    pub fn media_source(&self) -> Option<MediaId> {
        // Различаем два вида содержимого честно, без признака «похоже на файл».
        match &self.content {
            // Медиаклип помнит, из какого источника взят материал.
            ClipContent::Media(source) => Some(*source),
            // Текстовый клип источника не имеет.
            ClipContent::Text { .. } => None,
        }
    }

    // Отдаём диапазон клипа на таймлайне.
    pub const fn timeline(&self) -> TimeRange {
        // Возвращаем полуоткрытый интервал клипа.
        self.timeline
    }

    // Отдаём начало клипа на таймлайне.
    pub const fn start(&self) -> Time {
        // Начало хранится в диапазоне клипа.
        self.timeline.start()
    }

    // Отдаём конец клипа на таймлайне: сам конец в клип не входит.
    pub const fn end(&self) -> Time {
        // Конец хранится в диапазоне клипа.
        self.timeline.end()
    }

    // Считаем длительность клипа на таймлайне.
    pub const fn duration(&self) -> Time {
        // Длительность положительна по построению диапазона.
        self.timeline.duration()
    }

    // Отдаём точку входа в содержимое.
    pub const fn source_start(&self) -> Time {
        // Возвращаем сохранённую точку входа.
        self.source_start
    }

    // Отдаём диапазон источника: он выведен из длины клипа и скорости.
    pub fn source_range(&self) -> TimeRange {
        // Начало и конец согласованы по построению: длина всегда не меньше одного тика.
        TimeRange::assume(self.source_start, self.source_end())
    }

    // Отдаём постоянную скорость клипа.
    pub const fn speed(&self) -> Speed {
        // Возвращаем сохранённую скорость.
        self.speed
    }

    // Отдаём внешний вид клипа.
    pub const fn style(&self) -> &ClipStyle {
        // Возвращаем стиль без копирования.
        &self.style
    }

    // Отдаём внешний вид клипа для изменения инспектором.
    pub fn style_mut(&mut self) -> &mut ClipStyle {
        // Возвращаем стиль для правок свойств.
        &mut self.style
    }

    // Меняем скорость, сохраняя диапазон источника.
    // Именно так работает монтаж: точка входа и выход из материала остаются теми же,
    // а длина клипа на таймлайне пересчитывается.
    pub fn set_speed(&mut self, speed: Speed) {
        // Запоминаем длительность источника до изменения записи.
        let source_duration = self.source_range().duration();
        // Новая длина на таймлайне: длительность источника, делённая на новую скорость.
        let timeline_duration = source_duration.divided_saturating(speed.ratio());
        // Считаем новый конец клипа от прежнего начала с насыщением на границе времени.
        let end = Time::from_ticks(
            self.start()
                .ticks()
                .saturating_add(timeline_duration.ticks()),
        );
        // Записываем скорость и длину вместе: порознь они противоречили бы друг другу.
        self.speed = speed;
        // Диапазон на таймлайне получает вычисленный конец.
        self.timeline = TimeRange::assume(self.timeline.start(), end);
    }

    // Считаем конец потреблённой части источника.
    fn source_end(&self) -> Time {
        // Длительность материала — длина клипа на таймлайне, умноженная на скорость.
        let consumed = self.duration().multiplied_saturating(self.speed.ratio());
        // Складываем тики с насыщением: у границы i64 документ не хранит значений.
        Time::from_ticks(self.source_start.ticks().saturating_add(consumed.ticks()))
    }

    // Считаем точку входа в источник для правой части разреза в момент `at`.
    fn source_start_after(&self, at: Time) -> Time {
        // Офсет точки разреза внутри клипа: обе границы неотрицательны, вычитание безопасно.
        let offset = Time::from_ticks(at.ticks() - self.start().ticks());
        // Переводим офсет таймлайна в офсет источника через скорость клипа.
        let consumed = offset.multiplied_saturating(self.speed.ratio());
        // Складываем тики с насыщением: значения у границы i64 в документе недостижимы.
        Time::from_ticks(self.source_start.ticks().saturating_add(consumed.ticks()))
    }
}

// Ошибка команды монтажа с причиной, которую UI может обработать без догадок.
// Причины не сливаются в один общий отказ: интерфейсу важно их различать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOpError {
    // Дорожки с таким идентификатором больше нет.
    TrackNotFound,
    // Клипа с таким идентификатором больше нет.
    ClipNotFound,
    // Заблокированную дорожку нельзя менять командами таймлайна.
    TrackLocked,
    // Клип ссылается на источник, которого нет в документе.
    MediaSourceNotFound,
    // Клип забирает из источника больше, чем в нём есть.
    SourceRangeExceedsMedia,
    // Точка входа в источник отрицательная.
    NegativeSourceStart,
    // Точка разреза стоит на границе клипа или вне его.
    SplitPointOutsideClip,
}

// Дорожка: заголовок слева плюс список клипов справа.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    // Устойчивый идентификатор дорожки.
    id: TrackId,
    // Тип дорожки определяет высоту и цвет.
    kind: TrackKind,
    // Подпись дорожки, например "V1" или "A1".
    name: String,
    // Клипы в порядке возрастания начала на таймлайне.
    clips: Vec<Clip>,
    // Видна ли дорожка (глаз в заголовке).
    visible: bool,
    // Заблокирована ли дорожка (замок в заголовке).
    locked: bool,
    // Приглушена ли дорожка (только для аудио).
    muted: bool,
}

// Реализация создания и чтения дорожки.
impl Track {
    // Создаём пустую дорожку заданного типа и имени.
    fn new(id: TrackId, kind: TrackKind, name: &str) -> Self {
        // Собираем структуру с пустым списком клипов.
        Self {
            // Идентификатор пришёл от владельца документа.
            id,
            // Сохраняем тип дорожки.
            kind,
            // Копируем имя в owned-строку.
            name: name.to_string(),
            // Начинаем с пустого списка клипов.
            clips: Vec::new(),
            // Новая дорожка видима по умолчанию.
            visible: true,
            // Новая дорожка не заблокирована.
            locked: false,
            // Новая дорожка не приглушена.
            muted: false,
        }
    }

    // Отдаём устойчивый идентификатор дорожки.
    pub const fn id(&self) -> TrackId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём тип дорожки.
    pub const fn kind(&self) -> TrackKind {
        // Возвращаем тип, определяющий высоту и цвет дорожки.
        self.kind
    }

    // Отдаём подпись дорожки.
    pub fn name(&self) -> &str {
        // Возвращаем подпись без копирования.
        &self.name
    }

    // Отдаём клипы дорожки в порядке времени.
    pub fn clips(&self) -> &[Clip] {
        // Возвращаем срез клипов без копирования.
        &self.clips
    }

    // Находим клип дорожки по устойчивому идентификатору.
    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        // Ищем клип по идентификатору, а не по позиции в списке.
        self.clips.iter().find(|clip| clip.id() == clip_id)
    }

    // Проверяем, узкая ли это дорожка (текст или эффект).
    pub fn is_narrow(&self) -> bool {
        // Текстовые дорожки компактнее видео и аудио.
        self.kind == TrackKind::Text
    }

    // Отдаём признак видимости дорожки.
    pub const fn visible(&self) -> bool {
        // Возвращаем флаг глаза в заголовке.
        self.visible
    }

    // Отдаём признак блокировки дорожки.
    pub const fn locked(&self) -> bool {
        // Возвращаем флаг замка в заголовке.
        self.locked
    }

    // Отдаём признак приглушения дорожки.
    pub const fn muted(&self) -> bool {
        // Возвращаем флаг динамика в заголовке.
        self.muted
    }

    // Вставляем клип, сохраняя порядок дорожки по времени.
    fn insert_clip(&mut self, clip: Clip) {
        // Ищем первый клип, который начинается позже нового.
        let later = self
            .clips
            .iter()
            .position(|existing| existing.start() > clip.start());
        // Вставляем перед найденным клипом либо в конец дорожки.
        match later {
            // Нашли более поздний клип: встаём перед ним.
            Some(position) => self.clips.insert(position, clip),
            // Все клипы начинаются раньше: новый идёт в конец.
            None => self.clips.push(clip),
        }
    }

    // Находим позицию клипа в списке дорожки.
    fn position_of(&self, clip_id: ClipId) -> Option<usize> {
        // Позиция нужна только для удаления и разреза внутри владельца.
        self.clips.iter().position(|clip| clip.id() == clip_id)
    }
}

// Проект: весь документ монтажа — настройки, источники, дорожки и счётчик идентификаторов.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    // Настройки размера кадра, частоты кадров и звука.
    settings: ProjectSettings,
    // Реестр медиаисточников: клипы ссылаются на них по идентификатору.
    media: MediaLibrary,
    // Дорожки в порядке отображения сверху вниз.
    tracks: Vec<Track>,
    // Выдача идентификаторов живёт в документе: значения не повторяются после сохранения.
    ids: IdAllocator,
}

// Реализация владельца документа: создание, поиск и команды монтажа.
impl Project {
    // Создаём пустой документ с настройками проекта.
    pub fn new(settings: ProjectSettings) -> Self {
        // Собираем документ без дорожек и источников, но со счётчиком идентификаторов.
        Self {
            // Настройки пришли от вызывающего кода.
            settings,
            // Реестр источников пуст.
            media: MediaLibrary::default(),
            // Дорожек в новом документе нет.
            tracks: Vec::new(),
            // Счётчик начинает выдачу с первого значения.
            ids: IdAllocator::default(),
        }
    }

    // Отдаём настройки проекта.
    pub const fn settings(&self) -> ProjectSettings {
        // Возвращаем размер кадра, частоту кадров и параметры звука.
        self.settings
    }

    // Добавляем медиаисточник и отдаём его идентификатор.
    pub fn add_media_source(
        &mut self,
        // Имя источника для библиотеки и подписей.
        name: &str,
        // Вид содержимого: видео или звук.
        kind: MediaKind,
        // Полная длительность источника.
        duration: Time,
    ) -> Result<MediaId, ModelError> {
        // Выдаём идентификатор источнику.
        let id = self.ids.media();
        // Собираем источник с проверкой имени и длительности.
        let source = MediaSource::new(id, name, kind, duration)?;
        // Кладём источник в реестр документа.
        self.media.add(source)?;
        // Возвращаем идентификатор для привязки клипов.
        Ok(id)
    }

    // Добавляем пустую дорожку и отдаём её идентификатор.
    pub fn add_track(
        &mut self,
        // Тип новой дорожки.
        kind: TrackKind,
        // Подпись дорожки в заголовке.
        name: &str,
    ) -> TrackId {
        // Выдаём идентификатор дорожке.
        let id = self.ids.track();
        // Собираем пустую дорожку.
        let track = Track::new(id, kind, name);
        // Ставим дорожку в конец списка отображения.
        self.tracks.push(track);
        // Возвращаем идентификатор, чтобы дальше ставить на дорожку клипы.
        id
    }

    // Отдаём дорожки в порядке отображения.
    pub fn tracks(&self) -> &[Track] {
        // Возвращаем срез дорожек без копирования.
        &self.tracks
    }

    // Добавляем клип на дорожку и отдаём его идентификатор.
    pub fn add_clip(
        &mut self,
        // Дорожка, на которую встаёт клип.
        track_id: TrackId,
        // Описание нового клипа.
        spec: ClipSpec,
    ) -> Result<ClipId, ClipOpError> {
        // Собираем клип до изменения документа: отказ не оставит частичных правок.
        let clip = Clip::from_spec(self.ids.clip(), spec);
        // Проверяем содержимое: ссылку на источник и доступный диапазон материала.
        self.validate_clip_content(&clip)?;
        // Запоминаем идентификатор до передачи клипа дорожке.
        let clip_id = clip.id();
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Не даём менять клипы на заблокированной дорожке.
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Вставляем клип с сохранением порядка дорожки по времени.
        track.insert_clip(clip);
        // Возвращаем идентификатор, чтобы интерфейс выделил новый клип.
        Ok(clip_id)
    }

    // Находим клип по идентификатору: адресация не зависит от позиции в списках.
    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        // Ищем клип по всем дорожкам документа.
        self.tracks.iter().find_map(|track| track.clip(clip_id))
    }

    // Находим клип по идентификатору для изменения.
    pub fn clip_mut(&mut self, clip_id: ClipId) -> Option<&mut Clip> {
        // Ищем клип по всем дорожкам и отдаём его для правок свойств.
        self.tracks
            .iter_mut()
            .find_map(|track| track.clips.iter_mut().find(|clip| clip.id() == clip_id))
    }

    // Считаем общее число клипов во всех дорожках.
    pub fn clip_count(&self) -> usize {
        // Суммируем длины списков клипов по дорожкам.
        self.tracks.iter().map(|track| track.clips.len()).sum()
    }

    // Считаем длительность последовательности.
    //
    // Политика одна и описана явно: длительность проекта — это максимум конца клипа
    // по ВСЕМ дорожкам. Видео, звук и титры учитываются одинаково, пустой проект
    // имеет нулевую длительность, а «главным» не назначается первый видеоклип.
    pub fn content_duration(&self) -> Time {
        // Собираем концы всех клипов всех дорожек и берём максимум.
        self.tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .map(Clip::end)
            .max()
            // Пустой документ не имеет длительности содержимого.
            .unwrap_or(Time::ZERO)
    }

    // Удаляем клип по идентификатору и возвращаем его вызывающему коду.
    pub fn delete_clip(&mut self, clip_id: ClipId) -> Result<Clip, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём изменить содержимое заблокированной дорожки.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим позицию клипа внутри дорожки.
        let Some(position) = self.tracks[track_index].position_of(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Удаляем и возвращаем именно тот клип, который выбрал пользователь.
        Ok(self.tracks[track_index].clips.remove(position))
    }

    // Разрезаем клип в позиции `at` и отдаём идентификатор правой части.
    pub fn split_clip(&mut self, clip_id: ClipId, at: Time) -> Result<ClipId, ClipOpError> {
        // Находим дорожку, которой принадлежит клип.
        let Some(track_index) = self.track_index_of_clip(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Не даём резать клипы на заблокированной дорожке.
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим позицию клипа внутри дорожки.
        let Some(position) = self.tracks[track_index].position_of(clip_id) else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Читаем исходный клип, чтобы построить обе части.
        let original = &self.tracks[track_index].clips[position];
        // Точка разреза обязана лежать строго внутри: обе части должны остаться непустыми.
        if !original.timeline().contains(at) || at == original.start() {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        // Правая часть копирует содержимое, скорость и внешний вид исходного клипа.
        let mut right = original.clone();
        // Идентификатор новой части выдаём заново: это отдельный клип, а не копия.
        right.id = self.ids.clip();
        // Правая часть занимает время от точки разреза до прежнего конца.
        right.timeline = TimeRange::assume(at, original.end());
        // Вход в источник продолжается там, где остановилась левая часть.
        right.source_start = original.source_start_after(at);
        // Левая часть заканчивается ровно в точке разреза.
        self.tracks[track_index].clips[position].timeline = TimeRange::assume(original.start(), at);
        // Запоминаем идентификатор правой части до вставки в список.
        let right_id = right.id();
        // Правая часть встаёт сразу за левой, порядок дорожки по времени сохраняется.
        self.tracks[track_index].clips.insert(position + 1, right);
        // Возвращаем идентификатор, чтобы интерфейс выделил новую часть.
        Ok(right_id)
    }

    // Переключить видимость дорожки через её владельца-модель.
    pub fn toggle_track_visibility(&mut self, track_id: TrackId) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг видимости найденной дорожки.
        track.visible = !track.visible;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }

    // Переключить блокировку дорожки через её владельца-модель.
    pub fn toggle_track_lock(&mut self, track_id: TrackId) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг блокировки найденной дорожки.
        track.locked = !track.locked;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }

    // Переключить приглушение аудиодорожки через её владельца-модель.
    pub fn toggle_track_mute(&mut self, track_id: TrackId) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.track_mut(track_id) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг приглушения найденной дорожки.
        track.muted = !track.muted;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }

    // Находим дорожку по идентификатору для изменения.
    fn track_mut(&mut self, track_id: TrackId) -> Option<&mut Track> {
        // Ищем дорожку по идентификатору, а не по позиции в списке.
        self.tracks.iter_mut().find(|track| track.id() == track_id)
    }

    // Находим индекс дорожки, которой принадлежит клип.
    fn track_index_of_clip(&self, clip_id: ClipId) -> Option<usize> {
        // Дорожка нужна, чтобы проверить блокировку и изменить список клипов.
        self.tracks
            .iter()
            .position(|track| track.clip(clip_id).is_some())
    }

    // Проверяем содержимое клипа до вставки в документ.
    fn validate_clip_content(&self, clip: &Clip) -> Result<(), ClipOpError> {
        // Отрицательная точка входа не описывает материал.
        if clip.source_start().is_negative() {
            return Err(ClipOpError::NegativeSourceStart);
        }
        // Текстовый клип не ссылается на источник: проверять больше нечего.
        let Some(source_id) = clip.media_source() else {
            return Ok(());
        };
        // Клип на отсутствующий источник не должен попадать в документ.
        let Some(source) = self.media.get(source_id) else {
            return Err(ClipOpError::MediaSourceNotFound);
        };
        // Клип не может забрать из источника больше, чем в нём есть.
        if clip.source_range().end() > source.duration() {
            return Err(ClipOpError::SourceRangeExceedsMedia);
        }
        // Все проверки пройдены.
        Ok(())
    }
}

// Тесты модели: идентификаторы, диапазоны, скорость и длительность последовательности.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля проекта.
    use super::*;
    // Импортируем настройки проекта для сборки тестовых документов.
    use crate::model::settings::{FrameRate, FrameSize};

    // Переводим секунды теста в точное время документа.
    fn seconds(value: f64) -> Time {
        // Нечисловых значений в тестах нет, поэтому ошибка означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста должны быть числом")
    }

    // Собираем полуоткрытый интервал из секунд.
    fn range(start: f64, end: f64) -> TimeRange {
        // Интервалы тестов корректны по построению.
        TimeRange::new(seconds(start), seconds(end)).expect("интервал теста должен быть корректным")
    }

    // Создаём документ с одним источником и одной видеодорожкой.
    fn project_with_source(source_duration_secs: f64) -> (Project, MediaId, TrackId) {
        // Создаём пустой документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Добавляем источник нужной длительности.
        let source = project
            .add_media_source("test.mp4", MediaKind::Video, seconds(source_duration_secs))
            .expect("источник теста должен добавиться");
        // Добавляем видеодорожку для клипов.
        let track = project.add_track(TrackKind::Video, "V1");
        // Возвращаем документ, источник и дорожку.
        (project, source, track)
    }

    // Кладём на дорожку медиаклип и возвращаем его идентификатор.
    fn add_clip(
        project: &mut Project,
        track: TrackId,
        source: MediaId,
        source_start: Time,
        timeline: TimeRange,
        speed: Speed,
    ) -> ClipId {
        // Описание клипа берёт имя источника как подпись.
        let spec = ClipSpec::media("test.mp4", source, timeline, source_start, speed);
        // Отказ означает ошибку теста, а не ожидаемое поведение.
        project
            .add_clip(track, spec)
            .expect("клип теста должен добавиться")
    }

    // Проверяем, что конец клипа считается как начало плюс длительность.
    #[test]
    // Тест арифметики границ клипа.
    fn clip_end_is_start_plus_duration() {
        // Создаём документ с источником на десять секунд.
        let (mut project, source, track) = project_with_source(10.0);
        // Ставим клип со второй секунды длиной три секунды.
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            Time::ZERO,
            range(2.0, 5.0),
            Speed::NORMAL,
        );
        // Читаем клип по устойчивому идентификатору.
        let clip = project.clip(clip_id).unwrap();
        // Утверждаем начало клипа.
        assert_eq!(clip.start(), seconds(2.0));
        // Утверждаем конец клипа.
        assert_eq!(clip.end(), seconds(5.0));
        // Утверждаем длительность клипа.
        assert_eq!(clip.duration(), seconds(3.0));
    }

    // Проверяем, что узкими считаются только текстовые дорожки.
    #[test]
    // Тест классификации узких дорожек.
    fn only_text_tracks_are_narrow() {
        // Собираем документ и добавляем текстовую дорожку.
        let mut project = Project::new(ProjectSettings::default());
        // Текстовая дорожка узкая.
        let text = project.add_track(TrackKind::Text, "T1");
        // Видеодорожка обычной высоты.
        let video = project.add_track(TrackKind::Video, "V1");
        // Утверждаем узость текстовой дорожки.
        assert!(project.tracks()[0].is_narrow());
        // Утверждаем, что видео не узкое.
        assert!(!project.tracks()[1].is_narrow());
        // Проверяем, что дорожки различаются идентификаторами, а не позицией.
        assert_ne!(text, video);
    }

    // Проверяем, что пустой проект не имеет ни длительности, ни клипов.
    #[test]
    // Тест пустого документа.
    fn empty_project_has_no_content() {
        // Создаём пустой документ с настройками по умолчанию.
        let project = Project::new(ProjectSettings::default());
        // Утверждаем отсутствие дорожек.
        assert!(project.tracks().is_empty());
        // Утверждаем отсутствие клипов.
        assert_eq!(project.clip_count(), 0);
        // Утверждаем нулевую длительность последовательности.
        assert_eq!(project.content_duration(), Time::ZERO);
        // Утверждаем, что настройки проекта сохранились.
        assert_eq!(project.settings().label(), "1920×1080 30fps");
    }

    // Проверяем главную приёмку шага: разрез делит диапазон источника ровно пополам.
    #[test]
    // Тест разреза источника [10, 20) на две равные части.
    fn split_halves_source_range() {
        // Создаём документ с источником на двадцать секунд.
        let (mut project, source, track) = project_with_source(20.0);
        // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 10).
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            seconds(10.0),
            range(0.0, 10.0),
            Speed::NORMAL,
        );
        // Утверждаем исходный диапазон источника.
        let clip = project.clip(clip_id).unwrap();
        assert_eq!(clip.source_range().start(), seconds(10.0));
        assert_eq!(clip.source_range().end(), seconds(20.0));
        // Режем клип посередине таймлайна.
        let right_id = project.split_clip(clip_id, seconds(5.0)).unwrap();
        // Читаем обе части по их устойчивым идентификаторам.
        let left = project.clip(clip_id).unwrap();
        let right = project.clip(right_id).unwrap();
        // Левая часть заняла диапазон источника [10, 15).
        assert_eq!(left.source_range().start(), seconds(10.0));
        assert_eq!(left.source_range().end(), seconds(15.0));
        // Правая часть заняла диапазон источника [15, 20).
        assert_eq!(right.source_range().start(), seconds(15.0));
        assert_eq!(right.source_range().end(), seconds(20.0));
        // Диапазоны на таймлайне тоже поделились пополам.
        assert_eq!(left.timeline(), range(0.0, 5.0));
        assert_eq!(right.timeline(), range(5.0, 10.0));
        // Идентификатор исходного клипа остался у левой части: он не переезжает на новую.
        assert_ne!(clip_id, right_id);
        // В документе теперь два клипа вместо одного.
        assert_eq!(project.clip_count(), 2);
    }

    // Проверяем арифметику скорости: при 2x секунда таймлайна съедает две секунды источника.
    #[test]
    // Тест разреза и диапазонов при скорости 2x.
    fn split_at_double_speed_consumes_source_twice() {
        // Создаём документ с источником на двадцать секунд.
        let (mut project, source, track) = project_with_source(20.0);
        // Собираем скорость 2x из множителя, как это сделает инспектор.
        let double = Speed::from_multiplier(2.0).unwrap();
        // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 5) при 2x.
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            seconds(10.0),
            range(0.0, 5.0),
            double,
        );
        // Утверждаем вычисленный диапазон источника.
        let clip = project.clip(clip_id).unwrap();
        assert_eq!(clip.source_range().start(), seconds(10.0));
        assert_eq!(clip.source_range().end(), seconds(20.0));
        // Режем посередине таймлайна: это середина материала.
        let right_id = project.split_clip(clip_id, seconds(2.5)).unwrap();
        // Правая часть входит в источник с пятнадцатой секунды: 2.5 секунды таймлайна по 2x.
        let right = project.clip(right_id).unwrap();
        assert_eq!(right.source_start(), seconds(15.0));
        // И забирает ровно пять секунд источника до его конца.
        assert_eq!(right.source_range().end(), seconds(20.0));
    }

    // Проверяем, что изменение скорости сохраняет диапазон источника.
    #[test]
    // Тест пересчёта длины клипа при смене скорости.
    fn changing_speed_keeps_source_range() {
        // Создаём документ с источником на двадцать секунд.
        let (mut project, source, track) = project_with_source(20.0);
        // Ставим клип: диапазон источника [10, 20), на таймлайне [0, 10) при обычной скорости.
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            seconds(10.0),
            range(0.0, 10.0),
            Speed::NORMAL,
        );
        // Ускоряем клип вдвое через ту же команду, что использует инспектор.
        project
            .clip_mut(clip_id)
            .unwrap()
            .set_speed(Speed::from_multiplier(2.0).unwrap());
        // Читаем клип после изменения скорости.
        let clip = project.clip(clip_id).unwrap();
        // Диапазон источника не изменился: скорость не режет материал.
        assert_eq!(clip.source_range(), range(10.0, 20.0));
        // Длина на таймлайне сократилась вдвое.
        assert_eq!(clip.timeline(), range(0.0, 5.0));
        // Идентификатор клипа остался прежним.
        assert_eq!(clip.id(), clip_id);
    }

    // Проверяем, что вставка нового клипа перед старыми не меняет их идентификаторы.
    #[test]
    // Тест независимости идентификаторов от позиции в списке.
    fn inserting_a_clip_keeps_neighbour_identifiers() {
        // Создаём документ с источником на двадцать секунд.
        let (mut project, source, track) = project_with_source(20.0);
        // Ставим первый клип с нулевой секунды.
        let first = add_clip(
            &mut project,
            track,
            source,
            Time::ZERO,
            range(0.0, 4.0),
            Speed::NORMAL,
        );
        // Ставим второй клип позже, с шестой секунды.
        let second = add_clip(
            &mut project,
            track,
            source,
            seconds(6.0),
            range(6.0, 10.0),
            Speed::NORMAL,
        );
        // Вставляем третий клип ровно между ними: он сдвигает позиции соседей.
        let middle = add_clip(
            &mut project,
            track,
            source,
            seconds(4.0),
            range(4.0, 6.0),
            Speed::NORMAL,
        );
        // Утверждаем порядок клипов по времени, а не по порядку вставки.
        let starts: Vec<Time> = project.tracks()[0]
            .clips()
            .iter()
            .map(Clip::start)
            .collect();
        assert_eq!(starts, vec![seconds(0.0), seconds(4.0), seconds(6.0)]);
        // Идентификаторы прежних клипов не изменились и указывают на те же объекты.
        assert_eq!(project.clip(first).unwrap().start(), seconds(0.0));
        assert_eq!(project.clip(second).unwrap().start(), seconds(6.0));
        // Новый клип получил собственный идентификатор.
        assert_ne!(middle, first);
        assert_ne!(middle, second);
    }

    // Проверяем политику длительности последовательности по всем дорожкам.
    #[test]
    // Тест длительности проекта: учитываются все дорожки, а не первый видеоклип.
    fn content_duration_counts_every_track() {
        // Создаём документ с источником на двадцать секунд.
        let (mut project, source, track) = project_with_source(20.0);
        // Ставим видеоклип длиной четыре секунды.
        add_clip(
            &mut project,
            track,
            source,
            Time::ZERO,
            range(0.0, 4.0),
            Speed::NORMAL,
        );
        // Добавляем звуковую дорожку и клип длиной до десятой секунды.
        let audio_track = project.add_track(TrackKind::Audio, "A1");
        add_clip(
            &mut project,
            audio_track,
            source,
            Time::ZERO,
            range(2.0, 10.0),
            Speed::NORMAL,
        );
        // Утверждаем, что длительность определяется самым поздним клипом всех дорожек.
        assert_eq!(project.content_duration(), seconds(10.0));
        // Удаляем второй клип: длительность возвращается к первому.
        let audio_clip = project.tracks()[1].clips()[0].id();
        project.delete_clip(audio_clip).unwrap();
        // Остался только четырёхсекундный клип.
        assert_eq!(project.content_duration(), seconds(4.0));
    }

    // Проверяем, что текстовый клип не притворяется файлом.
    #[test]
    // Тест текстового клипа без медиаисточника.
    fn text_clip_has_no_media_source() {
        // Создаём документ без единого источника.
        let mut project = Project::new(ProjectSettings::default());
        // Добавляем текстовую дорожку.
        let track = project.add_track(TrackKind::Text, "T1");
        // Ставим текстовый клип: источника нет, но текст есть.
        let spec = ClipSpec::text("Title", "Title", range(0.0, 4.0));
        let clip_id = project.add_clip(track, spec).unwrap();
        // Утверждаем, что у клипа нет медиаисточника.
        let clip = project.clip(clip_id).unwrap();
        assert_eq!(clip.media_source(), None);
        // Утверждаем, что содержимое осталось текстом.
        assert_eq!(
            clip.content(),
            &ClipContent::Text {
                text: "Title".to_string()
            }
        );
        // Текстовый клип участвует в длительности наравне с видео и звуком.
        assert_eq!(project.content_duration(), seconds(4.0));
    }

    // Проверяем отказ от клипа на несуществующий источник.
    #[test]
    // Тест проверки ссылки на источник.
    fn clip_with_unknown_source_is_rejected() {
        // Создаём документ с одним источником и дорожкой.
        let (mut project, source, track) = project_with_source(10.0);
        // Готовим ссылку на источник, которого в документе нет: берём чужой идентификатор.
        let missing = MediaId::from_value(source.value() + 1);
        // Собираем описание клипа с оборванной ссылкой.
        let spec = ClipSpec::media(
            "missing.mp4",
            missing,
            range(0.0, 1.0),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Утверждаем точную причину отказа.
        assert_eq!(
            project.add_clip(track, spec),
            Err(ClipOpError::MediaSourceNotFound)
        );
        // В документе не осталось частичных изменений.
        assert_eq!(project.clip_count(), 0);
    }

    // Проверяем отказ от клипа, который забирает больше материала, чем есть в источнике.
    #[test]
    // Тест проверки доступного диапазона источника.
    fn clip_longer_than_source_is_rejected() {
        // Создаём документ с источником на четыре секунды.
        let (mut project, source, track) = project_with_source(4.0);
        // Пытаемся поставить клип на десять секунд.
        let spec = ClipSpec::media(
            "test.mp4",
            source,
            range(0.0, 10.0),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Утверждаем точную причину отказа.
        assert_eq!(
            project.add_clip(track, spec),
            Err(ClipOpError::SourceRangeExceedsMedia)
        );
        // Пытаемся начать материал до нуля.
        let spec = ClipSpec::media(
            "test.mp4",
            source,
            range(0.0, 1.0),
            Time::from_ticks(-1),
            Speed::NORMAL,
        );
        // Утверждаем точную причину отказа.
        assert_eq!(
            project.add_clip(track, spec),
            Err(ClipOpError::NegativeSourceStart)
        );
        // Документ остался без клипов.
        assert_eq!(project.clip_count(), 0);
    }

    // Проверяем, что заблокированная дорожка отклоняет команды монтажа.
    #[test]
    // Тест блокировки дорожки для вставки, разреза и удаления.
    fn locked_track_rejects_clip_operations() {
        // Создаём документ и ставим на дорожку один клип.
        let (mut project, source, track) = project_with_source(10.0);
        // Кладём клип длиной четыре секунды.
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            Time::ZERO,
            range(0.0, 4.0),
            Speed::NORMAL,
        );
        // Блокируем дорожку тем же переключателем, что и кнопка замка.
        project.toggle_track_lock(track).unwrap();
        // Утверждаем, что флаг блокировки действительно изменился.
        assert!(project.tracks()[0].locked());
        // Разрез заблокированного клипа отклоняется.
        assert_eq!(
            project.split_clip(clip_id, seconds(2.0)),
            Err(ClipOpError::TrackLocked)
        );
        // Удаление тоже отклоняется.
        assert_eq!(project.delete_clip(clip_id), Err(ClipOpError::TrackLocked));
        // Новая вставка на заблокированную дорожку отклоняется.
        let spec = ClipSpec::media(
            "test.mp4",
            source,
            range(5.0, 6.0),
            Time::ZERO,
            Speed::NORMAL,
        );
        assert_eq!(project.add_clip(track, spec), Err(ClipOpError::TrackLocked));
        // Клип остался целым.
        assert_eq!(project.clip(clip_id).unwrap().timeline(), range(0.0, 4.0));
    }

    // Проверяем точные причины отказа для устаревших идентификаторов и границ разреза.
    #[test]
    // Тест причин отказа команд монтажа.
    fn stale_identifiers_and_boundaries_report_reason() {
        // Создаём документ с одним клипом.
        let (mut project, source, track) = project_with_source(10.0);
        // Кладём клип длиной четыре секунды.
        let clip_id = add_clip(
            &mut project,
            track,
            source,
            Time::ZERO,
            range(0.0, 4.0),
            Speed::NORMAL,
        );
        // Удаляем клип и запоминаем его идентификатор.
        project.delete_clip(clip_id).unwrap();
        // Повторное удаление сообщает, что клипа больше нет.
        assert_eq!(project.delete_clip(clip_id), Err(ClipOpError::ClipNotFound));
        // Собираем идентификатор дорожки, которой в документе точно нет: так выглядит устаревший выбор UI.
        let missing_track = TrackId::from_value(track.value() + 1);
        // Вставка на устаревшую дорожку сообщает, что такой дорожки в документе нет.
        let spec = ClipSpec::text("Title", "Title", range(0.0, 1.0));
        assert_eq!(
            project.add_clip(missing_track, spec.clone()),
            Err(ClipOpError::TrackNotFound)
        );
        // Восстанавливаем клип и проверяем границы разреза.
        let restored = project.add_clip(track, spec).unwrap();
        // Разрез ровно по началу отклоняется: левая часть осталась бы пустой.
        assert_eq!(
            project.split_clip(restored, seconds(0.0)),
            Err(ClipOpError::SplitPointOutsideClip)
        );
        // Разрез ровно по концу тоже отклоняется.
        assert_eq!(
            project.split_clip(restored, seconds(1.0)),
            Err(ClipOpError::SplitPointOutsideClip)
        );
        // Разрез внутри клипа проходит.
        assert!(project.split_clip(restored, seconds(0.5)).is_ok());
    }

    // Проверяем создание скорости из множителя интерфейса.
    #[test]
    // Тест скоростей 0.5x, 1.25x и 2x.
    fn speed_is_built_from_slider_multiplier() {
        // Половина скорости — точная дробь 1/2.
        assert_eq!(
            Speed::from_multiplier(0.5).unwrap().ratio(),
            Rational::new(1, 2).unwrap()
        );
        // Одна целая двадцать пять сотых — точная дробь 5/4, а не 1.2.
        assert_eq!(
            Speed::from_multiplier(1.25).unwrap().ratio(),
            Rational::new(5, 4).unwrap()
        );
        // Двойная скорость — точная дробь 2/1.
        assert_eq!(
            Speed::from_multiplier(2.0).unwrap().ratio(),
            Rational::whole(2)
        );
        // Подпись показывает дробь без округления до целого.
        assert_eq!(Speed::from_multiplier(1.25).unwrap().label(), "1.25x");
        // Нулевая скорость отклоняется.
        assert_eq!(Speed::from_multiplier(0.0), Err(ModelError::InvalidSpeed));
        // Отрицательная скорость отклоняется.
        assert_eq!(Speed::from_multiplier(-2.0), Err(ModelError::InvalidSpeed));
        // Нечисловой множитель отклоняется.
        assert_eq!(
            Speed::from_multiplier(f32::NAN),
            Err(ModelError::InvalidSpeed)
        );
    }

    // Проверяем, что настройки кадра и частоты принимаются документом как данные проекта.
    #[test]
    // Тест вертикального проекта из настроек.
    fn document_keeps_project_settings() {
        // Собираем настройки вертикального проекта 1080×1920 при 25 кадрах в секунду.
        let settings = ProjectSettings::new(
            // Вертикальный кадр.
            FrameSize::new(1080, 1920).unwrap(),
            // Ровно 25 кадров в секунду.
            FrameRate::whole(25).unwrap(),
            // Обычный звук проекта.
            Default::default(),
        );
        // Создаём документ с этими настройками.
        let project = Project::new(settings);
        // Утверждаем подпись настроек из данных документа.
        assert_eq!(project.settings().label(), "1080×1920 25fps");
        // Утверждаем соотношение сторон вертикального кадра.
        assert!(
            (project.settings().frame_size().aspect_ratio() - 1080.0 / 1920.0).abs() < f32::EPSILON
        );
    }
}
