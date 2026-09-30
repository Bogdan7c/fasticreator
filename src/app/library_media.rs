//! Представление медиа библиотеки: отдельные текстуры миниатюр и данные формы волны.
//!
//! Этот модуль владеет ресурсами отображения и сопоставлением request→источник.
//! Документом владеет контроллер, а отправку запросов решает `EditorApp`.
//!
//! Три правила, которые здесь закреплены:
//!
//! 1. **Работа следует за видимой частью.** Запросы подаются по адресам карточек, которые
//!    панель действительно нарисовала в предыдущем кадре, а не по всем источникам документа.
//!    Поэтому тысяча источников не превращается в тысячу миниатюр: результат зависит от размера
//!    библиотеки на экране, а не от размера проекта.
//! 2. **Кэш ограничен и адресуется содержимым.** Ключ — [`MediaContentKey`]: идентификатор
//!    источника вместе с ревизией его привязки к файлу. После relink прежняя миниатюра не может
//!    быть выдана за результат нового файла. Вытесняется то, к чему давно не обращались, поэтому
//!    видимые карточки не вытесняют друг друга.
//! 3. **Уход из вида — не отказ.** Запрос, чья карточка уехала из видимой части, отменяется
//!    у исполнителя без terminal-состояния: при обратной прокрутке он будет подан заново.

// Импортируем счётчик обращений к записи кэша: он живёт в `Cell`, потому что чтение
// визуальных данных не должно требовать изменяемого доступа ко всему кэшу.
use core::cell::Cell;
// Импортируем хеш-коллекции: адреса содержимого и запросов устойчивы и не требуют порядка.
use std::collections::{HashMap, HashSet};
// Импортируем устойчивый адрес источника: он приходит в payload формы волны.
use crate::model::ids::MediaId;

// Импортируем типы egui: текстуры принадлежат presentation, а не карточкам.
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

// Импортируем происхождение, пиксели и request идентификатор медиасервиса.
use crate::media::{FrameImage, FrameOrigin, RequestId};
// Импортируем peaks формы волны.
use crate::media::payload::Waveform;
// Импортируем адрес содержимого источника: он и есть ключ кэша и запроса.
use crate::model::media::MediaContentKey;
// Импортируем размер кадра для bounded thumbnail geometry.
use crate::model::settings::FrameSize;
// Импортируем narrow UI contract: cache реализует его, но UI не знает тип cache.
use crate::ui::left_library::{LibraryVisual, LibraryVisuals};
// Импортируем owner приложения: flow реализует его private методы вне центрального модуля.
use super::EditorApp;
// Импортируем intent, типизированный путь, source descriptor и error отправки library media work.
use crate::media::{MediaIntent, MediaPath, ResolvedMediaSource, SubmitError};
// Импортируем вид и source model, которые владеют metadata материала.
use crate::model::media::{MediaKind, MediaSource};
// Импортируем точный ноль и проверенный диапазон для waveform request.
use crate::model::time::{Time, TimeRange};

// Сколько миниатюр держит кэш.
//
// Число выбрано с запасом к тому, сколько карточек помещается на экране: сетка при широкой левой
// панели показывает десятки карточек, но не сотни. Запас нужен, чтобы прокрутка на экран вверх-вниз
// не вытесняла то, что всё ещё видно.
pub(crate) const THUMBNAIL_CAPACITY: usize = 64;
// Сколько форм волны держит кэш.
//
// Форма волны занимает заметно меньше, чем текстура, но кэш всё равно ограничен: у проекта может
// быть сколько угодно звуковых источников, а помнить их все интерфейсу незачем.
pub(crate) const WAVEFORM_CAPACITY: usize = 64;
// Сколько источников кэш помнит как терминально недоступные.
//
// Отрицательный ответ — тоже результат: без этой памяти карточка просила бы его каждый кадр.
// Вместе с тем помнить его вечно нельзя, иначе перепривязанный источник так и остался бы «без
// результата»; поэтому запись вытесняется так же, как результат.
const UNAVAILABLE_CAPACITY: usize = 128;

// Ограничиваем geometry request, сохраняя пропорции source и границу из AppConfig.
pub(crate) fn thumbnail_request_size(source_size: FrameSize, maximum_long_edge: u32) -> FrameSize {
    // Длинная сторона определяет масштабирование независимо от ориентации исходника.
    let source_long_edge = source_size.width().max(source_size.height());
    // Config обязан разрешать хотя бы один пиксель: нулевая настройка — ошибка владельца config.
    assert!(
        maximum_long_edge > 0,
        "thumbnail limit должен быть положительным"
    );
    // Небольшой исходник не раздуваем: provider не должен создавать лишние пиксели.
    if source_long_edge <= maximum_long_edge {
        return source_size;
    }
    // Округляем вверх: ни одна сторона после целочисленного scale не станет нулевой.
    let scaled_width = (u64::from(source_size.width()) * u64::from(maximum_long_edge))
        .div_ceil(u64::from(source_long_edge)) as u32;
    // Та же формула сохраняет соотношение сторон исходного кадра.
    let scaled_height = (u64::from(source_size.height()) * u64::from(maximum_long_edge))
        .div_ceil(u64::from(source_long_edge)) as u32;
    // Все значения положительны по инварианту FrameSize и вычислению выше.
    FrameSize::new(scaled_width, scaled_height)
        .expect("масштабирование положительного размера даёт положительную thumbnail geometry")
}

