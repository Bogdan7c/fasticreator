//! Представление медиа библиотеки: отдельные текстуры миниатюр и данные формы волны.
//!
//! Этот модуль владеет ресурсами отображения и сопоставлением request→источник.
//! Документом владеет контроллер, а отправку запросов решает `EditorApp`.

// Импортируем хеш-коллекции: адреса источников и запросов устойчивы и не требуют порядка.
use std::collections::{HashMap, HashSet};

// Импортируем типы egui: текстуры принадлежат presentation, а не карточкам.
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

// Импортируем происхождение, пиксели и request идентификатор медиасервиса.
use crate::media::{FrameImage, FrameOrigin, RequestId};
// Импортируем peaks формы волны.
use crate::media::payload::Waveform;
// Импортируем устойчивый адрес источника документа.
use crate::model::ids::MediaId;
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
    Thumbnail(MediaId),
    // Запрос точек формы волны аудиоматериала.
    Waveform(MediaId),
}

// Загруженная миниатюра: texture и её честное происхождение.
struct LibraryThumbnail {
    // Текстура egui, которой владеет cache до замены документа.
    texture: TextureHandle,
    // Provider явно называет synthetic результат, поэтому UI не гадает по пикселям.
    origin: FrameOrigin,
}

// Кэш медиарезультатов карточек библиотеки: один результат на подтверждённый источник.
pub(crate) struct LibraryMediaPresentation {
    // Загруженные текстуры video sources.
    thumbnails: HashMap<MediaId, LibraryThumbnail>,
    // Готовые peaks audio sources.
    waveforms: HashMap<MediaId, Waveform>,
    // Незавершённые запросы сопоставляются с источником до прихода события.
    pending: HashMap<RequestId, LibraryMediaRequest>,
    // Terminal failure или отмена не ставят один и тот же request в бесконечный цикл.
    unavailable: HashSet<MediaId>,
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
            thumbnails: HashMap::new(),
            // Audio peaks ещё не получены.
            waveforms: HashMap::new(),
            // Service requests ещё не отправлены.
            pending: HashMap::new(),
            // Ошибок источников пока нет.
            unavailable: HashSet::new(),
        }
    }

    // Нужен ли первичный thumbnail request для источника.
    pub(crate) fn needs_thumbnail(&self, media: MediaId) -> bool {
        // Результат, ожидание или terminal failure уже дают карточке определённое состояние.
        !self.thumbnails.contains_key(&media)
            && !self
                .pending
                .values()
                .any(|request| *request == LibraryMediaRequest::Thumbnail(media))
            && !self.unavailable.contains(&media)
    }

    // Нужен ли первичный waveform request для источника.
    pub(crate) fn needs_waveform(&self, media: MediaId) -> bool {
        // Результат, ожидание или terminal failure уже дают карточке определённое состояние.
        !self.waveforms.contains_key(&media)
            && !self
                .pending
                .values()
                .any(|request| *request == LibraryMediaRequest::Waveform(media))
            && !self.unavailable.contains(&media)
    }

    // Запоминаем request миниатюры, только когда сервис его действительно принял.
    pub(crate) fn mark_thumbnail_pending(&mut self, request: RequestId, media: MediaId) {
        // Один request принадлежит ровно одному kind/source result.
        self.pending
            .insert(request, LibraryMediaRequest::Thumbnail(media));
    }

    // Запоминаем request формы волны, только когда сервис его действительно принял.
    pub(crate) fn mark_waveform_pending(&mut self, request: RequestId, media: MediaId) {
        // Один request принадлежит ровно одному kind/source result.
        self.pending
            .insert(request, LibraryMediaRequest::Waveform(media));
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
        let media = match request_kind {
            // Готовый frame принадлежит ожидаемой video thumbnail.
            LibraryMediaRequest::Thumbnail(media) => media,
            // Provider нарушил контракт: закрываем waveform ожидание без вечной перерисовки.
            LibraryMediaRequest::Waveform(media) => {
                self.unavailable.insert(media);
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
        // Texture name устойчиво адресует источник и создаётся только по готовому ответу.
        let texture = context.load_texture(
            format!("library-thumbnail-{}", media.value()),
            image,
            TextureOptions::LINEAR,
        );
        // Новый результат заменяет прежний ресурс того же source.
        self.thumbnails
            .insert(media, LibraryThumbnail { texture, origin });
        // Успех снимает прежний terminal marker, если provider стал доступен после новой сессии.
        self.unavailable.remove(&media);
        // Event принадлежал library cache и больше не pending.
        true
    }

    // Принимаем peaks или закрываем mismatched terminal event без утечки pending request.
    pub(crate) fn accept_waveform(
        &mut self,
        // Идентификатор пришедшего события.
        request: RequestId,
        // Source, который назвал provider.
        media: MediaId,
        // Данные формы волны.
        waveform: Waveform,
    ) -> bool {
        // Неизвестное событие нельзя забирать у другого consumer.
        let Some(request_kind) = self.pending.remove(&request) else {
            return false;
        };
        // Terminal response обязан соответствовать виду и адресу исходного request.
        let expected_media = match request_kind {
            // Готовые peaks относятся к ожидающей waveform request.
            LibraryMediaRequest::Waveform(expected_media) => expected_media,
            // Provider нарушил контракт: закрываем thumbnail ожидание без вечной перерисовки.
            LibraryMediaRequest::Thumbnail(expected_media) => {
                self.unavailable.insert(expected_media);
                return true;
            }
        };
        // Request и событие обязаны называть один source; несовпадение становится terminal failure.
        if expected_media != media {
            self.unavailable.insert(expected_media);
            return true;
        }
        // Сохраняем готовые peaks у их источника.
        self.waveforms.insert(media, waveform);
        // Успех снимает terminal marker источника.
        self.unavailable.remove(&media);
        // Event действительно принадлежал library cache.
        true
    }

    // Есть ли принятый request, для которого окну нужно продолжать прокачивать media service.
    pub(crate) fn has_pending(&self) -> bool {
        // Любая запись ждёт terminal event в следующем UI-кадре.
        !self.pending.is_empty()
    }

    // Отдаём адрес source ожидаемого request, не закрывая его до проверки живого документа.
    pub(crate) fn pending_media(&self, request: RequestId) -> Option<MediaId> {
        // Оба вида request привязаны к одному устойчивому адресу источника.
        self.pending.get(&request).map(|request| match request {
            LibraryMediaRequest::Thumbnail(media) | LibraryMediaRequest::Waveform(media) => *media,
        })
    }

    // Забываем request удалённого source: это не provider failure и Undo обязан разрешить retry.
    pub(crate) fn discard_request(&mut self, request: RequestId) -> bool {
        // Удаление source закрывает только сопоставление request→source без terminal marker.
        self.pending.remove(&request).is_some()
    }

    // Закрываем ожидающий request отказом или отменой без подмены существующего результата.
    pub(crate) fn reject_request(&mut self, request: RequestId) -> bool {
        // Только request библиотеки может изменить её terminal state.
        let Some(request) = self.pending.remove(&request) else {
            return false;
        };
        // Оба вида результата адресуются источником.
        let media = match request {
            LibraryMediaRequest::Thumbnail(media) | LibraryMediaRequest::Waveform(media) => media,
        };
        // Карточка покажет честное отсутствие media preview вместо выдуманного силуэта.
        self.unavailable.insert(media);
        // Caller знает, что событие обработано библиотекой.
        true
    }

    // Запоминаем невозможность отправить визуальный запрос без выдуманного request identifier.
    pub(crate) fn mark_unavailable(&mut self, media: MediaId) {
        // Карточка покажет честное отсутствие media preview до новой сессии документа.
        self.unavailable.insert(media);
    }

    // Отдаём texture источника без передачи владения UI-панели.
    pub(crate) fn thumbnail(&self, media: MediaId) -> Option<&TextureHandle> {
        // Карточка только рисует texture handle, lifecycle остаётся у cache.
        self.thumbnails
            .get(&media)
            .map(|thumbnail| &thumbnail.texture)
    }

    // Отдаём происхождение thumbnail для видимой маркировки mock результата.
    pub(crate) fn thumbnail_origin(&self, media: MediaId) -> Option<FrameOrigin> {
        // Copy enum не требует клонировать texture или pixels.
        self.thumbnails
            .get(&media)
            .map(|thumbnail| thumbnail.origin)
    }

    // Отдаём peaks источника без клонирования в каждую перерисовку карточки.
    pub(crate) fn waveform(&self, media: MediaId) -> Option<&Waveform> {
        // UI рисует read-only точки, документ ими не владеет.
        self.waveforms.get(&media)
    }

    // Проверяем terminal отсутствие результата для честной подписи карточки.
    pub(crate) fn is_unavailable(&self, media: MediaId) -> bool {
        // Один source имеет общий terminal marker для своего visual result.
        self.unavailable.contains(&media)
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
    fn visual_for(&self, media: MediaId) -> LibraryVisual<'_> {
        // Панель видит готовые данные и terminal state, но не pending map и не request lifecycle.
        LibraryVisual {
            // Texture передаётся только для чтения в painter.
            thumbnail: self.thumbnail(media),
            // Mock origin нужен исключительно для правдивой маркировки.
            thumbnail_origin: self.thumbnail_origin(media),
            // Peaks передаются без копирования на каждый кадр.
            waveform: self.waveform(media),
            // Terminal отсутствие результата рисуется вместо synthetic placeholder.
            unavailable: self.is_unavailable(media),
        }
    }
}

// Flow библиотеки: request lifecycle живёт рядом с cache, а не в центральном `app::mod`.
impl EditorApp {
    // Отправляем первичные visual requests только для подтверждённых источников библиотеки.
    pub(super) fn sync_library_media(&mut self) {
        // Старые и вручную созданные source без report geometry берут безопасный fallback проекта.
        let fallback_frame_size = self.controller.document().settings().frame_size();
        // Источники читаем по одному: intent владеет только простыми копируемыми значениями.
        for source in self.controller.document().media_sources() {
            // Устойчивый адрес нужен и request, и кэшу результата.
            let media = source.id();
            // Визуальный вид первичного потока определяет единственный первичный запрос карточки.
            match source.kind() {
                // Видео получает frame result, который cache загрузит как texture.
                MediaKind::Video if self.library_media.needs_thumbnail(media) => {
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
                        Ok(request) => self.library_media.mark_thumbnail_pending(request, media),
                        // QueueFull остаётся временным и будет повторён следующим кадром без notice storm.
                        Err(SubmitError::QueueFull { .. }) => {}
                        // Unsupported — terminal состояние карточки, не бесконечная повторная отправка.
                        Err(SubmitError::Unsupported(_)) => {
                            self.library_media.mark_unavailable(media)
                        }
                    }
                }
                // Аудиокарточка получает peaks на всём подтверждённом диапазоне исходника.
                MediaKind::Audio if self.library_media.needs_waveform(media) => {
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
                        Ok(request) => self.library_media.mark_waveform_pending(request, media),
                        // Временная перегрузка не становится permanent failure источника.
                        Err(SubmitError::QueueFull { .. }) => {}
                        // Provider без waveform capability не должен заставлять UI притворяться волной.
                        Err(SubmitError::Unsupported(_)) => {
                            self.library_media.mark_unavailable(media)
                        }
                    }
                }
                // Готовый, ожидающий или terminal источник не создаёт дублирующий request.
                _ => {}
            }
        }
    }

    // Применяем FrameReady библиотеки или возвращаем frame его другому owner без копирования.
    pub(super) fn follow_library_frame(
        &mut self,
        context: &Context,
        request: RequestId,
        frame: FrameImage,
    ) -> Option<FrameImage> {
        // Request принадлежит library cache только когда тот помнит его source owner.
        let Some(media) = self.library_media.pending_media(request) else {
            return Some(frame);
        };
        // Удалённый source закрывает ожидание без загрузки texture старого документа.
        if self.controller.document().media_source(media).is_none() {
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
        let Some(expected_media) = self.library_media.pending_media(request) else {
            return false;
        };
        // Удалённый ожидаемый source не получает завершившийся result.
        if self
            .controller
            .document()
            .media_source(expected_media)
            .is_none()
        {
            self.library_media.discard_request(request);
            return true;
        }
        // Cache проверяет kind и payload media, закрывая malformed terminal event.
        self.library_media.accept_waveform(request, media, waveform)
    }
    // Закрываем library request по Failed или Cancelled без смешения со статусом preview.
    pub(super) fn follow_library_terminal(&mut self, request: RequestId) -> bool {
        // Request не принадлежит библиотеке, если cache не помнит его source owner.
        let Some(media) = self.library_media.pending_media(request) else {
            return false;
        };
        // Удалённый source не получает terminal provider marker: Undo должен разрешить retry.
        if self.controller.document().media_source(media).is_none() {
            self.library_media.discard_request(request);
            return true;
        }
        // Живой source честно показывает terminal failure или отмену.
        self.library_media.reject_request(request)
    }
}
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
    use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
    // Импортируем настройки и размер кадра для geometry source и bounded thumbnail policy.
    use crate::model::settings::{FrameSize, ProjectSettings};
    // Импортируем документ: он materializes source по production boundary.
    use crate::model::project::Project;
    // Импортируем устойчивый source address.
    use crate::model::ids::MediaId;
    // Импортируем проверенный диапазон waveform.
    use crate::model::time::{Time, TimeRange};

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
        // Первый идентификатор source принадлежит только этому тесту.
        let media = MediaId::from_value(1);
        // Помечаем waveform request как принятый service.
        cache.mark_waveform_pending(request, media);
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
        assert!(cache.is_unavailable(media));
    }

    // WaveformReady с чужим source закрывает ожидаемый request, не присваивая данные чужой карточке.
    #[test]
    fn wrong_waveform_source_closes_the_expected_request() {
        // Cache ждёт waveform у первого source.
        let mut cache = LibraryMediaPresentation::new();
        // Идентификатор request доступен тесту без запуска service.
        let request = RequestId::of_test(2);
        // Ожидаемый source request.
        let expected_media = MediaId::from_value(1);
        // Чужой source, который ошибочно назвал provider.
        let reported_media = MediaId::from_value(2);
        // Помечаем waveform request как принятый service.
        cache.mark_waveform_pending(request, expected_media);
        // Собираем валидную пустую waveform payload: protocol mismatch тестирует именно source.
        let waveform = Waveform::new(
            TimeRange::new(Time::ZERO, Time::from_ticks(1)).expect("range is non-empty"),
            Vec::new(),
        );
        // Cache забирает terminal event и не сохраняет его для reported source.
        assert!(cache.accept_waveform(request, reported_media, waveform));
        // Terminal mismatch не оставляет request pending.
        assert!(!cache.has_pending());
        // Ожидаемая карточка получает честное отсутствие waveform.
        assert!(cache.is_unavailable(expected_media));
        // Чужая карточка не получает ошибочные peaks.
        assert!(cache.waveform(reported_media).is_none());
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
        // Source сохранил свой устойчивый идентификатор после Undo.
        let media = MediaId::from_value(1);
        // Первый request был принят до удаления source.
        cache.mark_thumbnail_pending(request, media);
        // Удаление source не является отказом provider и только забывает request mapping.
        assert!(cache.discard_request(request));
        // Пока source отсутствует, cache не удерживает idle repaint.
        assert!(!cache.has_pending());
        // После Undo source снова существует с тем же MediaId и следующий request разрешён.
        assert!(cache.needs_thumbnail(media));
    }
}
