//! Тесты управляемого мока: задержки, перестановка ответов и метки синтетических кадров.
//! Это проверки имитации, а не декодера: настоящих файлов мок не читает.

// Импортируем помощники тестов и типы контракта.
use super::*;
// Импортируем длительность задержек, которыми задаётся сценарий.
use std::time::Duration;

// Ответ на запрос, поданный позже, приходит раньше — если его задержка короче.
#[test]
fn a_later_request_with_a_shorter_latency_is_answered_first() {
    // Миниатюра на первой секунде отвечает долго, остальные быстро.
    let scenario = MockScenario::default()
        .with_latency(MediaFeature::Thumbnails, Duration::from_millis(10))
        .with_latency_at(at(1.0), Duration::from_millis(500));
    // Собираем мок с таким сценарием.
    let mut provider = MockMediaProvider::new(scenario);
    // Долгий запрос подаётся первым, быстрый — вторым.
    provider.submit(&request(thumbnail(2, 1.0), 0), clock(0.0));
    provider.submit(&request(thumbnail(2, 2.0), 1), clock(0.0));
    // Забираем ответы, чей срок уже наступил.
    let mut events = Vec::new();
    provider.drain(clock(0.02), &mut events);
    // Раньше пришёл ответ на поданный позже запрос.
    assert!(
        matches!(events.as_slice(), [MediaEvent::FrameReady { at: time, .. }] if *time == at(2.0)),
        "первым приходит ответ с короткой задержкой"
    );
    // На следующем сроке приходит долгий.
    events.clear();
    provider.drain(clock(0.6), &mut events);
    assert!(matches!(
        events.as_slice(),
        [MediaEvent::FrameReady { at: time, .. }] if *time == at(1.0)
    ));
}

// Синтетические кадры различимы, когда запросы задают разное пользовательское время.
#[test]
fn synthetic_frames_reflect_the_requested_timeline_time() {
    // Собираем мок с обычным сценарием.
    let mut provider = MockMediaProvider::new(MockScenario::default());
    // Подаём два preview запроса одной дорожки в разных позициях таймлайна.
    provider.submit(&request(thumbnail(2, 1.0), 0), clock(0.0));
    provider.submit(&request(thumbnail(2, 1.5), 1), clock(0.0));
    // Забираем оба готовых кадра.
    let mut events = Vec::new();
    provider.drain(clock(1.0), &mut events);
    // Собираем кадры из событий.
    let frames: Vec<&FrameImage> = events
        // Разбираем события по видам.
        .iter()
        // Нас интересуют только готовые кадры.
        .filter_map(|event| match event {
            // Кадр приходит с пикселями.
            MediaEvent::FrameReady {
                frame: FramePicture::Pixels(frame),
                ..
            } => Some(frame),
            // Остальные события кадра не несут.
            _ => None,
        })
        // Собираем кадры в список.
        .collect();
    // Оба ответа пришли готовыми кадрами.
    assert_eq!(frames.len(), 2, "оба запроса получили кадр");
    // Разное пользовательское время даёт различимые синтетические пиксели.
    assert_ne!(
        frames[0].pixels(),
        frames[1].pixels(),
        "кадр должен отражать время, которое запросил пользователь"
    );
    // Размер кадра совпадает с запрошенным: миниатюра не подменяет размер проекта.
    assert_eq!(frames[0].width(), frame_size().width());
    // Высота кадра тоже совпадает с запрошенной.
    assert_eq!(frames[0].height(), frame_size().height());
}

// Мок объявляет ровно те возможности, которые ему задали: причина недоступности сохраняется.
#[test]
fn declared_capabilities_are_reported_with_their_reason() {
    // Исполнитель объявляет кадры превью недоступными: настоящего движка нет.
    let capabilities = MediaCapabilities::all_supported().with(
        // Раздел, который недоступен.
        MediaFeature::Thumbnails,
        // Причина недоступности.
        Capability::Unsupported(UnavailableReason::EngineMissing),
    );
    // Собираем мок с такими возможностями.
    let provider = MockMediaProvider::with_capabilities(capabilities, MockScenario::default());
    // Недоступный раздел отвечает своей причиной.
    assert_eq!(
        provider.capabilities().of(MediaFeature::Thumbnails),
        Capability::Unsupported(UnavailableReason::EngineMissing)
    );
}