// Снимаем provider-safe metadata source без передачи ему доступа к `Project`.
fn resolved_media_source(source: &MediaSource) -> ResolvedMediaSource {
    // Стабильный адрес обязателен и остаётся ключом сопоставления event с cache.
    let resolved_source = ResolvedMediaSource::new(source.id());
    // Путь добавляем, только когда source действительно закреплён за материалом.
    let resolved_source = match source.asset_path() {
        // Model source хранит только непустой путь: превращаем его в тип provider boundary.
        Some(asset_path) => resolved_source.with_asset_path(
            MediaPath::new(asset_path)
                .expect("MediaSource хранит только валидированный непустой путь материала"),
        ),
        // Legacy source остаётся честно неразрешённым для настоящего provider.
        None => resolved_source,
    };
    // Geometry является video metadata, поэтому не придумываем её для audio или legacy source.
    match source.frame_size() {
        // Передаём intrinsic geometry provider-у без знания о storage модели документа.
        Some(frame_size) => resolved_source.with_video_frame_size(frame_size),
        // Отсутствие выражается неизменённым descriptor, а не `Option` argument boundary.
        None => resolved_source,
    }
}

// Вид результата, который ожидает библиотека по request identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryMediaRequest {
    // Запрос кадра-миниатюры видеоматериала.
    Thumbnail(MediaContentKey),
    // Запрос точек формы волны аудиоматериала.
    Waveform(MediaContentKey),
}

// Реализация чтения адреса содержимого запроса: она же служит и для отмены, и для проверки.
impl LibraryMediaRequest {
    // Отдаём содержимое, к которому относится запрос.
    const fn content(self) -> MediaContentKey {
        // Оба вида результата адресуются содержимым источника.
        match self {
            // Миниатюра относится к своему источнику.
            Self::Thumbnail(content) => content,
            // Форма волны относится к своему источнику.
            Self::Waveform(content) => content,
        }
    }
}

// Загруженная миниатюра: texture и её честное происхождение.
struct LibraryThumbnail {
    // Текстура egui, которой владеет cache до замены документа.
    texture: TextureHandle,
    // Provider явно называет synthetic результат, поэтому UI не гадает по пикселям.
    origin: FrameOrigin,
}

// Запись ограниченного кэша: значение и номер последнего обращения к нему.
struct CacheEntry<V> {
    // Значение, которое отдаётся читателю.
    value: V,
    // Номер обращения: по самому старому номеру выбирается вытесняемая запись.
    used: Cell<u64>,
}

// Ограниченный кэш результатов расчёта по источнику.
//
// Вытесняется запись с самым старым обращением, а не самая старая по вставке: видимые карточки
// читаются каждый кадр, поэтому их результат не вылетает из кэша во время прокрутки.
struct BoundedCache<V> {
    // Результаты по адресам содержимого.
    entries: HashMap<MediaContentKey, CacheEntry<V>>,
    // Сколько записей кэш держит одновременно.
    capacity: usize,
    // Номер последнего обращения: он монотонно растёт.
    clock: Cell<u64>,
}

// Реализация ограниченного кэша.
impl<V> BoundedCache<V> {
    // Собираем пустой кэш заданного размера.
    fn new(capacity: usize) -> Self {
        // Ёмкость обязана быть положительной: иначе кэш не имел бы смысла.
        assert!(capacity > 0, "кэш обязан вмещать хотя бы одну запись");
        // Пустой кэш с нулевым счётчиком обращений.
        Self {
            // Записей ещё нет.
            entries: HashMap::new(),
            // Ёмкость задана вызывающим кодом.
            capacity,
            // Первое обращение получит номер один.
            clock: Cell::new(0),
        }
    }

    // Отдаём очередной номер обращения.
    fn tick(&self) -> u64 {
        // Номер растёт на единицу и не повторяется.
        let next = self.clock.get() + 1;
        // Запоминаем выданный номер для следующего обращения.
        self.clock.set(next);
        // Отдаём его вызывающему коду.
        next
    }

    // Читаем запись и отмечаем её как недавно использованную.
    fn get(&self, key: MediaContentKey) -> Option<&V> {
        // Ищем запись по адресу содержимого.
        let entry = self.entries.get(&key)?;
        // Чтение — это и есть обращение: видимая карточка читается каждый кадр.
        entry.used.set(self.tick());
        // Отдаём значение без копирования.
        Some(&entry.value)
    }

    // Проверяем наличие записи, помечая её использованной.
    fn contains(&self, key: MediaContentKey) -> bool {
        // Наличие проверяется тем же чтением, что и получение значения.
        self.get(key).is_some()
    }

    // Кладём результат, вытесняя самое давнее обращение при переполнении.
    fn insert(&mut self, key: MediaContentKey, value: V) {
        // Номер обращения берётся до вставки: запись считается только что использованной.
        let used = self.tick();
        // Вставка заменяет прежний результат того же содержимого.
        self.entries.insert(
            key,
            CacheEntry {
                // Значение результата.
                value,
                // Свежий номер обращения.
                used: Cell::new(used),
            },
        );
        // Переполнение разбирается сразу: кэш не имеет права расти без предела.
        while self.entries.len() > self.capacity {
            // Ищем запись с самым старым обращением.
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used.get())
                .map(|(key, _)| *key)
            else {
                // Пустой кэш переполниться не может: цикл выходит здесь.
                break;
            };
            // Вытесняем её: результат можно посчитать заново, память — нет.
            self.entries.remove(&oldest);
        }
    }

    // Отдаём число занятых записей: это измерение объёма удержанных ресурсов.
    //
    // Метод виден только проверкам: production-код по числу записей ничего не решает,
    // им кэш ограничен самим фактом ёмкости.
    #[cfg(test)]
    fn len(&self) -> usize {
        // Считаем записи, включая ещё не вытесненные.
        self.entries.len()
    }

    // Убираем одну запись: результат оказался неактуальным или устаревшим.
    fn remove(&mut self, key: MediaContentKey) {
        // Выпавший texture handle освобождает ресурс egui.
        self.entries.remove(&key);
    }

    // Освобождаем все записи вместе с их ресурсами.
    fn clear(&mut self) {
        // Выпавшие texture handles освобождают ресурсы egui.
        self.entries.clear();
    }
}

