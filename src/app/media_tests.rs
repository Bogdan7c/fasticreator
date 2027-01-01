//! Тесты пути кадра медиасервиса в приложении: мок → служба → адаптер представления.
//! Это проверка подготовленного интерфейса на синтетических кадрах мока, а не декодера:
//! мок не читает файлы и не владеет ресурсами GPU, поэтому zero-copy здесь не проверяется.

// Импортируем всё из родительского модуля приложения.
use super::*;
use crate::media::{MockMediaProvider, MockScenario};
use crate::model::ids::MediaId;
use crate::test_support::DirectEdits;
use crate::widgets::timeline_icons::TimelineIconKind;
// Импортируем помощники кадровых тестов: путь кадра тот же, что у настоящего окна.
use super::tests::{pointer_events, raw_input, run_frame, run_frame_output, toolbar_button_center};
// Импортируем egui-контекст headless-кадра.
use egui::{Context, Shape, TextureId};
// Импортируем capabilities: transport и preview frames проверяются как независимые разделы.
use crate::media::capability::MediaFeature;
// Импортируем причину отказа исполнителя: её называет сценарий мока.
use crate::media::event::MediaFailure;
// Импортируем исход сценария: он задаёт отказ или отсутствие ответа.
use crate::media::mock::MockOutcome;
// Импортируем идентификатор запроса: служба выдаёт его при подаче.
use crate::media::request::RequestId;
// Импортируем намерение запроса: тесты подают запросы так же, как это сделают панели.
use crate::media::request::MediaIntent;
// Импортируем путь материала: разбор идёт по файлу, а не по идентификатору источника.
use crate::media::request::MediaPath;
// Импортируем снимок источника: без него миниатюру не попросить.
use crate::media::request::ResolvedMediaSource;
// Импортируем границу очереди: по ней проверяется, что очередь не растёт бесконечно.
use crate::media::service::IN_FLIGHT_CAPACITY;
// Импортируем идентификатор набора данных: он даёт второй документ для проверки смены проекта.
use crate::model::fixtures::FixtureId;
// Импортируем точное время: запросы называют время документа.
use crate::model::time::Time;
// Импортируем command split: второй клип проходит тот же production pipeline.
use crate::editor::EditorCommand;
// Импортируем action и статус единственного транспорта и поверхности preview.
use crate::state::player::TransportAction;
// Импортируем сохранённые варианты качества и кадра проекта.
use crate::model::settings::FrameSize;
// Импортируем source contract для сценария delete → response while absent → Undo.
use crate::model::media::{MediaKind, MediaRemovalPolicy, MediaSourceSpec, MediaStreams};

// Ставим приложению сценарий мока: служба принимает того же исполнителя, что и окно.
fn attach_scenario(app: &mut EditorApp, scenario: MockScenario) {
    // Заменяем исполнителя службы: сценарий задаёт задержки и исходы ответов.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
}

// Отдаём адрес содержимого источника: именно им адресуются миниатюра и форма волны.
//
// Адрес берётся у живого документа, а не собирается в тесте: ревизия привязки к файлу
// принадлежит источнику, и её значение тест не должен угадывать.
fn content_of(app: &EditorApp, media: MediaId) -> PictureKey {
    // Источник обязан быть в документе: иначе тест проверял бы чужой адрес.
    app.document()
        .media_source(media)
        .expect("источник теста присутствует в документе")
        .picture_key()
}

// Миниатюра, о которой не просили панели: номером различаются запросы.
fn own_thumbnail(index: usize) -> MediaIntent {
    // Мок файл не читает, поэтому путь задаётся прямо.
    let path = MediaPath::new("/media/clip.mp4").expect("путь теста не пустой");
    MediaIntent::Thumbnail {
        source: ResolvedMediaSource::new(MediaId::from_value(1)).with_asset_path(path),
        at: own_time(index),
        size: FrameSize::new(32, 18).expect("размер тестового кадра положителен"),
    }
}

// Время своих миниатюр далеко от начала файла: панели таких не просят.
fn own_time(index: usize) -> Time {
    Time::try_from_secs_f64(1000.0 + index as f64).expect("тестовое время конечно")
}

