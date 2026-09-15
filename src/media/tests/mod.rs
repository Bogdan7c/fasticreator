//! Тесты контракта медиасервисов: служба очереди и управляемый мок.
//! Проверяется поведение контракта, а не декодирование: настоящего движка здесь нет.

// Импортируем всё из родительского модуля контракта.
use super::*;
// Импортируем возможности исполнителя и причины недоступности разделов.
use super::capability::{Capability, MediaCapabilities, MediaFeature, UnavailableReason};
// Импортируем исходы сценария мока.
use super::mock::MockOutcome;
// Импортируем полезную нагрузку ответов, которая не является кадром.
use super::payload::SourceReport;
// Импортируем запрос, намерения и source descriptor: тесты мока подают запросы напрямую.
use super::request::{
    MediaIntent, MediaPath, MediaRequest, RequestId, ResolvedMediaSource, SessionGeneration,
    TaskWork, TransportState,
};
// Импортируем контракт исполнителя: тесты мока зовут его методы напрямую.
use super::provider::MediaProvider;
// Импортируем отказы службы и границу очереди.
use super::service::{CancelError, IN_FLIGHT_CAPACITY, SubmitError};
// Импортируем устойчивый идентификатор источника: в тестах он задаётся прямо.
use crate::model::ids::MediaId;
// Импортируем вид содержимого источника: отчёт о разборе называет его.
use crate::model::media::MediaKind;
// Импортируем размер кадра и качество preview: намерение обязано содержать оба значения проекта.
use crate::model::settings::{FrameSize, PreviewQuality};
// Импортируем точное время и диапазон источника для намерений.
use crate::model::time::{Time, TimeRange};

// Модуль тестов службы очереди и актуальности ответов.
mod service;
// Модуль тестов управляемого мока.
mod mock;

// Размер тестового кадра: небольшой, чтобы пиксели не занимали память зря.
const TEST_FRAME: (u32, u32) = (32, 18);

// Собираем размер кадра для тестов.
fn frame_size() -> FrameSize {
    // Размер задан положительными числами, поэтому проверка модели проходит.
    FrameSize::new(TEST_FRAME.0, TEST_FRAME.1)
        .expect("размер тестового кадра задан положительными числами")
}

// Собираем время документа из секунд: секунды входят в модель только этим путём.
fn at(seconds: f64) -> Time {
    // Тестовое время конечно, поэтому перевод не может отказать.
    Time::try_from_secs_f64(seconds).expect("тестовое время конечно")
}

// Собираем диапазон источника для запросов формы волны.
fn range(start: f64, end: f64) -> TimeRange {
    // Диапазон задан концом позже начала, поэтому проверка модели проходит.
    TimeRange::new(at(start), at(end)).expect("тестовый диапазон задан концом позже начала")
}

// Собираем часы службы из секунд.
fn clock(seconds: f64) -> MediaClock {
    // Часы теста задаются прямо, а не берутся из системы.
    MediaClock::from_secs(seconds)
}

// Собираем идентификатор источника для тестов.
fn media(value: u64) -> MediaId {
    // Значение выдал бы владелец документа; в тесте оно задаётся прямо.
    MediaId::from_value(value)
}

// Намерение «кадр превью на это время» с полным immutable snapshot.
fn preview(at_seconds: f64) -> MediaIntent {
    // Размер кадра приходит из настроек проекта, в тесте он задан прямо.
    MediaIntent::PreviewFrame {
        // Время на таймлайне проекта.
        at: at(at_seconds),
        // Размер кадра проекта.
        frame_size: frame_size(),
        // Полное качество не уменьшает размер в общих тестах контракта.
        quality: PreviewQuality::Full,
        // Служба не читает документ: пустой snapshot достаточен для теста очереди.
        composition: PreviewComposition::empty(),
    }
}

// Намерение «разобрать файл материала».
// Разбор идёт по пути: до анализа источника в документе ещё нет.
fn analyze() -> MediaIntent {
    // Имя файла в этом тесте не важно.
    analyze_named("clip.mp4")
}

// Намерение «разобрать файл с таким именем»: имя решает, что ответит мок.
fn analyze_named(file_name: &str) -> MediaIntent {
    // Путь задаётся прямо: мок файл не читает, правило синтетики живёт в имени.
    MediaIntent::AnalyzeSource {
        // Путь файла, который нужно разобрать.
        path: MediaPath::new(&format!("/media/{file_name}")).expect("путь теста не пустой"),
    }
}

// Намерение «миниатюра источника».
fn thumbnail(media_value: u64, at_seconds: f64) -> MediaIntent {
    // Миниатюра получает полный owned snapshot source для provider без доступа к Project.
    MediaIntent::Thumbnail {
        // Идентификатор, путь и intrinsic geometry не теряются на media boundary.
        source: ResolvedMediaSource::new(media(media_value))
            .with_asset_path(
                MediaPath::new(&format!("/media/thumbnail-{media_value}.mp4"))
                    .expect("thumbnail test path is non-empty"),
            )
            .with_video_frame_size(frame_size()),
        // Время внутри источника.
        at: at(at_seconds),
        // Размер миниатюры.
        size: frame_size(),
    }
}

// Служба над управляемым моком с заданным сценарием.
fn service(scenario: MockScenario) -> MediaService {
    // Мок становится исполнителем службы.
    MediaService::new(Box::new(MockMediaProvider::new(scenario)))
}

// Забираем события службы на этот момент времени.
fn pump(service: &mut MediaService, seconds: f64) -> Vec<MediaEvent> {
    // Готовим список событий кадра.
    let mut events = Vec::new();
    // Служба сама отсеивает устаревшее и чуждое.
    service.pump_into(clock(seconds), &mut events);
    // Возвращаем то, что дошло до интерфейса.
    events
}

// Собираем запрос напрямую: тесты мока проверяют исполнителя без службы.
fn request(intent: MediaIntent, number: u64) -> MediaRequest {
    // Служебные поля ставит служба; в тесте мока они задаются прямо.
    MediaRequest::new(
        // Идентификатор запроса.
        RequestId::of(number),
        // Первое поколение сессии.
        SessionGeneration::FIRST,
        // Начальная версия документа.
        DocumentStamp::INITIAL,
        // Намерение теста.
        intent,
    )
}