/// Кэш медиарезультатов карточек библиотеки: ограниченный набор результатов по содержимому источника.
///
/// Это владелец presentation-ресурсов библиотеки: текстур миниатюр и данных формы волны.
/// Панель получает их только на чтение и на время кадра.
pub(crate) struct LibraryMediaPresentation {
    // Загруженные текстуры video sources.
    thumbnails: BoundedCache<LibraryThumbnail>,
    // Готовые peaks audio sources.
    waveforms: BoundedCache<Waveform>,
    // Незавершённые запросы сопоставляются с содержимым источника до прихода события.
    pending: HashMap<RequestId, LibraryMediaRequest>,
    // Terminal failure или отмена не ставят один и тот же request в бесконечный цикл.
    unavailable: BoundedCache<()>,
}

// Пустое представление не содержит чужих текстур и не ждёт ответов.
impl Default for LibraryMediaPresentation {
    fn default() -> Self {
        // Делегируем единственному конструктору пустого cache.
        Self::new()
    }
}

// Реализация владения ресурсами и request gate библиотеки.
impl LibraryMediaPresentation {
    // Собираем cache без загруженных ресурсов и незавершённых запросов.
    pub(crate) fn new() -> Self {
        // Все коллекции пусты до первого подтверждённого источника.
        Self {
            // Video textures ещё не получены.
            thumbnails: BoundedCache::new(THUMBNAIL_CAPACITY),
            // Audio peaks ещё не получены.
            waveforms: BoundedCache::new(WAVEFORM_CAPACITY),
            // Service requests ещё не отправлены.
            pending: HashMap::new(),
            // Ошибок источников пока нет.
            unavailable: BoundedCache::new(UNAVAILABLE_CAPACITY),
        }
    }

    // Нужен ли первичный thumbnail request для содержимого источника.
    pub(crate) fn needs_thumbnail(&self, content: MediaContentKey) -> bool {
        // Результат, ожидание или terminal failure уже дают карточке определённое состояние.
        self.thumbnails.get(content).is_none()
            && !self.is_pending(LibraryMediaRequest::Thumbnail(content))
            && !self.unavailable.contains(content)
    }

    // Нужен ли первичный waveform request для содержимого источника.
    pub(crate) fn needs_waveform(&self, content: MediaContentKey) -> bool {
        // Результат, ожидание или terminal failure уже дают карточке определённое состояние.
        self.waveforms.get(content).is_none()
            && !self.is_pending(LibraryMediaRequest::Waveform(content))
            && !self.unavailable.contains(content)
    }

    // Идёт ли уже такой запрос: вид и адрес содержимого сравниваются целиком.
    fn is_pending(&self, request: LibraryMediaRequest) -> bool {
        // Одинаковых запросов быть не должно: иначе очередь занимали бы дубликаты.
        self.pending.values().any(|existing| *existing == request)
    }

    // Запоминаем request миниатюры, только когда сервис его действительно принял.
    pub(crate) fn mark_thumbnail_pending(&mut self, request: RequestId, content: MediaContentKey) {
        // Один request принадлежит ровно одному kind/source result.
        self.pending
            .insert(request, LibraryMediaRequest::Thumbnail(content));
    }

    // Запоминаем request формы волны, только когда сервис его действительно принял.
    pub(crate) fn mark_waveform_pending(&mut self, request: RequestId, content: MediaContentKey) {
        // Один request принадлежит ровно одному kind/source result.
        self.pending
            .insert(request, LibraryMediaRequest::Waveform(content));
    }