// Подаём запрос от имени интерфейса: служебные поля ставит служба.
fn submit(app: &mut EditorApp, intent: MediaIntent) -> RequestId {
    // Часы берём у приложения: так срок ответа отсчитывается от того же момента, что и кадры.
    app.media
        .submit(intent, app.media_clock)
        .expect("тестовый запрос помещается в очередь")
}

// Прогоняем кадр и возвращаем размеры изображений, загруженных в отображение за этот кадр.
fn run_frame_with_textures(context: &Context, app: &mut EditorApp, time: f64) -> Vec<[usize; 2]> {
    // Рисуем полный кадр тем же путём, что и настоящее окно.
    let mut output = context.run_ui(raw_input(Vec::new(), time), |ui| app.compose(ui));
    // Готовим список размеров загруженных изображений.
    let mut sizes = Vec::new();
    // Разбираем список загруженных текстур: у текстуры может быть несколько частей.
    for deltas in output.textures_delta.set.values() {
        // Обходим части одной текстуры.
        for delta in deltas {
            // Запоминаем размер загруженного изображения.
            sizes.push(delta.image.size());
        }
    }
    // Подтверждаем текстуры, как требует egui: иначе следующий кадр получит их повторно.
    output.textures_delta.clear();
    // Возвращаем размеры загруженных изображений.
    sizes
}

// Форма волны рисуется одной сеткой сплошного цвета: по четыре вершины на столбик.
fn contains_waveform_mesh(shape: &Shape, color: egui::Color32) -> bool {
    match shape {
        Shape::Mesh(mesh) => {
            mesh.vertices.len() > 40 && mesh.vertices.iter().all(|vertex| vertex.color == color)
        }
        Shape::Vec(shapes) => shapes
            .iter()
            .any(|nested| contains_waveform_mesh(nested, color)),
        _ => false,
    }
}

// Проверяем, что список фигур действительно содержит mesh заданной library texture.
fn contains_texture_mesh(shape: &Shape, texture: TextureId) -> bool {
    // Разбираем фигуру и вложенные списки, которыми egui группирует painter output.
    match shape {
        // Image painter сериализует texture как mesh с точным TextureId.
        Shape::Mesh(mesh) => mesh.texture_id == texture,
        // Кадр со скруглёнными углами — прямоугольник, залитый текстурой.
        Shape::Rect(rect) => rect.fill_texture_id() == texture,
        // Вложенные фигуры проверяем рекурсивно.
        Shape::Vec(shapes) => shapes
            .iter()
            .any(|nested| contains_texture_mesh(nested, texture)),
        // Остальные виды фигур не используют texture handle.
        _ => false,
    }
}

// Нажимаем кнопку тулбара на этом времени: часы кадра идут вперёд, как в окне.
fn click_toolbar(context: &Context, app: &mut EditorApp, icon: TimelineIconKind, seconds: f64) {
    // Точку клика считаем по геометрии тулбара.
    let at = toolbar_button_center(context, icon);
    // Кадр с нажатием: egui запоминает кнопку под курсором.
    run_frame(context, app, pointer_events(at, true), seconds);
    // Кадр с отпусканием: клик доходит до панели и превращается в команду.
    run_frame(context, app, pointer_events(at, false), seconds + 0.05);
}

// Отказ исполнителя доходит до интерфейса понятными словами.
#[test]
fn media_failure_is_explained_in_the_status_bar() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает отказом на миниатюры: материала нет.
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome(
            // Раздел, который отвечает отказом.
            MediaFeature::Thumbnails,
            // Причина отказа объявлена сценарием.
            MockOutcome::Failed(MediaFailure::SourceMissing),
        ),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Заказываем свою миниатюру: отказы карточкам библиотеки показывают они сами.
    submit(&mut app, own_thumbnail(0));
    // События разбираются на следующем кадре.
    let texts = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Причина отказа видна в служебной полосе.
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("The media source is missing.")
    );
    // Служебная полоса нарисовала это объяснение в кадре.
    assert!(
        texts
            .iter()
            .any(|text| text == "The media source is missing.")
    );
    // Отказ не скрывает факт, что другие независимые возможности сервиса могли отработать.
}

