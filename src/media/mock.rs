//! Управляемый мок медиасервиса: имитация вместо настоящего декодирования.
//!
//! Мок обозначен явно и не притворяется движком:
//! - файлов он не читает и кадров не декодирует: его кадр — синтетическая заливка, детерминированная снимком композиции и временем;
//! - служебный `RequestId` только коррелирует событие и никогда не влияет на пиксели;
//! - ресурсов GPU у него нет, поэтому «zero-copy» и настоящий декодер здесь не проверяются.
//!
//! Задержки и перестановка ответов воспроизводятся расписанием по часам службы:
//! запрос, поданный позже, может быть отвечен раньше, если его задержка короче.

// Импортируем длительность задержек: по ним мок назначает сроки ответов.
use std::time::Duration;

// Импортируем вид содержимого источника.
use crate::model::media::MediaKind;
// Импортируем размер кадра и качество preview.
use crate::model::settings::FrameSize;
// Импортируем точное время, диапазон и длину секунды в тиках.
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange};

// Импортируем таблицу возможностей исполнителя и раздел работы.
use super::capability::{MediaCapabilities, MediaFeature};
// Импортируем события, причину отмены и причину отказа.
use super::event::{CancelReason, MediaEvent, MediaFailure};
// Импортируем доменный кадр, его происхождение и причину отказа сборки.
use super::frame::{FrameImage, FrameImageError, FrameOrigin};
// Импортируем полезную нагрузку ответов, которая не является кадром.
use super::payload::{SourceReport, Waveform, WaveformPeak};
// Импортируем контракт исполнителя и часы, по которым он планирует работу.
use super::provider::{MediaClock, MediaProvider};
// Импортируем запрос, его снимок композиции и содержимое слоёв.
use super::request::{
    MediaIntent, MediaPath, MediaRequest, PreviewComposition, PreviewContent, RequestId,
};

// Задержка ответа по умолчанию: небольшая, но заметная — интерфейс не ждёт её.
const DEFAULT_LATENCY: Duration = Duration::from_millis(30);
// Задержка подтверждения отмены: нажатие отмены не равно мгновенному успеху.
const DEFAULT_CANCEL_LATENCY: Duration = Duration::from_millis(10);
// Сколько шагов прогресса отдаёт длительная задача: по ним видно, что задача идёт.
const TASK_STEPS: u32 = 4;
// Число точек выдуманной формы волны.
const WAVEFORM_PEAKS: usize = 16;
// Синий канал синтетического кадра: постоянная метка мока.
const MOCK_FRAME_BLUE: u8 = 0x40;
// Размер кадра, который мок объявляет видеопотоку: величина сценария, а не измерение файла.
const MOCK_VIDEO_FRAME: (u32, u32) = (1920, 1080);
// Расширения, которые мок считает звуковым материалом: правило синтетики, а не разбор файла.
const MOCK_AUDIO_EXTENSIONS: [&str; 6] = ["wav", "mp3", "m4a", "aac", "flac", "ogg"];
// Наименьшая выдуманная длительность материала в секундах.
const MOCK_MIN_SECONDS: u64 = 4;
// Разброс выдуманной длительности: разные имена дают разные материалы.
const MOCK_MAX_SPREAD_SECS: u64 = 40;

// Что мок отвечает на запросы одного раздела.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockOutcome {
    // Ответ приходит через задержку раздела.
    Ready,
    // Вместо ответа приходит отказ с причиной.
    Failed(MediaFailure),
    // Ответа не будет: запрос остаётся в работе до отмены.
    PendingForever,
}

// Сценарий мока: исход и задержка для каждого раздела работы.
// Таблицы адресуются номером раздела, поэтому порядок совпадает с `MediaFeature::ALL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MockScenario {
    // Исход ответа по разделам.
    outcomes: [MockOutcome; MediaFeature::COUNT],
    // Задержка ответа по разделам.
    latencies: [Duration; MediaFeature::COUNT],
}