    // Переводим готовый RGBA result в texture и закрываем любой library request того же id.
    pub(crate) fn accept_thumbnail(
        &mut self,
        // Контекст владеет lifecycle texture handle.
        context: &Context,
        // Идентификатор пришедшего события.
        request: RequestId,
        // Пиксели результата provider.
        frame: FrameImage,
    ) -> bool {
        // Неизвестное событие нельзя забирать у другого consumer.
        let Some(request_kind) = self.pending.remove(&request) else {
            return false;
        };
        // Terminal response обязан соответствовать виду исходного request.
        let content = match request_kind {
            // Готовый frame принадлежит ожидаемой video thumbnail.
            LibraryMediaRequest::Thumbnail(content) => content,
            // Provider нарушил контракт: закрываем waveform ожидание без вечной перерисовки.
            LibraryMediaRequest::Waveform(content) => {
                self.unavailable.insert(content, ());
                return true;
            }
        };
        // Происхождение копируется до заимствования пикселей для ColorImage.
        let origin = frame.origin();
        // RGBA уже валидирован контрактом FrameImage, поэтому egui получает корректную длину.
        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width() as usize, frame.height() as usize],
            frame.pixels(),
        );
        // Texture name устойчиво адресует содержимое источника и создаётся только по готовому ответу.
        let texture = context.load_texture(
            format!(
                "library-thumbnail-{}-{}",
                content.media().value(),
                content.revision().value()
            ),
            image,
            TextureOptions::LINEAR,
        );
        // Новый результат заменяет прежний ресурс того же содержимого.
        self.thumbnails
            .insert(content, LibraryThumbnail { texture, origin });
        // Успех снимает прежний terminal marker: provider снова смог посчитать этот источник.
        self.unavailable.remove(content);
        // Event принадлежал library cache и больше не pending.
        true
    }

    // Принимаем peaks или закрываем mismatched terminal event без утечки pending request.
    pub(crate) fn accept_waveform(
        &mut self,
        // Идентификатор пришедшего события.
        request: RequestId,
        // Источник, который назвал provider: в событии приходит только его идентификатор.
        reported: MediaId,
        // Данные формы волны.
        waveform: Waveform,
    ) -> bool {
        // Неизвестное событие нельзя забирать у другого consumer.
        let Some(request_kind) = self.pending.remove(&request) else {
            return false;
        };
        // Terminal response обязан соответствовать виду и адресу исходного request.
        let expected = match request_kind {
            // Готовые peaks относятся к ожидающей waveform request.
            LibraryMediaRequest::Waveform(expected) => expected,
            // Provider нарушил контракт: закрываем thumbnail ожидание без вечной перерисовки.
            LibraryMediaRequest::Thumbnail(expected) => {
                self.unavailable.insert(expected, ());
                return true;
            }
        };
        // Request и событие обязаны называть один источник; несовпадение — terminal failure.
        if expected.media() != reported {
            self.unavailable.insert(expected, ());
            return true;
        }
        // Сохраняем готовые peaks у их содержимого.
        self.waveforms.insert(expected, waveform);
        // Успех снимает terminal marker содержимого.
        self.unavailable.remove(expected);
        // Event действительно принадлежал library cache.
        true
    }

    // Есть ли принятый request, для которого окну нужно продолжать прокачивать media service.
    pub(crate) fn has_pending(&self) -> bool {
        // Любая запись ждёт terminal event в следующем UI-кадре.
        !self.pending.is_empty()
    }

    // Отдаём содержимое, к которому относится незавершённый request.
    pub(crate) fn pending_content(&self, request: RequestId) -> Option<MediaContentKey> {
        // Оба вида request привязаны к одному адресу содержимого.
        self.pending.get(&request).map(|entry| entry.content())
    }

    // Собираем запросы, которые перестали относиться к видимой части библиотеки.
    //
    // Метод ничего не забывает сам: сначала приложение просит исполнителя снять работу, и только
    // подтверждённая отмена убирает сопоставление. Иначе поздний ответ отменённого запроса
    // выглядел бы как ответ на новый.
    pub(crate) fn requests_outside_view(
        // Cache, который помнит незавершённые запросы.
        &self,
        // Видимая часть библиотеки: адреса содержимого, нарисованные в последнем кадре.
        visible: &HashSet<MediaContentKey>,
        // Буфер для найденных запросов: он переиспользуется между кадрами.
        out: &mut Vec<RequestId>,
    ) {
        // Собираем запросы в порядке появления: порядок нужен лишь для устойчивости проверок.
        out.extend(
            self.pending
                .iter()
                .filter(|(_, request)| !visible.contains(&request.content()))
                .map(|(id, _)| *id),
        );
    }

    // Забываем request, который больше не нужен: это не provider failure и не terminal-состояние.
    pub(crate) fn discard_request(&mut self, request: RequestId) -> bool {
        // Уход из вида закрывает только сопоставление request→содержимое без terminal marker.
        self.pending.remove(&request).is_some()
    }

    // Закрываем ожидающий request отказом или отменой без подмены существующего результата.
    pub(crate) fn reject_request(&mut self, request: RequestId) -> bool {
        // Только request библиотеки может изменить её terminal state.
        let Some(content) = self.pending.remove(&request).map(|entry| entry.content()) else {
            return false;
        };
        // Карточка покажет честное отсутствие media preview вместо выдуманного силуэта.
        self.unavailable.insert(content, ());
        // Caller знает, что событие обработано библиотекой.
        true
    }

    // Запоминаем невозможность отправить визуальный запрос без выдуманного request identifier.
    pub(crate) fn mark_unavailable(&mut self, content: MediaContentKey) {
        // Карточка покажет честное отсутствие media preview до новой сессии документа.
        self.unavailable.insert(content, ());
    }

    // Отдаём texture содержимого без передачи владения UI-панели.
    pub(crate) fn thumbnail(&self, content: MediaContentKey) -> Option<&TextureHandle> {
        // Карточка только рисует texture handle, lifecycle остаётся у cache.
        self.thumbnails
            .get(content)
            .map(|thumbnail| &thumbnail.texture)
    }

    // Отдаём происхождение thumbnail для видимой маркировки mock результата.
    pub(crate) fn thumbnail_origin(&self, content: MediaContentKey) -> Option<FrameOrigin> {
        // Copy enum не требует клонировать texture или pixels.
        self.thumbnails
            .get(content)
            .map(|thumbnail| thumbnail.origin)
    }

    // Отдаём peaks содержимого без клонирования в каждую перерисовку карточки.
    pub(crate) fn waveform(&self, content: MediaContentKey) -> Option<&Waveform> {
        // UI рисует read-only точки, документ ими не владеет.
        self.waveforms.get(content)
    }

    // Проверяем terminal отсутствие результата для честной подписи карточки.
    pub(crate) fn is_unavailable(&self, content: MediaContentKey) -> bool {
        // Одно содержимое имеет общий terminal marker для своего visual result.
        self.unavailable.contains(content)
    }

    // Отдаём число удержанных миниатюр: это измерение объёма presentation-ресурсов (шаг 20).
    //
    // Метод виден только проверкам: production-код по числу записей ничего не решает, им кэш
    // ограничен самим фактом ёмкости.
    #[cfg(test)]
    pub(crate) fn thumbnail_count(&self) -> usize {
        // Число записей ограничено ёмкостью кэша.
        self.thumbnails.len()
    }

    // Отдаём число удержанных форм волны: измерение объёма данных.
    #[cfg(test)]
    pub(crate) fn waveform_count(&self) -> usize {
        // Число записей ограничено ёмкостью кэша.
        self.waveforms.len()
    }

    // Сбрасываем все ресурсы на замене проекта: старые media IDs больше не действительны.
    pub(crate) fn clear(&mut self) {
        // Drop texture handles освобождает egui-ресурсы вместе с картой.
        self.thumbnails.clear();
        // Peaks старого документа не должны попасть в новые карточки.
        self.waveforms.clear();
        // Ответы старой сессии не имеют owner после clear.
        self.pending.clear();
        // Новый проект начинает без terminal отказов старых sources.
        self.unavailable.clear();
    }
}

