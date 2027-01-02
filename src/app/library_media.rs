//! Представление медиа библиотеки: отдельные текстуры миниатюр и волны, которые услышала служба [`sound.hear`](crate::session::services::media::hear).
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
// Импортируем услышанное: волны рисуют из общей со службой памяти.
use crate::engine::automation::Hearing;

// Импортируем типы egui: текстуры принадлежат presentation, а не карточкам.
use egui::Context;

// Импортируем происхождение, пиксели и request идентификатор медиасервиса.
use super::presentation::{Picture, PictureLoader};
use crate::media::{FramePicture, RequestId};
// Импортируем peaks формы волны.
use crate::media::payload::Waveform;
// Импортируем адрес содержимого источника: он и есть ключ кэша и запроса.
use crate::model::media::{MediaContentKey, PictureKey};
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
// Импортируем точное время: по нему выбирают кадр обложки.
use crate::model::time::Time;

// Сколько миниатюр держит кэш.
//
// Число выбрано с запасом к тому, сколько карточек помещается на экране: сетка при широкой левой
// панели показывает десятки карточек, но не сотни. Запас нужен, чтобы прокрутка на экран вверх-вниз
// не вытесняла то, что всё ещё видно.
pub(crate) const THUMBNAIL_CAPACITY: usize = 64;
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
pub(super) fn resolved_media_source(source: &MediaSource) -> ResolvedMediaSource {
    // Стабильный адрес обязателен и остаётся ключом сопоставления event с cache.
    let resolved_source =
        ResolvedMediaSource::of_content(source.content_key()).with_color(source.color());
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
struct BoundedCache<K, V> {
    // Результаты по адресам содержимого.
    entries: HashMap<K, CacheEntry<V>>,
    // Сколько записей кэш держит одновременно.
    capacity: usize,
    // Номер последнего обращения: он монотонно растёт.
    clock: Cell<u64>,
}

// Реализация ограниченного кэша.
impl<K: Copy + Eq + std::hash::Hash, V> BoundedCache<K, V> {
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
    fn get(&self, key: K) -> Option<&V> {
        // Ищем запись по адресу содержимого.
        let entry = self.entries.get(&key)?;
        // Чтение — это и есть обращение: видимая карточка читается каждый кадр.
        entry.used.set(self.tick());
        // Отдаём значение без копирования.
        Some(&entry.value)
    }

    // Кладём результат, вытесняя самое давнее обращение при переполнении.
    fn insert(&mut self, key: K, value: V) {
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

    // Освобождаем все записи вместе с их ресурсами.
    fn clear(&mut self) {
        // Выпавшие texture handles освобождают ресурсы egui.
        self.entries.clear();
    }
}

/// Кэш медиарезультатов карточек библиотеки: ограниченный набор результатов по содержимому источника.
///
/// Это владелец текстур миниатюр. Волны он только читает: их слушает служба, и память о них общая. Панель получает и то и другое на время кадра.
pub(crate) struct LibraryMediaPresentation {
    // Превращает ответы движка в текстуры интерфейса.
    loader: PictureLoader,
    // Загруженные текстуры video sources.
    thumbnails: BoundedCache<PictureKey, Picture>,
    // Услышанное к этому кадру.
    hearing: Hearing,
    /// Файлы, которых служба не расслышала: карточка говорит об этом, и слушать их снова не просят.
    unheard: HashSet<MediaContentKey>,
    // Незавершённые запросы сопоставляются с содержимым источника до прихода события.
    pending: HashMap<RequestId, PictureKey>,
    // Terminal failure или отмена не ставят один и тот же request в бесконечный цикл.
    // Их не больше, чем источников, а у перепривязанного файла адрес содержимого уже другой.
    unavailable: HashSet<PictureKey>,
}

// Реализация владения ресурсами и request gate библиотеки.
impl LibraryMediaPresentation {
    // Собираем cache без загруженных ресурсов и незавершённых запросов.
    pub(crate) fn new(loader: PictureLoader) -> Self {
        // Все коллекции пусты до первого подтверждённого источника.
        Self {
            loader,
            // Video textures ещё не получены.
            thumbnails: BoundedCache::new(THUMBNAIL_CAPACITY),
            // Служба ещё ничего не услышала.
            hearing: Hearing::default(),
            unheard: HashSet::new(),
            // Service requests ещё не отправлены.
            pending: HashMap::new(),
            // Ошибок источников пока нет.
            unavailable: HashSet::new(),
        }
    }

    // Нужен ли первичный thumbnail request для содержимого источника.
    pub(crate) fn needs_thumbnail(&self, content: PictureKey) -> bool {
        // Результат, ожидание или terminal failure уже дают карточке определённое состояние.
        self.thumbnails.get(content).is_none()
            && !self.is_pending(content)
            && !self.unavailable.contains(&content)
    }

    // Идёт ли уже такой запрос.
    fn is_pending(&self, picture: PictureKey) -> bool {
        // Одинаковых запросов быть не должно: иначе очередь занимали бы дубликаты.
        self.pending.values().any(|existing| *existing == picture)
    }

    /// Служба услышала что-то новое: с этого кадра рисуют и его.
    pub(super) fn hears(&mut self, hearing: &Hearing) {
        self.hearing = hearing.clone();
    }

    /// Служба файл не расслышала.
    pub(super) fn is_unheard(&mut self, content: MediaContentKey) {
        self.unheard.insert(content);
    }

    /// Файлы, которых служба не расслышала.
    pub(super) const fn unheard(&self) -> &HashSet<MediaContentKey> {
        &self.unheard
    }

    // Переводим готовый RGBA result в texture и закрываем любой library request того же id.
    pub(crate) fn accept_thumbnail(
        &mut self,
        // Контекст владеет lifecycle texture handle.
        context: &Context,
        // Идентификатор пришедшего события.
        request: RequestId,
        // Пиксели результата provider.
        frame: FramePicture,
    ) -> bool {
        // Неизвестное событие нельзя забирать у другого consumer.
        let Some(content) = self.pending.remove(&request) else {
            return false;
        };
        // Кадр уже в видеопамяти: остаётся сообщить интерфейсу его номер.
        let Some(picture) = self.loader.load(context, &frame) else {
            self.unavailable.insert(content);
            return true;
        };
        self.thumbnails.insert(content, picture);
        self.unavailable.remove(&content);
        // Event принадлежал library cache и больше не pending.
        true
    }

    // Есть ли принятый request, на который ещё не ответили.
    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        // Любая запись ждёт terminal event в следующем UI-кадре.
        !self.pending.is_empty()
    }

    // Отдаём содержимое, к которому относится незавершённый request.
    pub(crate) fn pending_content(&self, request: RequestId) -> Option<MediaContentKey> {
        self.pending.get(&request).map(|picture| picture.content())
    }

    // Собираем запросы, которые перестали относиться к видимой части библиотеки.
    //
    // Метод ничего не забывает сам: сначала приложение просит исполнителя снять работу, и только
    // подтверждённая отмена убирает сопоставление. Иначе поздний ответ отменённого запроса
    // выглядел бы как ответ на новый.
    fn requests_outside_view(
        // Cache, который помнит незавершённые запросы.
        &self,
        // Видимая часть библиотеки: адреса содержимого, нарисованные в последнем кадре.
        visible: &HashSet<PictureKey>,
        // Буфер для найденных запросов: он переиспользуется между кадрами.
        out: &mut Vec<RequestId>,
    ) {
        // Собираем запросы в порядке появления: порядок нужен лишь для устойчивости проверок.
        out.extend(
            self.pending
                .iter()
                .filter(|(_, request)| !visible.contains(request))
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
        let Some(picture) = self.pending.remove(&request) else {
            return false;
        };
        // Карточка покажет честное отсутствие media preview вместо выдуманного силуэта.
        self.unavailable.insert(picture);
        // Caller знает, что событие обработано библиотекой.
        true
    }

    /// Файл нашёлся на прежнем месте: прошлый отказ к нему больше не относится.
    pub(super) fn forget_failure(&mut self, content: MediaContentKey) {
        self.unavailable
            .retain(|picture| picture.content() != content);
        self.unheard.remove(&content);
    }

    // Запоминаем невозможность отправить визуальный запрос без выдуманного request identifier.
    fn mark_unavailable(&mut self, wanted: PictureKey) {
        // Карточка покажет честное отсутствие media preview до новой сессии документа.
        self.unavailable.insert(wanted);
    }

    // Отдаём texture содержимого без передачи владения UI-панели.
    pub(crate) fn thumbnail(&self, content: PictureKey) -> Option<egui::load::SizedTexture> {
        self.thumbnails.get(content).map(Picture::texture)
    }

    // Отдаём peaks содержимого без клонирования в каждую перерисовку карточки.
    pub(crate) fn waveform(&self, content: MediaContentKey) -> Option<&Waveform> {
        // UI рисует read-only точки, документ ими не владеет.
        self.hearing.wave(content)
    }

    // Проверяем terminal отсутствие результата для честной подписи карточки.
    pub(crate) fn is_unavailable(&self, picture: PictureKey) -> bool {
        // Карточка видео показывает миниатюру, карточка звука — волну: у каждой свой отказ.
        self.unavailable.contains(&picture)
            || (self.unheard.contains(&picture.content())
                && self.thumbnails.get(picture).is_none()
                && !self.is_pending(picture))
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

    // Сбрасываем все ресурсы на замене проекта: старые media IDs больше не действительны.
    pub(crate) fn clear(&mut self) {
        // Drop texture handles освобождает egui-ресурсы вместе с картой.
        self.thumbnails.clear();
        // Peaks старого документа не должны попасть в новые карточки.
        self.hearing = Hearing::default();
        self.unheard.clear();
        // Ответы старой сессии не имеют owner после clear.
        self.pending.clear();
        // Новый проект начинает без terminal отказов старых sources.
        self.unavailable.clear();
    }
}

// Адаптируем app-owned cache к read-only контракту панели библиотеки.
/// Доля длины ролика, с которой берётся обложка: самое начало часто чёрное.
const POSTER_POSITION: i64 = 10;

fn poster_time(duration: Time) -> Time {
    Time::from_ticks(duration.ticks() / POSTER_POSITION)
}

impl LibraryVisuals for LibraryMediaPresentation {
    // Собираем view только с заимствованиями: texture и peaks остаются во владении cache.
    fn visual_for(&self, picture: PictureKey) -> LibraryVisual<'_> {
        // Панель видит готовые данные и terminal state, но не pending map и не request lifecycle.
        LibraryVisual {
            // Texture передаётся только для чтения в painter.
            thumbnail: self.thumbnail(picture),
            // Peaks передаются без копирования на каждый кадр.
            waveform: self.waveform(picture.content()),
            // Terminal отсутствие результата рисуется вместо synthetic placeholder.
            unavailable: self.is_unavailable(picture),
        }
    }
}

// Flow библиотеки: request lifecycle живёт рядом с cache, а не в центральном `app::mod`.
impl EditorApp {
    /// Просит миниатюры для видимых карточек. Волны окно только называет ([`Self::seek_sounds`]), а слушает файлы служба.
    ///
    /// Ушедшее из вида сначала отменяется. Возвращает `true`, если работа ещё будет:
    /// по этому признаку окно просит следующий кадр.
    pub(super) fn sync_library_media(&mut self) {
        let wanted = self.wanted_library_media();
        self.retire_library_requests(&wanted.iter().copied().collect());
        let mut missing = wanted;
        missing.retain(|wanted| self.library_media.needs_thumbnail(*wanted));
        let mut asked = 0;
        for wanted in missing {
            let Some(intent) = self.library_intent(wanted) else {
                continue;
            };
            match self.media.submit(intent, self.media_clock) {
                Ok(request) => {
                    self.library_media.pending.insert(request, wanted);
                    asked += 1;
                }
                // Место освободит ответ на одну из прежних просьб, и он же разбудит окно.
                Err(SubmitError::QueueFull { .. }) => return,
                // Повторять бесполезно: карточка честно скажет, что картинки нет. Просьбой это не считается: ответа, который позвал бы к остальным карточкам, не будет.
                Err(SubmitError::Unsupported(_)) => self.library_media.mark_unavailable(wanted),
            }
            // Остальные попросят, когда придёт первый из этих ответов.
            if asked == LIBRARY_MEDIA_REQUESTS_PER_FRAME {
                return;
            }
        }
    }

    /// Миниатюры, нужные этому кадру, в порядке показа карточек.
    fn wanted_library_media(&self) -> Vec<PictureKey> {
        let document = self.controller.document();
        let cards = self.visible_library_media.iter().filter(|picture| {
            let source = document.media_source(picture.media());
            source.is_some_and(|source| {
                source.picture_key() == **picture && source.kind() == MediaKind::Video
            })
        });
        let mut seen = HashSet::new();
        cards.copied().filter(|item| seen.insert(*item)).collect()
    }

    fn library_intent(&self, wanted: PictureKey) -> Option<MediaIntent> {
        let document = self.controller.document();
        let source = document.media_source(wanted.media())?;
        Some(MediaIntent::Thumbnail {
            source: resolved_media_source(source),
            at: poster_time(source.duration()),
            size: thumbnail_request_size(
                source
                    .frame_size()
                    .unwrap_or(document.settings().frame_size()),
                self.config.layout.library_thumbnail_long_edge,
            ),
        })
    }

    /// Отменяет запросы, которых нет среди нужных.
    fn retire_library_requests(&mut self, wanted: &HashSet<PictureKey>) {
        let mut requests = core::mem::take(&mut self.offscreen_library_requests);
        self.library_media
            .requests_outside_view(wanted, &mut requests);
        for request in requests.drain(..) {
            // Отказ в отмене значит, что ответ уже в пути: его примем как обычно.
            if self
                .media
                .cancel_out_of_view(request, self.media_clock)
                .is_ok()
            {
                self.library_media.discard_request(request);
            }
        }
        self.offscreen_library_requests = requests;
    }

    // Применяем FrameReady библиотеки или возвращаем frame его другому owner без копирования.
    pub(super) fn follow_library_frame(
        &mut self,
        context: &Context,
        request: RequestId,
        frame: FramePicture,
    ) -> Option<FramePicture> {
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
    use crate::test_support::DirectEdits;
    // Импортируем egui context для terminal frame mismatch без настоящего окна.
    use egui::Context;
    // Импортируем frame payload, типизированный путь и request id для media boundary tests.
    use super::{FramePicture, PictureLoader};
    use crate::media::{FrameImage, MediaPath, RequestId};
    // Импортируем source specification и streams для production model→descriptor route.
    use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams, PictureKey};
    // Импортируем настройки и размер кадра для geometry source и bounded thumbnail policy.
    use crate::model::settings::{FrameSize, ProjectSettings};
    // Импортируем документ: он materializes source по production boundary.
    use crate::model::project::Project;
    // Импортируем устойчивый source address.
    use crate::model::ids::MediaId;
    use crate::model::time::Time;

    // Адрес содержимого тестового источника: идентификатор и исходная ревизия.
    fn key(value: u64) -> PictureKey {
        // Собираем источник моделью, а не подделкой: адрес берётся у настоящего владельца.
        let source = crate::model::media::MediaSource::new(
            MediaId::from_value(value),
            "clip.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(1),
        )
        .expect("valid test source");
        // Адрес содержимого только что созданного источника.
        source.picture_key()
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

    /// Файла не расслышали: карточка звука так и говорит, а соседняя ни при чём. Нашёлся файл — слушают снова.
    #[test]
    fn a_file_nobody_heard_is_named_on_its_own_card() {
        let mut cache = LibraryMediaPresentation::new(PictureLoader::default());
        let (deaf, other) = (key(1), key(2));
        cache.is_unheard(deaf.content());
        assert!(cache.is_unavailable(deaf));
        assert!(cache.waveform(deaf.content()).is_none());
        assert!(!cache.is_unavailable(other));
        // Пока карточка ждёт кадра, об отказе звука она молчит.
        cache.pending.insert(RequestId::of_test(1), deaf);
        assert!(!cache.is_unavailable(deaf));
        cache.pending.clear();
        cache.forget_failure(deaf.content());
        assert!(!cache.is_unavailable(deaf));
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
        let mut cache = LibraryMediaPresentation::new(PictureLoader::default());
        // Идентификатор request доступен тесту без запуска service.
        let request = RequestId::of_test(3);
        // Адрес содержимого источника, который сохранит свой идентификатор после Undo.
        let content = key(1);
        // Первый request был принят до удаления source.
        cache.pending.insert(request, content);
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
        let mut cache = LibraryMediaPresentation::new(PictureLoader::default());
        // Context нужен только для создания texture по готовому ответу.
        let context = Context::default();
        // Готовим один пиксель: размер значения не участвует в проверке ёмкости.
        let frame = FrameImage::new(1, 1, vec![0, 0, 0, 255]).expect("RGBA frame valid");
        // Загружаем миниатюры заметно больше ёмкости кэша.
        let loaded = 200_u64;
        for value in 1..=loaded {
            // Каждый источник адресуется своим содержимым.
            let content = key(value);
            // Request выдаётся службой в настоящем потоке, а в тесте — по номеру.
            let request = RequestId::of_test(value);
            // Помечаем и сразу закрываем запрос готовым ответом.
            cache.pending.insert(request, content);
            assert!(cache.accept_thumbnail(&context, request, FramePicture::Pixels(frame.clone())));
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
        let mut cache = LibraryMediaPresentation::new(PictureLoader::default());
        // Адрес содержимого источника и его запрос.
        let content = key(1);
        let request = RequestId::of_test(7);
        // Запрос принят службой.
        cache.pending.insert(request, content);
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