// Начальный сценарий: все разделы отвечают готовым результатом с одинаковой задержкой.
impl Default for MockScenario {
    fn default() -> Self {
        // Мок умеет отвечать на каждый вид запроса: иначе приёмка шага была бы бессмысленной.
        Self {
            // Все разделы отвечают готовым результатом.
            outcomes: [MockOutcome::Ready; MediaFeature::COUNT],
            // Задержка одна для всех разделов.
            latencies: [DEFAULT_LATENCY; MediaFeature::COUNT],
        }
    }
}

// Реализация настройки сценария.
impl MockScenario {
    // Назначаем исход одного раздела, не меняя остальные.
    pub fn with_outcome(mut self, feature: MediaFeature, outcome: MockOutcome) -> Self {
        // Подменяем исход в таблице по номеру раздела.
        self.outcomes[feature.index()] = outcome;
        // Возвращаем сценарий для продолжения настройки.
        self
    }

    // Назначаем задержку ответа одного раздела: так воспроизводится перестановка ответов.
    pub fn with_latency(mut self, feature: MediaFeature, latency: Duration) -> Self {
        // Подменяем задержку в таблице по номеру раздела.
        self.latencies[feature.index()] = latency;
        // Возвращаем сценарий для продолжения настройки.
        self
    }

    // Читаем исход раздела.
    fn outcome(&self, feature: MediaFeature) -> MockOutcome {
        // Возвращаем исход по номеру раздела.
        self.outcomes[feature.index()]
    }

    // Читаем задержку раздела.
    fn latency(&self, feature: MediaFeature) -> Duration {
        // Возвращаем задержку по номеру раздела.
        self.latencies[feature.index()]
    }
}

// Заготовленный ответ мока: что именно он отдаст, когда срок наступит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MockAnswer {
    // Ответ по виду запроса: кадр, отчёт, форма волны, состояние транспорта или завершение задачи.
    Ready,
    // Промежуточный прогресс длительной задачи.
    Progress {
        // Сколько единиц работы сделано к этому шагу.
        done: u32,
        // Сколько единиц работы объявлено всего.
        total: u32,
    },
    // Отказ с причиной.
    Failed(MediaFailure),
    // Подтверждение отмены.
    Cancelled(CancelReason),
}

// Назначенный ответ: срок, запрос и заготовленный ответ.
#[derive(Debug, Clone, PartialEq)]
struct ScheduledResponse {
    // Момент времени, с которого ответ готов.
    due: MediaClock,
    // Запрос, по которому собирается ответ.
    request: MediaRequest,
    // Что именно мок ответит.
    answer: MockAnswer,
}