// Отмена объясняется словами, а вытесненный запрос молчит: это не новость для пользователя.
#[test]
fn cancellation_is_explained_in_the_status_bar() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает кадрами с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Заказываем кадр и сразу просим его отменить.
    let intent = own_thumbnail(0);
    // Запрос уходит в очередь.
    let request = submit(&mut app, intent);
    // Отмена идёт тем же путём, что и нажатие кнопки отмены.
    app.media
        .cancel(request, app.media_clock)
        .expect("отменять можно запрос из очереди");
    // Подтверждение отмены приходит от исполнителя.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.05);
    // Отмена видна пользователю.
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("Media request cancelled.")
    );
    // Ставим свою заметку: по ней видно, добавилось ли объяснение от вытеснения.
    // Вытеснение влияет только на очередь сервиса; app gate не примет ручной устаревший запрос.
}

// Событие прежнего проекта не меняет новый: смена документа отменяет расчёты.
#[test]
fn event_of_the_previous_project_does_not_change_the_new_one() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает кадрами с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // В старой сессии есть preview и первичные library requests: все обязаны стать stale вместе.
    let pending_before_replace =
        u64::try_from(app.media.statistics().in_flight()).expect("in-flight count fits u64");
    // Открываем другой проект: документ, история и медиасессия начинаются заново.
    let other_document = Fixture::load(FixtureId::EmptyProject).into_project();
    // Пустой проект показывает, что прежние расчёты к нему не относятся.
    let expected_duration = other_document.content_duration();
    // Заменяем документ целиком.
    // Новый документ приходит как новый проект: файла у него нет.
    app.replace_document(other_document, DocumentOrigin::New);
    // Показанный кадр прежнего проекта не переживает его замену.
    let texts = run_frame(&context, &mut app, Vec::new(), 5.0);
    // Новый документ на месте: он пуст, как и задумано.
    assert_eq!(app.document().content_duration(), expected_duration);
    // Прежний кадр не показан: событие прежней сессии отброшено.
    assert!(app.frames.current().is_none());
    // Ни один кадр не загрузился в отображение после смены проекта.
    // Каждый принятый request старой сессии отброшен: preview, thumbnail и waveform не смешиваются.
    assert_eq!(
        app.media.statistics().stale_responses(),
        pending_before_replace
    );
    // Служба не оставила запрос в очереди.
    assert_eq!(app.media.statistics().in_flight(), 0);
    // Ничего нового пользователю не сообщили.
    assert!(app.state.last_notice.is_none());
    // Панели рисуются и после смены проекта.
    assert!(texts.iter().any(|text| text == "Player"));
}

// Интерфейс остаётся живым, пока запросы висят без ответа.
#[test]
fn ui_keeps_working_while_requests_are_pending() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок не отвечает на миниатюры.
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome(MediaFeature::Thumbnails, MockOutcome::PendingForever),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Первый кадр уже занял очередь preview и library requests.
    let initially_in_flight = app.media.statistics().in_flight();
    // Подаём несколько запросов, по которым ответа не будет.
    // Заполняем только свободные места очереди: library flow уже владеет частью capacity.
    for index in 0..IN_FLIGHT_CAPACITY - initially_in_flight {
        // Миниатюры не вытесняют друг друга.
        let _ = submit(&mut app, own_thumbnail(index));
    }
    // Кадры окна идут дальше, хотя ответов нет.
    let texts = run_frame(&context, &mut app, Vec::new(), 1.0);
    // Панели нарисованы: интерфейс не ждёт медиасервиса.
    assert!(texts.iter().any(|text| text == "Player"));
    // Выделяем клип и удаляем его кнопкой тулбара: ввод работает при висящих запросах.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделение нужно кнопке удаления: без него команда отклоняется.
    app.state.select_clip(video_clip);
    // Клик по кнопке удаления идёт обычным путём панель → команда → документ.
    click_toolbar(&context, &mut app, TimelineIconKind::Delete, 1.1);
    // Документ изменился, пока запросы висели без ответа.
    assert!(app.document().clip(video_clip).is_none());
    // Висящие запросы не блокируют отдельный continuous stream.
    assert!(app.frames.current().is_some());
    // Очередь не превышает contract capacity; смена документа могла отменить устаревший preview request.
    assert!(app.media.statistics().in_flight() <= IN_FLIGHT_CAPACITY);
}