// Адаптируем app-owned cache к read-only контракту панели библиотеки.
impl LibraryVisuals for LibraryMediaPresentation {
    // Собираем view только с заимствованиями: texture и peaks остаются во владении cache.
    fn visual_for(&self, content: MediaContentKey) -> LibraryVisual<'_> {
        // Панель видит готовые данные и terminal state, но не pending map и не request lifecycle.
        LibraryVisual {
            // Texture передаётся только для чтения в painter.
            thumbnail: self.thumbnail(content),
            // Mock origin нужен исключительно для правдивой маркировки.
            thumbnail_origin: self.thumbnail_origin(content),
            // Peaks передаются без копирования на каждый кадр.
            waveform: self.waveform(content),
            // Terminal отсутствие результата рисуется вместо synthetic placeholder.
            unavailable: self.is_unavailable(content),
        }
    }
}

// Flow библиотеки: request lifecycle живёт рядом с cache, а не в центральном `app::mod`.
impl EditorApp {
    // Подаём визуальные запросы по карточкам, которые были видны в предыдущем кадре.
    //
    // Возвращаем признак того, что работа ещё будет: новый запрос отправлен, либо видимая часть
    // только что изменилась. По нему окно просит следующий кадр, иначе на статичном окне
    // загрузка миниатюр остановилась бы, не начавшись.
    pub(super) fn sync_library_media(&mut self) -> bool {
        // Запросы, чья карточка уехала из видимой части, снимаются до подачи новых.
        let cancelled = self.retire_offscreen_library_requests();
        // Видимая часть берётся из последнего нарисованного кадра: запросы следуют за ней.
        let visible = core::mem::take(&mut self.visible_library_media);
        // Бюджет работы на кадр: длинный список карточек не занимает очередь медиасервиса целиком.
        let mut budget = LIBRARY_MEDIA_REQUESTS_PER_FRAME;
        // Старые и вручную созданные source без report geometry берут безопасный fallback проекта.
        let fallback_frame_size = self.controller.document().settings().frame_size();
        // Видимые карточки разбираются в порядке показа: сначала то, что пользователь видит выше.
        for content in visible.iter().copied() {
            // Нулевой бюджет означает, что работа этого кадра кончилась: остальное — следующим.
            if budget == 0 {
                break;
            }
            // Источник мог исчезнуть между кадром панели и этим кадром.
            let Some(source) = self.controller.document().media_source(content.media()) else {
                continue;
            };
            // Ревизия обязана совпасть: иначе карточка показывает уже другое содержимое.
            if source.content_key() != content {
                continue;
            }
            // Визуальный вид первичного потока определяет единственный первичный запрос карточки.
            match source.kind() {
                // Видео получает frame result, который cache загрузит как texture.
                MediaKind::Video if self.library_media.needs_thumbnail(content) => {
                    // Разобранный source задаёт aspect thumbnail; старый source падает назад к проекту.
                    let thumbnail_size = thumbnail_request_size(
                        source.frame_size().unwrap_or(fallback_frame_size),
                        self.config.layout.library_thumbnail_long_edge,
                    );
                    // Thumbnail всегда представляет начало source, а не selection или playhead проекта.
                    let intent = MediaIntent::Thumbnail {
                        // Descriptor несёт path и intrinsic geometry настоящему provider-у.
                        source: resolved_media_source(source),
                        // Первая доступная точка источника.
                        at: Time::ZERO,
                        // Размер пришёл из bounded presentation policy.
                        size: thumbnail_size,
                    };
                    // Отправляем intent и запоминаем request только после принятия очередью.
                    match self.media.submit(intent, self.media_clock) {
                        // Cache сможет сопоставить будущий FrameReady с этим source.
                        Ok(request) => {
                            self.library_media.mark_thumbnail_pending(request, content);
                            // Израсходованный бюджет не даёт одному кадру занять всю очередь.
                            budget -= 1;
                        }
                        // QueueFull остаётся временным и будет повторён следующим кадром без notice storm.
                        Err(SubmitError::QueueFull { .. }) => {}
                        // Unsupported — terminal состояние карточки, не бесконечная повторная отправка.
                        Err(SubmitError::Unsupported(_)) => {
                            self.library_media.mark_unavailable(content)
                        }
                    }
                }
                // Аудиокарточка получает peaks на всём подтверждённом диапазоне исходника.
                MediaKind::Audio if self.library_media.needs_waveform(content) => {
                    // MediaSource запрещает нулевую длительность, поэтому диапазон валиден по инварианту.
                    let range = TimeRange::new(Time::ZERO, source.duration())
                        .expect("подтверждённый MediaSource имеет положительную длительность");
                    // Форму волны provider строит по source, а не по позиции его клипов.
                    let intent = MediaIntent::Waveform {
                        // Descriptor даёт audio provider-у путь без доступа к документу.
                        source: resolved_media_source(source),
                        // Диапазон охватывает всю подтверждённую длительность source.
                        range,
                    };
                    // Отправляем intent и запоминаем request только после принятия очередью.
                    match self.media.submit(intent, self.media_clock) {
                        // Cache сможет сопоставить будущий WaveformReady с этим source.
                        Ok(request) => {
                            self.library_media.mark_waveform_pending(request, content);
                            // Бюджет кадра расходуется одинаково у обоих видов запросов.
                            budget -= 1;
                        }
                        // Временная перегрузка не становится permanent failure источника.
                        Err(SubmitError::QueueFull { .. }) => {}
                        // Provider без waveform capability не должен заставлять UI притворяться волной.
                        Err(SubmitError::Unsupported(_)) => {
                            self.library_media.mark_unavailable(content)
                        }
                    }
                }
                // Готовый, ожидающий или terminal источник не создаёт дублирующий request.
                _ => {}
            }
        }
        // Ход работы: отменённый запрос и отправленный запрос одинаково требуют следующего кадра.
        let worked = cancelled || budget < LIBRARY_MEDIA_REQUESTS_PER_FRAME;
        // Видимая часть возвращается в приложение: следующий кадр панели её заменит.
        self.visible_library_media = visible;
        // Признак работы уходит вызывающему коду.
        worked
    }