// Реализация выдачи назначенного ответа.
impl ScheduledResponse {
    // Отдаём ответ событием: по виду запроса мок собирает подходящую полезную нагрузку.
    fn deliver(&self, out: &mut Vec<MediaEvent>) {
        // Идентификатор запроса помечает событие.
        let request = self.request.id();
        // Разбираем заготовленный ответ по видам.
        match self.answer {
            // Подтверждение отмены приходит тем же путём, что и готовый результат.
            MockAnswer::Cancelled(reason) => out.push(MediaEvent::Cancelled { request, reason }),
            // Отказ приходит с причиной.
            MockAnswer::Failed(error) => out.push(MediaEvent::Failed { request, error }),
            // Прогресс длительной задачи работу не заканчивает.
            MockAnswer::Progress { done, total } => out.push(MediaEvent::Progress {
                request,
                done,
                total,
            }),
            // Готовый ответ зависит от вида запроса.
            MockAnswer::Ready => match self.request.intent() {
                // Разбор файла отдаёт выдуманный отчёт по имени файла.
                MediaIntent::AnalyzeSource { path } => out.push(MediaEvent::SourceAnalyzed {
                    request,
                    path: path.clone(),
                    report: simulated_report(path),
                }),
                // Миниатюра отдаёт синтетический кадр запрошенного размера.
                // Миниатюра не несёт композицию проекта: ей нужен только запрошенный источник.
                MediaIntent::Thumbnail { at, size, .. } => {
                    push_frame(out, request, *at, *size, None)
                }
                // Кадр preview получает разрешённую композицию и качество проекта.
                MediaIntent::PreviewFrame {
                    at,
                    frame_size,
                    quality,
                    composition,
                } => {
                    // Качество уменьшает реальный размер синтетического кадра тем же правилом,
                    // по которому будущий провайдер уменьшит работу декодера.
                    let size = quality.frame_size(*frame_size);
                    // Мок получает слои, а не читает документ сам.
                    push_frame(out, request, *at, size, Some(composition))
                }
                // Форма волны отдаёт выдуманный размах амплитуды.
                MediaIntent::Waveform { source, range } => out.push(MediaEvent::WaveformReady {
                    request,
                    // Адрес берём из owned descriptor, а не из недоступного provider-у документа.
                    media: source.media(),
                    waveform: simulated_waveform(*range),
                }),
                // Транспорт подтверждает команду, но приложение не использует это как второй clock.
                MediaIntent::Transport {
                    at,
                    state,
                    monitor_audio,
                } => out.push(MediaEvent::TransportReady {
                    request,
                    at: *at,
                    state: *state,
                    monitor_audio: *monitor_audio,
                }),
                // Длительная задача заканчивается завершением.
                MediaIntent::LongTask { .. } => out.push(MediaEvent::TaskFinished { request }),
            },
        }
    }
}

// Управляемый мок: ответы по сценарию вместо настоящего декодирования.
pub struct MockMediaProvider {
    // Что мок объявляет доступным: недоступный раздел служба не пропустит дальше.
    capabilities: MediaCapabilities,
    // Исходы и задержки ответов.
    scenario: MockScenario,
    // Назначенные ответы: срок наступает по часам службы, а не по системным.
    scheduled: Vec<ScheduledResponse>,
    // Запросы без ответа: они ждут отмены.
    unanswered: Vec<MediaRequest>,
}

// Реализация управляемого мока.
impl MockMediaProvider {
    // Собираем мок со сценарием и полным набором возможностей.
    pub fn new(scenario: MockScenario) -> Self {
        // Полный набор возможностей: мок умеет отвечать на каждый вид запроса.
        Self::with_capabilities(MediaCapabilities::all_supported(), scenario)
    }

    // Собираем мок с объявленными возможностями: так проверяется отказ с названной причиной.
    pub fn with_capabilities(capabilities: MediaCapabilities, scenario: MockScenario) -> Self {
        // Расписание пусто: пока ни одного запроса не подано.
        Self {
            // Возможности, объявленные исполнителем.
            capabilities,
            // Сценарий ответов.
            scenario,
            // Пустое расписание ответов.
            scheduled: Vec::new(),
            // Пустой список запросов без ответа.
            unanswered: Vec::new(),
        }
    }

    // Назначаем сроки ответов по сценарию.
    fn schedule(&mut self, request: &MediaRequest, now: MediaClock) {
        // Раздел работы определяет исход и задержку.
        let feature = request.intent().feature();
        // Срок ответа: текущий момент плюс задержка раздела.
        let due = now.advanced(self.scenario.latency(feature));
        // Разбираем исход, объявленный сценарием.
        match self.scenario.outcome(feature) {
            // Отказ приходит вместо ответа.
            MockOutcome::Failed(error) => self.scheduled.push(ScheduledResponse {
                // Срок отказа тот же, что у ответа раздела.
                due,
                // Запрос, к которому относится отказ.
                request: request.clone(),
                // Причина отказа объявлена сценарием.
                answer: MockAnswer::Failed(error),
            }),
            // Запрос остаётся в работе: ответа не будет, пока его не отменят.
            MockOutcome::PendingForever => self.unanswered.push(request.clone()),
            // Готовый ответ: у длительной задачи он расписан шагами прогресса.
            MockOutcome::Ready => match request.intent() {
                // Длительная задача отвечает не одним событием, а ходом работы.
                MediaIntent::LongTask { work } => self.schedule_task(request, now, work.units()),
                // Остальные запросы отвечают одним событием.
                _ => self.scheduled.push(ScheduledResponse {
                    // Срок ответа раздела.
                    due,
                    // Запрос, к которому относится ответ.
                    request: request.clone(),
                    // Ответ по виду запроса.
                    answer: MockAnswer::Ready,
                }),
            },
        }
    }