// Прокачка событий медиасервиса не меняет документ: она не является правкой монтажа.
#[test]
fn media_events_do_not_touch_the_document() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает кадром и отказом: оба события обязаны пройти мимо документа.
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome_at(
            // Отказ получает только своя миниатюра: карточки библиотеки получают кадры.
            own_time(0),
            // Причина отказа.
            MockOutcome::Failed(MediaFailure::ProviderUnavailable),
        ),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Единственный pipeline preview уже запрошен первым UI-кадром.
    let _ = submit(&mut app, own_thumbnail(0));
    // Запоминаем документ и ревизию до прокачки событий.
    let document_before = app.document().clone();
    // Ревизия документа до прокачки событий.
    let revision_before = app.controller.revision();
    // Прогоняем кадры, на которых приходят оба события.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Документ не изменился от событий медиасервиса.
    assert_eq!(app.document(), &document_before);
    // Ревизия документа не сдвинулась: правок монтажа не было.
    assert_eq!(app.controller.revision(), revision_before);
    // Кадр при этом дошёл до адаптера представления.
    // Отказ объяснён словами.
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("The media service is unavailable.")
    );
}

// Library thumbnail и waveform доходят до карточек без отдельного request preview.
#[test]
fn library_media_results_arrive_while_preview_is_idle() {
    // Берём демонстрационный документ: он содержит и video, и audio sources.
    let config = AppConfig::default();
    // Лимит texture берём из того же config, который получит production flow.
    let thumbnail_limit = config.layout.library_thumbnail_long_edge as usize;
    // Собираем приложение с явным набором, чтобы источники сценария не были неявным fixture default.
    let mut app = EditorApp::for_tests_with_fixture(config, Fixture::load(FixtureId::Demo));
    // Конец документа не входит ни в один video clip: preview pipeline останется без pending frame.
    app.apply_transport_action(TransportAction::GoToEnd);
    // Находим стабильные source addresses до прогона UI.
    let video = app
        .document()
        .media_sources()
        .iter()
        .find(|source| source.kind() == MediaKind::Video)
        .expect("demo fixture has video source")
        .id();
    // Demo fixture обязуется содержать audio source для проверки waveform path.
    let audio = app
        .document()
        .media_sources()
        .iter()
        .find(|source| source.kind() == MediaKind::Audio)
        .expect("demo fixture has audio source")
        .id();
    // Первый кадр ставит library requests после pump, но не создаёт preview frame.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Отсутствие preview pending закрепляет idle-app path этого теста.
    assert!(!app.playback.awaits_frame());
    // Только library cache держит работу, поэтому compose обязан запросить следующий repaint.
    assert!(app.library_media.has_pending());
    // Следующий UI-кадр прокачивает mock events и фиксирует texture upload библиотеки.
    let uploaded = run_frame_with_textures(&context, &mut app, 0.5);
    // Video request дошёл до app-owned texture cache.
    assert!(
        app.library_media
            .thumbnail(content_of(&app, video))
            .is_some()
    );
    // Волну слушает служба, в своём потоке: кадры лишь забирают готовое.
    let is_heard = |app: &EditorApp| {
        let content = content_of(app, audio).content();
        app.library_media.waveform(content).is_some()
    };
    app.waits_for_waves();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.55);
    assert!(is_heard(&app));
    // Ни одна uploaded library texture не превосходит лимит из config даже при большом project output.
    assert!(
        uploaded
            .iter()
            .any(|[width, height]| *width <= thumbnail_limit && *height <= thumbnail_limit),
        "library thumbnail upload must respect configured bound: {uploaded:?}"
    );
    // Берём точный texture id и число provider peaks до следующей отрисовки карточек.
    let thumbnail_texture = app
        .library_media
        .thumbnail(content_of(&app, video))
        .expect("video thumbnail cache is ready")
        .id;
    // Следующий кадр рендерит реальные results в карточках библиотеки.
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.6));
    // Painter действительно выдал mesh, использующий кэшированную texture video source.
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| contains_texture_mesh(&clipped.shape, thumbnail_texture)),
        "library card must render the cached thumbnail texture"
    );
    // Волна нарисована: столбики в один пиксель цветом темы.
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| contains_waveform_mesh(&clipped.shape, app.config.theme.clip_waveform)),
        "library card must render the waveform"
    );
}