    // Снимаем запросы, чьи карточки больше не видны, без terminal-состояния у источника.
    //
    // Возвращаем признак того, что работа была снята: это тоже повод попросить следующий кадр.
    fn retire_offscreen_library_requests(&mut self) -> bool {
        // Видимая часть сравнивается по адресам содержимого: ревизия входит в адрес.
        let visible: HashSet<MediaContentKey> =
            self.visible_library_media.iter().copied().collect();
        // Буфер найденных запросов переиспользуется между кадрами.
        let mut requests = core::mem::take(&mut self.offscreen_library_requests);
        // Ищем запросы, которые больше не относятся к видимой части.
        self.library_media
            .requests_outside_view(&visible, &mut requests);
        // Снимаем работу у исполнителя и только после этого забываем сопоставление.
        let mut retired = false;
        for request in requests.iter().copied() {
            // Отмена принимается, только если запрос ещё стоит в очереди службы.
            if self
                .media
                .cancel_out_of_view(request, self.media_clock)
                .is_ok()
            {
                // Сопоставление убирается: поздний ответ снятого запроса никто не ждёт.
                self.library_media.discard_request(request);
                // Работа действительно была снята.
                retired = true;
            }
        }
        // Пустой буфер возвращается приложению: следующему кадру не нужна новая память.
        requests.clear();
        self.offscreen_library_requests = requests;
        // Признак снятой работы уходит вызывающему коду.
        retired
    }

    // Применяем FrameReady библиотеки или возвращаем frame его другому owner без копирования.
    pub(super) fn follow_library_frame(
        &mut self,
        context: &Context,
        request: RequestId,
        frame: FrameImage,
    ) -> Option<FrameImage> {
        // Request принадлежит library cache только когда тот помнит его содержимое.
        let Some(content) = self.library_media.pending_content(request) else {
            return Some(frame);
        };
        // Удалённый или перепривязанный source закрывает ожидание без загрузки texture
        // прежнего содержимого: ответ относился бы к другому файлу того же источника.
        let Some(source) = self.controller.document().media_source(content.media()) else {
            self.library_media.discard_request(request);
            return None;
        };
        if source.content_key() != content {
            self.library_media.discard_request(request);
            return None;
        }
        // Cache принимает верный result или закрывает protocol mismatch как terminal failure.
        self.library_media.accept_thumbnail(context, request, frame);
        // Library owner уже забрал или terminally закрыл request.
        None
    }

    // Применяем WaveformReady библиотеки и сообщаем, забрал ли cache это terminal событие.
    pub(super) fn follow_library_waveform(
        &mut self,
        request: RequestId,
        media: MediaId,
        waveform: Waveform,
    ) -> bool {
        // Owner request важнее `media` payload: provider может прислать неверный адрес.
        let Some(expected) = self.library_media.pending_content(request) else {
            return false;
        };
        // Удалённое или перепривязанное ожидаемое содержимое не получает завершившийся result.
        let Some(source) = self.controller.document().media_source(expected.media()) else {
            self.library_media.discard_request(request);
            return true;
        };
        if source.content_key() != expected {
            self.library_media.discard_request(request);
            return true;
        }
        // Cache проверяет kind и источник payload, закрывая malformed terminal event.
        self.library_media.accept_waveform(request, media, waveform)
    }

    // Закрываем library request по Failed или Cancelled без смешения со статусом preview.
    pub(super) fn follow_library_terminal(&mut self, request: RequestId) -> bool {
        // Request не принадлежит библиотеке, если cache не помнит его содержимое.
        let Some(content) = self.library_media.pending_content(request) else {
            return false;
        };
        // Удалённый содержимое не получает terminal provider marker: Undo должен разрешить retry.
        if self
            .controller
            .document()
            .media_source(content.media())
            .is_none()
        {
            self.library_media.discard_request(request);
            return true;
        }
        // Живой источник честно показывает terminal failure или отмену.
        self.library_media.reject_request(request)
    }
}