    // Раскладываем ход длительной задачи: шаги прогресса и завершение.
    fn schedule_task(&mut self, request: &MediaRequest, now: MediaClock, units: u32) {
        // Шаг прогресса идёт через задержку раздела после предыдущего шага.
        let step_latency = self.scenario.latency(request.intent().feature());
        // Объявляем ход работы по шагам.
        for step in 1..=TASK_STEPS {
            // Сколько работы сделано к этому шагу: последний шаг закрывает объявленный объём.
            let done = units.saturating_mul(step) / TASK_STEPS;
            // Срок шага: задержка, умноженная на номер шага.
            let step_due = now.advanced(step_latency * step);
            // Записываем шаг прогресса в расписание.
            self.scheduled.push(ScheduledResponse {
                // Срок шага.
                due: step_due,
                // Запрос длительной задачи.
                request: request.clone(),
                // Сколько работы сделано на шаге.
                answer: MockAnswer::Progress { done, total: units },
            });
        }
        // Завершение приходит следом за последним шагом.
        self.scheduled.push(ScheduledResponse {
            // Срок завершения отстоит на одну задержку дальше последнего шага.
            due: now.advanced(step_latency * (TASK_STEPS + 1)),
            // Запрос длительной задачи.
            request: request.clone(),
            // Задача завершена.
            answer: MockAnswer::Ready,
        });
    }

    // Забираем запрос из расписания вместе со всеми его ответами.
    // У длительной задачи ответов несколько, поэтому снимаются все.
    fn take_request(&mut self, request: RequestId) -> Option<MediaRequest> {
        // Запоминаем снятый запрос: он нужен для подтверждения отмены.
        let mut taken = None;
        // Убираем назначенные ответы этого запроса.
        self.scheduled.retain(|response| {
            // Чужие ответы остаются в расписании.
            if response.request.id() != request {
                return true;
            }
            // Запрос снят: сохраняем его для подтверждения.
            taken = Some(response.request.clone());
            // Запись о назначенном ответе больше не нужна.
            false
        });
        // Если ответы уже назначены, запрос найден.
        if taken.is_some() {
            return taken;
        }
        // Иначе запрос ждал отмены без ответа.
        let position = self
            .unanswered
            .iter()
            .position(|pending| pending.id() == request)?;
        // Забираем запрос из списка ожидающих отмены.
        Some(self.unanswered.remove(position))
    }
}

// Реализация контракта исполнителя управляемым моком.
impl MediaProvider for MockMediaProvider {
    // Отдаём объявленные возможности.
    fn capabilities(&self) -> MediaCapabilities {
        // Возможности заданы при сборке мока.
        self.capabilities
    }

    // Принимаем запрос и назначаем срок ответа: вызов не ждёт результата.
    fn submit(&mut self, request: &MediaRequest, now: MediaClock) {
        // Раскладываем ответы по сценарию.
        self.schedule(request, now);
    }

