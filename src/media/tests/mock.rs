//! Тесты управляемого мока: задержки, перестановка ответов и метки синтетических кадров.
//! Это проверки имитации, а не декодера: настоящих файлов мок не читает.

// Импортируем помощники тестов и типы контракта.
use super::*;
// Импортируем длительность задержек, которыми задаётся сценарий.
use std::time::Duration;

// Ответ на запрос, поданный позже, приходит раньше — если его задержка короче.
#[test]
fn a_later_request_with_a_shorter_latency_is_answered_first() {
    // Задержка разбора источника длинная, задержка миниатюры короткая.
    let scenario = MockScenario::default()
        // Разбор источника отвечает поздно.
        .with_latency(MediaFeature::SourceAnalysis, Duration::from_millis(500))
        // Миниатюра отвечает быстро.
        .with_latency(MediaFeature::Thumbnails, Duration::from_millis(10));
    // Собираем мок с таким сценарием.
    let mut provider = MockMediaProvider::new(scenario);
    // Подаём разбор источника первым.
    provider.submit(&request(analyze(), 0), clock(0.0));
    // Подаём миниатюру второй: она ответит раньше разбора.
    provider.submit(&request(thumbnail(2, 1.0), 1), clock(0.0));
    // Забираем ответы, чей срок уже наступил.
    let mut events = Vec::new();
    provider.drain(clock(0.02), &mut events);
    // Раньше пришла миниатюра: кадр, а не отчёт об источнике.
    assert!(
        matches!(events.as_slice(), [MediaEvent::FrameReady { .. }]),
        "первым приходит ответ с короткой задержкой"
    );
    // На следующем сроке приходит отчёт о разборе.
    events.clear();
    provider.drain(clock(0.6), &mut events);
    // Поздний ответ — это разбор источника.
    assert!(matches!(
        events.as_slice(),
        [MediaEvent::SourceAnalyzed { .. }]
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
            MediaEvent::FrameReady { frame, .. } => Some(frame),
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
        MediaFeature::PreviewFrames,
        // Причина недоступности.
        Capability::Unsupported(UnavailableReason::EngineMissing),
    );
    // Собираем мок с такими возможностями.
    let provider = MockMediaProvider::with_capabilities(capabilities, MockScenario::default());
    // Недоступный раздел отвечает своей причиной.
    assert_eq!(
        provider.capabilities().of(MediaFeature::PreviewFrames),
        Capability::Unsupported(UnavailableReason::EngineMissing)
    );
    // Остальные разделы остались доступными.
    assert!(
        provider
            .capabilities()
            .of(MediaFeature::SourceAnalysis)
            .is_supported()
    );
}

// Мок честно заявляет, что файлов не читает: его отчёт о файле — выдуманные данные.
// Правило синтетики при этом детерминировано: имя решает вид, разные имена дают разные материалы.
#[test]
fn analysis_report_is_simulated_and_follows_the_file_name() {
    // Собираем мок с обычным сценарием.
    let mut provider = MockMediaProvider::new(MockScenario::default());
    // Подаём разбор видеоролика и звукового файла: вид определяется расширением.
    provider.submit(&request(analyze_named("interview.mp4"), 0), clock(0.0));
    provider.submit(&request(analyze_named("voice.wav"), 1), clock(0.0));
    // Подаём ещё один ролик с другим именем: материал обязан отличаться от первого.
    provider.submit(&request(analyze_named("second-shot.mp4"), 2), clock(0.0));
    // Забираем готовые отчёты.
    let mut events = Vec::new();
    provider.drain(clock(1.0), &mut events);
    // Собираем отчёты из событий.
    let reports: Vec<SourceReport> = events
        // Разбираем события по видам.
        .iter()
        // Нас интересуют только отчёты о файлах.
        .filter_map(|event| match event {
            // Отчёт приходит вместе с путём, который разбирали.
            MediaEvent::SourceAnalyzed { report, .. } => Some(*report),
            // Остальные события отчёта не несут.
            _ => None,
        })
        // Собираем отчёты в список.
        .collect();
    // Все три файла разобраны.
    assert_eq!(reports.len(), 3);
    // Ролик объявлен видео и имеет размер кадра.
    assert_eq!(reports[0].kind(), MediaKind::Video);
    // Видеопоток найден, поэтому у отчёта есть размер кадра.
    assert!(reports[0].has_video() && reports[0].frame_size().is_some());
    // Звуковой файл объявлен звуком и не имеет размера кадра.
    assert_eq!(reports[1].kind(), MediaKind::Audio);
    // Звуковой поток найден, а видеопотока у него нет.
    assert!(reports[1].has_audio() && reports[1].frame_size().is_none());
    // Два разных ролика дают разные материалы: имя влияет на выдуманную длительность.
    assert_ne!(
        reports[0].duration(),
        reports[2].duration(),
        "разные файлы обязаны давать разные отчёты"
    );
    // Выдуманная длительность всё же ненулевая: материал у файла есть.
    assert!(reports[0].duration() > at(0.0));
}

// Форма волны приходит на запрошенный диапазон и с размахом в каждой точке.
#[test]
fn waveform_answer_describes_the_requested_range() {
    // Собираем мок с обычным сценарием.
    let mut provider = MockMediaProvider::new(MockScenario::default());
    // Просим форму волны на диапазон источника.
    provider.submit(
        &request(
            // Запрос несёт разрешённый audio source и диапазон.
            MediaIntent::Waveform {
                // Provider получает идентификатор и путь без доступа к Project.
                source: ResolvedMediaSource::new(media(4)).with_asset_path(
                    MediaPath::new("/media/waveform-4.wav")
                        .expect("waveform test path is non-empty"),
                ),
                // Диапазон источника.
                range: range(1.0, 3.0),
            },
            // Идентификатор запроса.
            0,
        ),
        // Запрос подаётся сразу.
        clock(0.0),
    );
    // Забираем готовый ответ.
    let mut events = Vec::new();
    provider.drain(clock(1.0), &mut events);
    // Форма волны приходит одним ответом на своё время.
    let (returned_media, waveform) = match events.as_slice() {
        // Ответ несёт форму волны и адрес запрошенного source.
        [
            MediaEvent::WaveformReady {
                media, waveform, ..
            },
        ] => (*media, waveform),
        // Другой набор событий означает, что мок ответил не тем, чем просили.
        other => panic!("ожидалась форма волны, а пришло: {other:?}"),
    };
    // Мок вернул адрес из descriptor, а не выдуманный или document-derived идентификатор.
    assert_eq!(returned_media, media(4));
    // Диапазон ответа совпадает с запрошенным.
    assert_eq!(waveform.range(), range(1.0, 3.0));
    // Точки формы волны посчитаны, а не пусты.
    let peaks = waveform.peaks();
    // Размах каждой точки идёт от нижней границы к верхней.
    assert!(!peaks.is_empty());
    // Ни одна точка не вывернута: нижняя граница меньше верхней.
    assert!(peaks.iter().all(|peak| peak.min() < peak.max()));
}

// Транспорт принимает позицию и состояние: подтверждение возвращает их же.
#[test]
fn transport_command_is_confirmed_with_its_position() {
    // Собираем мок с обычным сценарием.
    let mut provider = MockMediaProvider::new(MockScenario::default());
    // Просим транспорт встать на четвёртую секунду и играть.
    provider.submit(
        &request(
            // Запрос называет позицию и состояние.
            MediaIntent::Transport {
                // Позиция на таймлайне проекта.
                at: at(4.0),
                // Состояние воспроизведения.
                state: TransportState::Playing,
                // Первый запрос включает session audio monitoring.
                monitor_audio: true,
            },
            // Идентификатор запроса.
            0,
        ),
        // Запрос подаётся сразу.
        clock(0.0),
    );
    // Просим транспорт остановиться на первой секунде.
    provider.submit(
        &request(
            // Запрос называет другую позицию и состояние.
            MediaIntent::Transport {
                // Позиция на таймлайне проекта.
                at: at(1.0),
                // Воспроизведение остановлено.
                state: TransportState::Paused,
                // Второй запрос выключает session audio monitoring.
                monitor_audio: false,
            },
            // Идентификатор второго запроса.
            1,
        ),
        // Оба запроса подаются сразу.
        clock(0.0),
    );
    // Забираем подтверждения.
    let mut events = Vec::new();
    provider.drain(clock(1.0), &mut events);
    // Подтверждения приходят в порядке подачи и с теми же состояниями.
    assert_eq!(events.len(), 2, "на каждую команду приходит подтверждение");
    // Первое подтверждение — воспроизведение с четвёртой секунды.
    assert!(matches!(
        events[0],
        MediaEvent::TransportReady {
            at: confirmed,
            state: TransportState::Playing,
            monitor_audio: true,
            ..
        } if confirmed == at(4.0)
    ));
    // Второе подтверждение — пауза на первой секунде.
    assert!(matches!(
        events[1],
        MediaEvent::TransportReady {
            at: confirmed,
            state: TransportState::Paused,
            monitor_audio: false,
            ..
        } if confirmed == at(1.0)
    ));
}