// Бюджет визуальных запросов библиотеки на один UI-кадр.
//
// Четыре запроса за кадр при шестидесяти кадрах в секунду наполняют видимую часть заметно быстрее,
// чем пользователь успевает её рассмотреть, но не занимают очередь медиасервиса целиком и не
// задерживают кадр на создании сотен текстур.
pub(crate) const LIBRARY_MEDIA_REQUESTS_PER_FRAME: usize = 4;

// Тестируем pure thumbnail geometry без egui context и медиасервиса.
#[cfg(test)]
mod tests {
    // Импортируем cache, source snapshot builder и pure helper из родительского модуля.
    use super::{LibraryMediaPresentation, resolved_media_source, thumbnail_request_size};
    // Импортируем egui context для terminal frame mismatch без настоящего окна.
    use eframe::egui::Context;
    // Импортируем frame payload, типизированный путь и request id для media boundary tests.
    use crate::media::{FrameImage, FrameOrigin, MediaPath, RequestId};
    // Импортируем waveform payload для проверки неверного source.
    use crate::media::payload::Waveform;
    // Импортируем source specification и streams для production model→descriptor route.
    use crate::model::media::{MediaContentKey, MediaKind, MediaSourceSpec, MediaStreams};
    // Импортируем настройки и размер кадра для geometry source и bounded thumbnail policy.
    use crate::model::settings::{FrameSize, ProjectSettings};
    // Импортируем документ: он materializes source по production boundary.
    use crate::model::project::Project;
    // Импортируем устойчивый source address.
    use crate::model::ids::MediaId;
    // Импортируем проверенный диапазон waveform.
    use crate::model::time::{Time, TimeRange};

    // Адрес содержимого тестового источника: идентификатор и исходная ревизия.
    fn key(value: u64) -> MediaContentKey {
        // Собираем источник моделью, а не подделкой: адрес берётся у настоящего владельца.
        let source = crate::model::media::MediaSource::new(
            MediaId::from_value(value),
            "clip.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(1),
        )
        .expect("valid test source");
        // Адрес содержимого только что созданного источника.
        source.content_key()
    }

    // 4K project output не должен превращать библиотеку в набор 4K texture allocations.
    #[test]
    fn thumbnail_geometry_is_bounded_for_a_four_k_project() {
        // Исходное project output geometry.
        let source = FrameSize::new(3840, 2160).expect("4K size is valid");
        // Применяем policy из конфигурации default layout.
        let thumbnail = thumbnail_request_size(source, 320);
        // Длинная сторона строго ограничена настройкой presentation.
        assert_eq!(thumbnail.width(), 320);
        // Соотношение 16:9 сохранено без округления в этом случае.
        assert_eq!(thumbnail.height(), 180);
    }

    // FrameReady вместо WaveformReady закрывает request и не оставляет постоянный repaint loop.
    #[test]
    fn wrong_terminal_kind_closes_library_pending_request() {
        // Cache ждёт waveform у первого source.
        let mut cache = LibraryMediaPresentation::new();
        // Идентификатор request доступен тесту без запуска service.
        let request = RequestId::of_test(1);
        // Адрес содержимого первого source.
        let content = key(1);
        // Помечаем waveform request как принятый service.
        cache.mark_waveform_pending(request, content);
        // Context достаточен для API texture, хотя mismatch не создаст текстуру.
        let context = Context::default();
        // Готовим корректный RGBA frame, но неверный kind terminal payload.
        let frame = FrameImage::new(FrameOrigin::Simulated, 1, 1, vec![0, 0, 0, 255])
            .expect("RGBA frame valid");
        // Cache забирает событие и переводит owner в terminal unavailable.
        assert!(cache.accept_thumbnail(&context, request, frame));
        // Terminal mismatch не оставляет request pending.
        assert!(!cache.has_pending());
        // Карточка получит честное состояние отсутствия результата.
        assert!(cache.is_unavailable(content));
    }

    // WaveformReady с чужим source закрывает ожидаемый request, не присваивая данные чужой карточке.
    #[test]
    fn wrong_waveform_source_closes_the_expected_request() {
        // Cache ждёт waveform у первого source.
        let mut cache = LibraryMediaPresentation::new();
        // Идентификатор request доступен тесту без запуска service.
        let request = RequestId::of_test(2);
        // Ожидаемый адрес содержимого.
        let expected = key(1);
        // Чужой адрес, который ошибочно назвал provider.
        let reported = key(2);
        // Помечаем waveform request как принятый service.
        cache.mark_waveform_pending(request, expected);
        // Собираем валидную пустую waveform payload: protocol mismatch тестирует именно source.
        let waveform = Waveform::new(
            TimeRange::new(Time::ZERO, Time::from_ticks(1)).expect("range is non-empty"),
            Vec::new(),
        );
        // Cache забирает terminal event и не сохраняет его для reported source.
        assert!(cache.accept_waveform(request, reported.media(), waveform));
        // Terminal mismatch не оставляет request pending.
        assert!(!cache.has_pending());
        // Ожидаемая карточка получает честное отсутствие waveform.
        assert!(cache.is_unavailable(expected));
        // Чужая карточка не получает ошибочные peaks.
        assert!(cache.waveform(reported).is_none());
    }