    // Отдаём те ответы, чей срок уже наступил.
    fn drain(&mut self, now: MediaClock, out: &mut Vec<MediaEvent>) {
        // Идём по расписанию, сохраняя порядок назначения: перестановка задаётся разными задержками.
        let mut index = 0;
        // Перебираем назначенные ответы от первого к последнему.
        while index < self.scheduled.len() {
            // Срок не наступил: ответ ждёт следующего кадра.
            if !now.reached(self.scheduled[index].due) {
                // Переходим к следующему ответу.
                index += 1;
                // Этот ответ пока не готов.
                continue;
            }
            // Срок наступил: ответ уходит интерфейсу, а запись о нём снимается.
            let response = self.scheduled.remove(index);
            // Отдаём ответ событием.
            response.deliver(out);
        }
    }

    // Снимаем работу по запросу и подтверждаем отмену с задержкой.
    fn cancel(&mut self, request: RequestId, reason: CancelReason, now: MediaClock) {
        // Забираем запрос вместе с назначенными ответами: результат отменённого запроса не нужен.
        let Some(cancelled) = self.take_request(request) else {
            // Работа по запросу уже отдана: подтверждать нечего.
            return;
        };
        // Подтверждение приходит с задержкой: нажатие отмены не равно мгновенному успеху.
        self.scheduled.push(ScheduledResponse {
            // Срок подтверждения отмены.
            due: now.advanced(DEFAULT_CANCEL_LATENCY),
            // Отменённый запрос.
            request: cancelled,
            // Причина отмены возвращается той же, с которой её попросили.
            answer: MockAnswer::Cancelled(reason),
        });
    }
}

// Отвечаем кадром или отказом, если кадр такого размера собрать не удалось.
fn push_frame(
    // Буфер событий, куда уйдёт результат.
    out: &mut Vec<MediaEvent>,
    // Идентификатор запроса, который помечает результат.
    request: RequestId,
    // Время кадра на таймлайне.
    at: Time,
    // Фактический размер, выбранный качеством preview.
    size: FrameSize,
    // Композиция проекта у preview или отсутствие композиции у миниатюры.
    composition: Option<&PreviewComposition>,
) {
    // Синтетическая метка композиции доказывает, что мок получил снимок от приложения.
    let composition_marker = composition_marker(composition);
    // Разбираем результат сборки синтетического кадра.
    match simulated_frame(at, size, composition_marker) {
        // Кадр собрался: ответ уходит с пикселями.
        Ok(frame) => out.push(MediaEvent::FrameReady { request, at, frame }),
        // Кадр такого размера не собрался: честный отказ вместо паники.
        Err(_) => out.push(MediaEvent::Failed {
            request,
            error: MediaFailure::DecodeFailed,
        }),
    }
}

// Считаем короткую метку разрешённой композиции для синтетического кадра.
pub(crate) fn composition_marker(composition: Option<&PreviewComposition>) -> u8 {
    // Начинаем с постоянной метки управляемого мока.
    let mut marker = MOCK_FRAME_BLUE;
    // Миниатюра не несёт композицию: её метка остаётся постоянной.
    let Some(composition) = composition else {
        return marker;
    };
    // Каждый слой влияет на метку: split меняет `ClipId`, даже если источник один.
    for layer in composition.layers() {
        // Учитываем экземпляр клипа и точное вычисленное время слоя.
        marker = marker
            .wrapping_add(layer.clip().value() as u8)
            .wrapping_add(layer.source_time().ticks() as u8);
        // Визуальный transform тоже входит в document snapshot и влияет на синтетический результат.
        let transform = layer.transform();
        marker = marker
            .wrapping_add(transform.scale.to_bits() as u8)
            .wrapping_add(transform.pos_x.to_bits() as u8)
            .wrapping_add(transform.pos_y.to_bits() as u8)
            .wrapping_add(transform.rotation.to_bits() as u8)
            .wrapping_add(transform.opacity.to_bits() as u8)
            .wrapping_add(u8::from(transform.uniform_scale))
            .wrapping_add(u8::from(transform.blend));
        // Медиа и текст разрешаются приложением до отправки моку.
        match layer.content() {
            // Учитываем источник, поток, имя и optional path из snapshot, а не из документа.
            PreviewContent::Media(source) => {
                // Устойчивый адрес источника участвует в синтетической метке.
                marker = marker.wrapping_add(source.media().value() as u8);
                // Выбранный video/audio поток меняет изображение, как изменил бы будущий provider.
                marker = marker.wrapping_add(match source.stream() {
                    MediaKind::Video => 1,
                    MediaKind::Audio => 2,
                });
                // Имя и путь доказывают, что provider читает исключительно собственный snapshot.
                for byte in source
                    .name()
                    .bytes()
                    .chain(source.asset_path().into_iter().flat_map(str::bytes))
                {
                    // Смешиваем каждый байт без создания конкатенированной строки.
                    marker = marker.wrapping_add(byte);
                }
            }
            // Текстовый слой влияет своими байтами.
            PreviewContent::Text(text) => {
                for byte in text.bytes() {
                    // Смешиваем каждый байт текста без копирования строки.
                    marker = marker.wrapping_add(byte);
                }
            }
        }
    }
    // Возвращаем готовую метку композиции.
    marker
}

