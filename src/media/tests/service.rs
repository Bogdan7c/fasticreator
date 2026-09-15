//! Тесты службы медиасервисов: очередь, её граница и актуальность ответов.
//! Главное правило здесь одно: до интерфейса доходит только свежий ответ на живой запрос.

// Импортируем помощники тестов и типы контракта.
use super::*;

// Недоступный раздел отклоняется сразу и с той причиной, которую назвал исполнитель.
#[test]
fn unsupported_feature_is_refused_with_the_reason_the_provider_named() {
    // Исполнитель объявляет формы волны недоступными.
    let capabilities = MediaCapabilities::all_supported().with(
        // Раздел, который недоступен.
        MediaFeature::Waveform,
        // Причина недоступности приходит от исполнителя.
        Capability::Unsupported(UnavailableReason::NotImplemented),
    );
    // Собираем службу над моком с такими возможностями.
    let mut media_service = MediaService::new(Box::new(MockMediaProvider::with_capabilities(
        capabilities,
        MockScenario::default(),
    )));
    // Просим недоступную форму волны.
    let refused = media_service.submit(
        // Намерение запрашивает форму волны разрешённого audio source.
        MediaIntent::Waveform {
            // Provider получает путь source без доступа к Project.
            source: ResolvedMediaSource::new(media(2)).with_asset_path(
                MediaPath::new("/media/unsupported-waveform.wav")
                    .expect("unsupported waveform test path is non-empty"),
            ),
            // Диапазон источника.
            range: range(0.0, 1.0),
        },
        // Запрос подаётся в начале работы.
        clock(0.0),
    );
    // Отказ приходит с причиной, названной исполнителем, а не с общим «нельзя».
    assert_eq!(
        refused,
        Err(SubmitError::Unsupported(UnavailableReason::NotImplemented))
    );
    // Недоступный раздел не занял место в очереди.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Очередь ограничена: лишний запрос отклоняется, а не копится бесконечно.
#[test]
fn queue_limit_refuses_requests_beyond_its_capacity() {
    // Сценарий держит запросы в работе: их никто не завершит.
    let scenario = MockScenario::default().with_outcome(
        // Раздел, который отвечать не будет.
        MediaFeature::Thumbnails,
        // Запросы остаются в работе до отмены.
        MockOutcome::PendingForever,
    );
    // Собираем службу с таким сценарием.
    let mut media_service = service(scenario);
    // Заполняем очередь до её границы.
    for index in 0..IN_FLIGHT_CAPACITY {
        // Каждая миниатюра — отдельный запрос: миниатюры не вытесняют друг друга.
        let submitted = media_service.submit(
            // Запрос миниатюры на своё время.
            thumbnail(2, index as f64),
            // Все запросы подаются сразу.
            clock(0.0),
        );
        // Место в очереди есть, пока не пройдена её граница.
        assert!(
            submitted.is_ok(),
            "запрос {index} обязан поместиться в очередь"
        );
    }
    // Запрос сверх границы отклоняется с названной границей.
    assert_eq!(
        media_service.submit(thumbnail(2, 99.0), clock(0.0)),
        Err(SubmitError::QueueFull {
            limit: IN_FLIGHT_CAPACITY
        })
    );
    // Очередь осталась на своей границе, а не выросла.
    assert_eq!(media_service.statistics().in_flight(), IN_FLIGHT_CAPACITY);
}

// Новый кадр превью вытесняет прежний: ответ на прежний запрос не применяется.
#[test]
fn the_newest_preview_request_replaces_the_previous_one() {
    // Собираем службу с обычным сценарием: кадры приходят готовыми.
    let mut media_service = service(MockScenario::default());
    // Называем актуальную версию документа.
    media_service.set_document(DocumentStamp::of(1));
    // Первый seek: кадр на первую секунду.
    let first = media_service
        .submit(preview(1.0), clock(0.0))
        .expect("первый запрос кадра помещается в очередь");
    // Второй seek приходит следом: он описывает то, что нужно показать сейчас.
    let second = media_service
        .submit(preview(2.0), clock(0.1))
        .expect("второй запрос кадра помещается в очередь");
    // Идентификаторы запросов разные: отменять прежний можно по нему.
    assert_ne!(first, second);
    // Забираем события после того, как оба ответа были бы готовы.
    let events = pump(&mut media_service, 1.0);
    // Собираем времена кадров, которые дошли до интерфейса.
    let frames: Vec<Time> = events
        // Разбираем события по видам.
        .iter()
        // Нас интересуют только готовые кадры.
        .filter_map(|event| match event {
            // Кадр помнит своё время внутри проекта.
            MediaEvent::FrameReady { at, .. } => Some(*at),
            // Остальные события к времени кадра отношения не имеют.
            _ => None,
        })
        // Собираем времена в список.
        .collect();
    // До интерфейса дошёл только кадр последнего запроса.
    assert_eq!(frames, vec![at(2.0)]);
    // Ответ на вытесненный запрос отброшен, а не показан как свежий.
    assert!(media_service.statistics().discarded_responses() >= 1);
    // Очередь пуста: оба запроса закрыты.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Поздний кадр прежней версии документа не применяется: изображение уже другое.
#[test]
fn frame_of_an_older_document_revision_is_not_applied() {
    // Собираем службу с обычным сценарием.
    let mut media_service = service(MockScenario::default());
    // Называем версию документа на момент запроса.
    media_service.set_document(DocumentStamp::of(7));
    // Заказываем кадр превью.
    let _ = media_service
        .submit(preview(1.0), clock(0.0))
        .expect("запрос кадра помещается в очередь");
    // Документ изменился прежде, чем кадр был готов.
    media_service.set_document(DocumentStamp::of(8));
    // Забираем события: кадр к этому моменту уже готов у исполнителя.
    let events = pump(&mut media_service, 1.0);
    // До интерфейса не дошло ничего: кадр описывает прежний монтаж.
    assert!(events.is_empty(), "устаревший кадр не показывается");
    // Служба назвала причину: версия документа устарела.
    assert_eq!(media_service.statistics().stale_responses(), 1);
    // Запрос снят с очереди: ждать его больше нечего.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Разбор источника не зависит от монтажа: смена документа его не отменяет.
#[test]
fn analysis_of_a_source_survives_a_document_change() {
    // Собираем службу с обычным сценарием.
    let mut media_service = service(MockScenario::default());
    // Называем версию документа на момент запроса.
    media_service.set_document(DocumentStamp::of(7));
    // Заказываем разбор источника.
    let _ = media_service
        .submit(analyze(), clock(0.0))
        .expect("запрос разбора помещается в очередь");
    // Документ изменился: монтаж поменялся, а материал источника — нет.
    media_service.set_document(DocumentStamp::of(8));
    // Забираем события.
    let events = pump(&mut media_service, 1.0);
    // Отчёт об источнике дошёл до интерфейса.
    assert!(
        matches!(events.as_slice(), [MediaEvent::SourceAnalyzed { .. }]),
        "разбор источника не зависит от монтажа"
    );
    // Устаревших ответов нет: расчёт относится к источнику.
    assert_eq!(media_service.statistics().stale_responses(), 0);
}

// Ответ прежнего проекта не доходит до нового: смена проекта отменяет расчёты.
#[test]
fn response_of_the_previous_session_never_reaches_the_new_project() {
    // Собираем службу с обычным сценарием.
    let mut media_service = service(MockScenario::default());
    // Заказываем кадр превью у прежнего проекта.
    let _ = media_service
        .submit(preview(1.0), clock(0.0))
        .expect("запрос кадра помещается в очередь");
    // Проект заменён целиком: очередь начинается с нового поколения.
    media_service.begin_session(clock(0.05));
    // Забираем события: прежний запрос уже готов у исполнителя.
    let events = pump(&mut media_service, 5.0);
    // До нового проекта не дошло ничего.
    assert!(
        events.is_empty(),
        "событие прежнего проекта не меняет новый"
    );
    // Служба назвала причину: расчёт относится к прежней сессии.
    assert_eq!(media_service.statistics().stale_responses(), 1);
    // Очередь пуста.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Отмена подтверждается исполнителем, а не мгновенно по нажатию.
#[test]
fn cancellation_is_confirmed_by_the_provider_not_by_the_button() {
    // Собираем службу с обычным сценарием.
    let mut media_service = service(MockScenario::default());
    // Заказываем кадр превью.
    let request = media_service
        .submit(preview(1.0), clock(0.0))
        .expect("запрос кадра помещается в очередь");
    // Просим отменить запрос.
    media_service
        .cancel(request, clock(0.01))
        .expect("отменять можно запрос из очереди");
    // Сразу после просьбы подтверждения ещё нет: нажатие не равно успеху.
    assert!(pump(&mut media_service, 0.01).is_empty());
    // Подтверждение приходит от исполнителя следующим кадром.
    let events = pump(&mut media_service, 0.2);
    // Причина отмены — просьба пользователя.
    assert!(matches!(
        events.as_slice(),
        [MediaEvent::Cancelled {
            reason: CancelReason::RequestedByUser,
            ..
        }]
    ));
    // Отменённый запрос закрыт и больше не ждёт ответа.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Отменять можно только запрос из очереди: остальное — честный отказ.
#[test]
fn cancelling_an_unknown_request_is_refused() {
    // Собираем службу без единого запроса.
    let mut media_service = service(MockScenario::default());
    // Просим отменить запрос, которого в очереди нет.
    assert_eq!(
        media_service.cancel(RequestId::of(7), clock(0.0)),
        Err(CancelError::UnknownRequest)
    );
}

// Отказ исполнителя доходит до интерфейса вместе с причиной.
#[test]
fn failure_names_the_reason_the_provider_reported() {
    // Исполнитель объявляет, что разбор источника не удастся: материала нет.
    let scenario = MockScenario::default().with_outcome(
        // Раздел, который отвечает отказом.
        MediaFeature::SourceAnalysis,
        // Причина отказа объявлена сценарием.
        MockOutcome::Failed(MediaFailure::SourceMissing),
    );
    // Собираем службу с таким сценарием.
    let mut media_service = service(scenario);
    // Заказываем разбор источника.
    let _ = media_service
        .submit(analyze(), clock(0.0))
        .expect("запрос разбора помещается в очередь");
    // Забираем события.
    let events = pump(&mut media_service, 1.0);
    // Отказ дошёл до интерфейса с той же причиной.
    assert!(matches!(
        events.as_slice(),
        [MediaEvent::Failed {
            error: MediaFailure::SourceMissing,
            ..
        }]
    ));
}

// Длительная задача отдаёт ход работы и завершается ровно один раз.
#[test]
fn long_task_reports_progress_and_finishes_once() {
    // Собираем службу с обычным сценарием.
    let mut media_service = service(MockScenario::default());
    // Запускаем длительную задачу объёмом сто единиц работы.
    let _ = media_service
        .submit(
            // Задача объявляет свой объём.
            MediaIntent::LongTask {
                // Объём работы.
                work: TaskWork::of_units(100),
            },
            // Задача запускается сразу.
            clock(0.0),
        )
        .expect("задача помещается в очередь");
    // Забираем события после того, как задача обязана закончиться.
    let events = pump(&mut media_service, 10.0);
    // Собираем ход работы: сколько сделано из всего объёма.
    let progress: Vec<(u32, u32)> = events
        // Разбираем события по видам.
        .iter()
        // Нас интересует только прогресс.
        .filter_map(|event| match event {
            // Прогресс называет сделанное и объявленное.
            MediaEvent::Progress { done, total, .. } => Some((*done, *total)),
            // Остальные события к ходу работы отношения не имеют.
            _ => None,
        })
        // Собираем ход работы в список.
        .collect();
    // Работа идёт по шагам и доходит до объявленного объёма.
    assert_eq!(progress, vec![(25, 100), (50, 100), (75, 100), (100, 100)]);
    // Завершение приходит ровно один раз.
    let finishes = events
        // Считаем только завершения задачи.
        .iter()
        .filter(|event| matches!(event, MediaEvent::TaskFinished { .. }))
        .count();
    // Задача закрывается одним событием.
    assert_eq!(finishes, 1);
    // Задача закрыта и очередь пуста.
    assert_eq!(media_service.statistics().in_flight(), 0);
}

// Запрос без ответа остаётся в очереди, пока его не отменят.
#[test]
fn a_request_without_an_answer_waits_until_it_is_cancelled() {
    // Исполнитель объявляет, что кадры превью отвечать не будет.
    let scenario = MockScenario::default().with_outcome(
        // Раздел, который отвечать не будет.
        MediaFeature::PreviewFrames,
        // Запрос остаётся в работе до отмены.
        MockOutcome::PendingForever,
    );
    // Собираем службу с таким сценарием.
    let mut media_service = service(scenario);
    // Заказываем кадр превью.
    let request = media_service
        .submit(preview(1.0), clock(0.0))
        .expect("запрос кадра помещается в очередь");
    // Проходит много времени, но ответа нет.
    assert!(pump(&mut media_service, 100.0).is_empty());
    // Запрос честно остаётся в очереди, а не пропадает молча.
    assert_eq!(media_service.statistics().in_flight(), 1);
    // Отменяем запрос, который так и не ответил.
    media_service
        .cancel(request, clock(100.0))
        .expect("отменять можно запрос из очереди");
    // Подтверждение приходит от исполнителя.
    assert!(matches!(
        pump(&mut media_service, 101.0).as_slice(),
        [MediaEvent::Cancelled { .. }]
    ));
}