    // Provider получает file path и intrinsic geometry, не читая документ самостоятельно.
    #[test]
    fn resolved_thumbnail_source_keeps_path_and_intrinsic_geometry() {
        // Собираем документ: только он materializes source из import specification.
        let mut project = Project::new(ProjectSettings::default());
        // Portrait geometry отличается от canvas и доказывает, что не применён fallback.
        let portrait = FrameSize::new(1080, 1920).expect("portrait geometry is valid");
        // Добавляем video source через ту же model boundary, что использует import flow.
        let media = project
            .add_source(
                MediaSourceSpec::new(
                    "portrait.mp4",
                    MediaStreams::only(MediaKind::Video),
                    Time::from_ticks(10),
                )
                .with_path("/media/portrait.mp4")
                .with_video_frame_size(portrait),
            )
            .expect("portrait source is valid");
        // Снимаем snapshot, который библиотека вложит в thumbnail intent.
        let resolved = resolved_media_source(
            project
                .media_source(media)
                .expect("newly added source is present"),
        );
        // Provider получает исходный адрес, по которому открывает сам файл.
        assert_eq!(resolved.media(), media);
        // Путь переживает document-to-provider boundary как непустое типизированное значение.
        assert_eq!(
            resolved.asset_path().map(MediaPath::as_str),
            Some("/media/portrait.mp4")
        );
        // Intrinsic geometry не заменяется canvas fallback.
        assert_eq!(resolved.frame_size(), Some(portrait));
    }

    // Legacy source без file report не подменяет неизвестные metadata данными canvas.
    #[test]
    fn legacy_thumbnail_source_keeps_unknown_metadata_absent() {
        // Создаём video source старого вида: path и intrinsic geometry в нём отсутствуют.
        let mut project = Project::new(ProjectSettings::default());
        // Владелец документа materializes source без metadata, как при чтении старого файла.
        let media = project
            .add_source(MediaSourceSpec::new(
                "legacy.mp4",
                MediaStreams::only(MediaKind::Video),
                Time::from_ticks(10),
            ))
            .expect("legacy source without metadata is valid");
        // Library snapshot не должен выдумывать данные, которых нет у document source.
        let resolved = resolved_media_source(
            project
                .media_source(media)
                .expect("newly added legacy source is present"),
        );
        // Адрес сохраняется даже без необязательной metadata.
        assert_eq!(resolved.media(), media);
        // Настоящий provider сможет честно назвать недоступность пути.
        assert_eq!(resolved.asset_path(), None);
        // Thumbnail geometry fallback остаётся policy приложения, а не intrinsic source metadata.
        assert_eq!(resolved.frame_size(), None);
    }

    // Удалённый source не становится terminal failure: Undo с тем же MediaId должен запросить preview снова.
    #[test]
    fn discarded_request_allows_a_restored_source_to_retry() {
        // Cache ждёт thumbnail первого source.
        let mut cache = LibraryMediaPresentation::new();
        // Идентификатор request доступен тесту без запуска service.
        let request = RequestId::of_test(3);
        // Адрес содержимого источника, который сохранит свой идентификатор после Undo.
        let content = key(1);
        // Первый request был принят до удаления source.
        cache.mark_thumbnail_pending(request, content);
        // Удаление source не является отказом provider и только забывает request mapping.
        assert!(cache.discard_request(request));
        // Пока source отсутствует, cache не удерживает idle repaint.
        assert!(!cache.has_pending());
        // После Undo source снова существует с тем же MediaId и следующий request разрешён.
        assert!(cache.needs_thumbnail(content));
    }

    // Кэш не растёт вместе с документом: он держит ограниченное число результатов.
    #[test]
    fn thumbnail_cache_evicts_the_oldest_result() {
        // Cache с настоящей ёмкостью production-кода.
        let mut cache = LibraryMediaPresentation::new();
        // Context нужен только для создания texture по готовому ответу.
        let context = Context::default();
        // Готовим один пиксель: размер значения не участвует в проверке ёмкости.
        let frame = FrameImage::new(FrameOrigin::Simulated, 1, 1, vec![0, 0, 0, 255])
            .expect("RGBA frame valid");
        // Загружаем миниатюры заметно больше ёмкости кэша.
        let loaded = 200_u64;
        for value in 1..=loaded {
            // Каждый источник адресуется своим содержимым.
            let content = key(value);
            // Request выдаётся службой в настоящем потоке, а в тесте — по номеру.
            let request = RequestId::of_test(value);
            // Помечаем и сразу закрываем запрос готовым ответом.
            cache.mark_thumbnail_pending(request, content);
            assert!(cache.accept_thumbnail(&context, request, frame.clone()));
        }
        // Число удержанных текстур ограничено ёмкостью, а не числом источников.
        assert!(cache.thumbnail_count() <= super::THUMBNAIL_CAPACITY);
        // Самые свежие результаты остались в кэше.
        assert!(cache.thumbnail(key(loaded)).is_some());
    }

    // Уход из вида снимает запрос, но не превращает источник в терминально недоступный.
    #[test]
    fn out_of_view_request_is_dropped_without_terminal_state() {
        // Cache ждёт миниатюру одного источника.
        let mut cache = LibraryMediaPresentation::new();
        // Адрес содержимого источника и его запрос.
        let content = key(1);
        let request = RequestId::of_test(7);
        // Запрос принят службой.
        cache.mark_thumbnail_pending(request, content);
        // Видимая часть библиотеки пуста: карточка уехала из вида.
        let mut found = Vec::new();
        // Ищем незавершённые запросы, которых нет в видимой части.
        cache.requests_outside_view(&std::collections::HashSet::new(), &mut found);
        // Найден именно этот запрос.
        assert_eq!(found, vec![request]);
        // Снятие забывает сопоставление и не ставит terminal marker.
        assert!(cache.discard_request(request));
        assert!(!cache.is_unavailable(content));
        // Возврат карточки в кадр разрешает запрос заново.
        assert!(cache.needs_thumbnail(content));
    }
}