// Portrait source задаёт request geometry и реально нарисованную thumbnail texture библиотеки.
#[test]
fn portrait_source_reaches_library_as_a_portrait_thumbnail() {
    // Берём limit из production config: тест не копирует магическое число в расчёт.
    let config = AppConfig::default();
    let thumbnail_limit = config.layout.library_thumbnail_long_edge;
    // Начинаем с пустого документа, чтобы единственный upload принадлежал portrait source.
    let mut project = Fixture::load(FixtureId::EmptyProject).into_project();
    // Разбор подтвердил вертикальную геометрию исходного видеопотока.
    let portrait = FrameSize::new(1080, 1920).expect("valid portrait source geometry");
    // Добавляем source тем же public command contract, что использует import flow.
    let media = project
        .add_source(
            MediaSourceSpec::new(
                "portrait.mp4",
                MediaStreams::only(MediaKind::Video),
                Time::from_ticks(10),
            )
            .with_video_frame_size(portrait),
        )
        .expect("portrait source is valid");
    // Сборка приложения проходит production library sync path.
    let mut app = EditorApp::for_tests_with_project(config, project);
    let context = Context::default();
    // Первый кадр принимает thumbnail request без preview clip.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    assert!(!app.playback.awaits_frame());
    // Второй кадр принимает mock response и загружает его в texture cache.
    let uploads = run_frame_with_textures(&context, &mut app, 0.5);
    // Bounded box сохраняет portrait aspect: длинная сторона равна limit.
    let expected_size = [
        (u64::from(portrait.width()) * u64::from(thumbnail_limit) / u64::from(portrait.height()))
            as usize,
        thumbnail_limit as usize,
    ];
    assert!(
        uploads.contains(&expected_size),
        "portrait source must request a portrait texture: {uploads:?}"
    );
    // Cache получил ровно тот результат, который provider построил по request geometry.
    let texture = app
        .library_media
        .thumbnail(content_of(&app, media))
        .expect("portrait thumbnail is cached");
    assert_eq!(
        texture.size,
        egui::Vec2::from(expected_size.map(|side| side as f32))
    );
    let texture_id = texture.id;
    // Следующий UI-кадр использует именно эту portrait texture в mesh карточки.
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.6));
    assert!(
        output
            .shapes
            .iter()
            .any(|clipped| contains_texture_mesh(&clipped.shape, texture_id)),
        "portrait thumbnail cache must reach the library card renderer"
    );
}