// Собираем синтетический кадр мока: это не изображение медиа, а заливка из времени и композиции.
// Результат не зависит от `RequestId`: одинаковые документ и время обязаны давать одинаковые пиксели.
pub(crate) fn simulated_frame(
    // Время кадра на таймлайне.
    at: Time,
    // Размер синтетического изображения.
    size: FrameSize,
    // Метка композиции, которую принёс запрос preview.
    composition_marker: u8,
) -> Result<FrameImage, FrameImageError> {
    // Узнаём размер буфера пикселей: четыре байта на пиксель.
    let bytes = FrameImage::buffer_bytes(size.width(), size.height())?;
    // Готовим буфер под заливку.
    let mut pixels = vec![0u8; bytes];
    // Точный момент кадра разносится по двум каналам, чтобы различать и субкадровое время.
    let ticks = at.ticks() as u64;
    // Младший байт времени.
    let red = ticks as u8;
    // Следующий байт времени.
    let green = (ticks >> 8) as u8;
    // Красим пиксели: каждая четвёрка байт — один пиксель.
    let (rgba_pixels, _) = pixels.as_chunks_mut::<4>();
    for pixel in rgba_pixels {
        // Красный канал: младшая часть точного времени кадра.
        pixel[0] = red;
        // Зелёный канал: следующая часть точного времени кадра.
        pixel[1] = green;
        // Синий канал: снимок композиции проекта.
        pixel[2] = composition_marker;
        // Прозрачность: кадр непрозрачный.
        pixel[3] = 0xFF;
    }
    // Явно помечаем заливку как mock: UI не должен называть её декодированным медиа.
    FrameImage::new(FrameOrigin::Simulated, size.width(), size.height(), pixels)
}