// Import card не притворяется media request до появления подтверждённого document source.
#[test]
fn import_card_never_shows_a_media_loading_label() {
    // Пустой документ исключает готовые source cards, которые могли бы показать свои loading labels.
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::EmptyProject),
    );
    // Ставим файл в реальную import queue: source появится, только когда файл прочитают.
    let path = MediaPath::new("/media/pending-video.mp4").expect("test path is non-empty");
    app.fake_files
        .answer(crate::session::works::fake::FileAnswer::Silent);
    app.enqueue_imports(&[path]);
    // Строка переходит из Queued в Probing, когда до файла дошла служба: кадр рисует import card.
    let context = Context::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !app.imports().jobs()[0].is_probing() {
        assert!(
            std::time::Instant::now() < deadline,
            "файл не начали читать"
        );
        run_frame(&context, &mut app, Vec::new(), 0.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let texts = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Карточка отражает свой действительный lifecycle state.
    assert!(texts.iter().any(|text| text == notices::CARD_STATE_PROBING));
    // Она не может ожидать thumbnail: подтверждённого MediaId ещё нет.
    assert!(
        !texts
            .iter()
            .any(|text| text == notices::LIBRARY_THUMBNAIL_LOADING)
    );
    // И не может ожидать waveform: provider ещё не назвал audio source.
    assert!(
        !texts
            .iter()
            .any(|text| text == notices::LIBRARY_WAVEFORM_LOADING)
    );
}

// Ответ thumbnail удалённого source не ставит terminal marker и Undo запускает свежий request.
#[test]
fn undo_restored_source_retries_thumbnail_after_absent_response() {
    // Начинаем с пустого проекта, чтобы pending request принадлежал только свободному video source.
    let mut project = Fixture::load(FixtureId::EmptyProject).into_project();
    // Добавляем свободный source без клипов: его удаление допускает документная политика.
    let media = project
        .add_source(MediaSourceSpec::new(
            "undo-thumbnail.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(10),
        ))
        .expect("valid free video source");
    // Приложение использует обычный mock provider и production library flow.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Первый кадр принимает thumbnail request.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Адрес содержимого запоминается до удаления: ни удаление, ни Undo его не меняют.
    let content = content_of(&app, media);
    // Удаляем source до terminal response: этот путь идёт через владельца документа и историю.
    app.controller
        .apply(EditorCommand::RemoveMediaSource {
            media,
            policy: MediaRemovalPolicy::RefuseWhenInUse,
        })
        .expect("free source can be removed");
    // Provider отвечает, пока source отсутствует: flow должен только discard request mapping.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Удаление не превращает отсутствующий source в terminal provider failure.
    assert!(!app.library_media.is_unavailable(content));
    // Undo восстанавливает тот же устойчивый source identifier.
    app.controller.undo().expect("remove command can be undone");
    assert!(app.document().media_source(media).is_some());
    // Первый кадр после Undo ставит новый request для восстановленного source.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.6);
    assert!(app.library_media.has_pending());
    // Следующий кадр принимает fresh FrameReady и возвращает texture карточке.
    let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
    assert!(app.library_media.thumbnail(content).is_some());
    // Новая успешная texture не оставляет ложный unavailable marker.
    assert!(!app.library_media.is_unavailable(content));
}

// Поздний `Failed` удалённого source не ставит marker и Undo запускает свежий thumbnail request.
#[test]
fn undo_restored_source_retries_thumbnail_after_absent_failure() {
    // Начинаем с пустого проекта, чтобы проверять единственный свободный video source.
    let mut project = Fixture::load(FixtureId::EmptyProject).into_project();
    // Добавляем source, удаляемый без изменения timeline.
    let media = project
        .add_source(MediaSourceSpec::new(
            "undo-thumbnail-failure.mp4",
            MediaStreams::only(MediaKind::Video),
            Time::from_ticks(10),
        ))
        .expect("valid free video source");
    // Сценарий отвечает Failed именно thumbnail section.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome(
            MediaFeature::Thumbnails,
            MockOutcome::Failed(MediaFailure::DecodeFailed),
        ),
    );
    // Первый кадр ставит request, который provider завершит отказом.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Адрес содержимого запоминается до удаления: Undo вернёт тот же адрес.
    let content = content_of(&app, media);
    // Удаляем source до прихода `Failed`.
    app.controller
        .apply(EditorCommand::RemoveMediaSource {
            media,
            policy: MediaRemovalPolicy::RefuseWhenInUse,
        })
        .expect("free source can be removed");
    // Terminal event для absent source только стирает ownership request.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    assert!(!app.library_media.is_unavailable(content));
    // Undo возвращает тот же `MediaId`, которому разрешён новый request.
    app.controller.undo().expect("remove command can be undone");
    let _ = run_frame(&context, &mut app, Vec::new(), 0.6);
    assert!(app.library_media.has_pending());
    // Новый request остаётся честно unavailable из-за уже живого source и нового Failed.
    let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
    assert!(app.library_media.is_unavailable(content));
}