// Собираем выдуманный отчёт о файле: мок файл не читает, он придумывает ответ по имени.
//
// Правило синтетики описано здесь одним местом, чтобы тесты могли опираться на него,
// а не на догадки:
// - имя с расширением из списка звуковых даёт звуковой поток;
// - остальные имена дают видео с постоянным размером кадра мока;
// - длительность считается из имени детерминированно: разные имена дают разный материал,
//   одинаковые — одинаковый.
// Отказ разбора объявляется сценарием (`MockScenario`), а не именем файла: мок не играет
// в «битый файл» и не выдаёт имя за подтверждённый кодек.
fn simulated_report(path: &MediaPath) -> SourceReport {
    // Имя файла без каталогов: по нему мок придумывает ответ.
    let name = path.file_name();
    // Расширение в нижнем регистре: регистр в имени файла не должен менять ответ.
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    // Звуковые расширения мок объявляет звуковым материалом.
    let is_audio = MOCK_AUDIO_EXTENSIONS.contains(&extension.as_str());
    // Длительность считается из имени: сумма байтов задаёт число секунд сверх минимума.
    let spread = name.bytes().map(u64::from).sum::<u64>() % MOCK_MAX_SPREAD_SECS;
    // Итоговая длительность: минимальная плюс разброс по имени.
    let seconds = MOCK_MIN_SECONDS + spread;
    // Переводим выдуманные секунды в точное время документа.
    let duration = Time::from_ticks(TICKS_PER_SECOND * seconds as i64);
    // Звуковой материал описывается звуковым потоком.
    if is_audio {
        // Отчёт об источнике с найденным звуковым потоком.
        return SourceReport::of(MediaKind::Audio, duration).with_audio();
    }
    // Размер кадра объявлен здесь же положительными числами, поэтому проверка модели проходит.
    let frame_size = FrameSize::new(MOCK_VIDEO_FRAME.0, MOCK_VIDEO_FRAME.1)
        .expect("размер кадра мока задан положительными числами");
    // Отчёт о видеоматериале объявляет видео и звук: у ролика обычно есть обе дорожки.
    SourceReport::of(MediaKind::Video, duration)
        .with_video(frame_size)
        .with_audio()
}

// Собираем выдуманную форму волны: мок не читает звук, он рисует предсказуемый размах.
fn simulated_waveform(range: TimeRange) -> Waveform {
    // Объявляем точки формы волны по порядку от начала диапазона к концу.
    let peaks = (0..WAVEFORM_PEAKS)
        // Считаем точку по её номеру.
        .map(|index| {
            // Доля диапазона, к которой относится точка.
            let fraction = index as f32 / WAVEFORM_PEAKS as f32;
            // Размах растёт к середине диапазона: у выдуманной формы волны есть огибающая.
            let amplitude = 0.2 + 0.6 * (fraction * core::f32::consts::PI).sin();
            // Точка хранит нижнюю и верхнюю границу размаха.
            WaveformPeak::new(-amplitude, amplitude)
        })
        // Собираем точки в список.
        .collect();
    // Форма волны относится к запрошенному диапазону источника.
    Waveform::new(range, peaks)
}

// Проверки неизменности синтетических кадров для одинакового document snapshot и времени.
#[cfg(test)]
mod tests {
    // Импортируем внутренние помощники и контракты этого модуля.
    use super::*;

    // Извлекаем кадр из единственного ожидаемого события.
    fn ready_frame(events: Vec<MediaEvent>) -> FrameImage {
        // Берём ровно первый ответ тестового мока.
        let event = events.into_iter().next().expect("mock returned one event");
        // Только готовый кадр допустим для корректного размера синтетики.
        let MediaEvent::FrameReady { frame, .. } = event else {
            panic!("mock returned a terminal failure instead of a frame");
        };
        // Возвращаем доменные RGBA-пиксели без обращения к egui.
        frame
    }

    // RequestId не меняет пиксели одного и того же снимка и момента.
    #[test]
    fn request_identifier_does_not_change_synthetic_preview_pixels() {
        // Строим валидный маленький размер, достаточный для одного RGBA-кадра.
        let size = FrameSize::new(2, 2).expect("positive synthetic frame size");
        // Один immutable snapshot соответствует одной ревизии документа.
        let composition = PreviewComposition::empty();
        // Первый request получает свой служебный идентификатор.
        let mut first_events = Vec::new();
        push_frame(
            &mut first_events,
            RequestId::of_test(1),
            Time::from_ticks(42),
            size,
            Some(&composition),
        );
        // Второй request отличается только корреляционным идентификатором.
        let mut second_events = Vec::new();
        push_frame(
            &mut second_events,
            RequestId::of_test(2),
            Time::from_ticks(42),
            size,
            Some(&composition),
        );
        // Сравниваем весь изображённый RGBA-буфер, а не один выбранный канал.
        assert_eq!(
            ready_frame(first_events).pixels(),
            ready_frame(second_events).pixels()
        );
    }
}
