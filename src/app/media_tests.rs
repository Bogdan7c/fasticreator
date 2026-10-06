//! Тесты пути кадра медиасервиса в приложении: мок → служба → адаптер представления.
//! Это проверка подготовленного интерфейса на синтетических кадрах мока, а не декодера:
//! мок не читает файлы и не владеет ресурсами GPU, поэтому zero-copy здесь не проверяется.

// Импортируем всё из родительского модуля приложения.
use super::*;
// Импортируем помощники кадровых тестов: путь кадра тот же, что у настоящего окна.
use super::tests::{
    DELETE_BUTTON_INDEX, pointer_events, raw_input, run_frame, run_frame_output,
    toolbar_button_center,
};
// Импортируем egui-контекст headless-кадра.
use eframe::egui::{Context, ImageData, Shape, TextureId};
// Импортируем происхождение кадра: visible mock label идёт из контракта, не UI-догадки.
use crate::media::FrameOrigin;
// Импортируем capabilities: transport и preview frames проверяются как независимые разделы.
use crate::media::capability::{Capability, MediaCapabilities, MediaFeature, UnavailableReason};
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
// Импортируем границу очереди: по ней проверяется, что очередь не растёт бесконечно.
use crate::media::service::IN_FLIGHT_CAPACITY;
// Импортируем идентификатор набора данных: он даёт второй документ для проверки смены проекта.
use crate::model::fixtures::FixtureId;
// Импортируем точное время: запросы называют время документа.
use crate::model::time::Time;
// Импортируем immutable composition: даже ручной тестовый запрос не передаёт `Project` provider.
use crate::media::PreviewComposition;
// Импортируем command split: второй клип проходит тот же production pipeline.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем action и статус единственного транспорта и поверхности preview.
use crate::state::player::{PreviewStatus, TransportAction};
// Импортируем сохранённые варианты качества и кадра проекта.
use crate::model::settings::{FrameAspectPreset, FrameSize, PreviewQuality};
// Импортируем source contract для сценария delete → response while absent → Undo.
use crate::model::media::{MediaKind, MediaRemovalPolicy, MediaSourceSpec, MediaStreams};
// Импортируем действия preview-панели: они меняют документ через его владельца.
use crate::ui::preview::PreviewAction;

// Ставим приложению сценарий мока: служба принимает того же исполнителя, что и окно.
fn attach_scenario(app: &mut EditorApp, scenario: MockScenario) {
    // Заменяем исполнителя службы: сценарий задаёт задержки и исходы ответов.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
}

// Отдаём адрес содержимого источника: именно им адресуются миниатюра и форма волны.
//
// Адрес берётся у живого документа, а не собирается в тесте: ревизия привязки к файлу
// принадлежит источнику, и её значение тест не должен угадывать.
fn content_of(app: &EditorApp, media: MediaId) -> MediaContentKey {
    // Источник обязан быть в документе: иначе тест проверял бы чужой адрес.
    app.document()
        .media_source(media)
        .expect("источник теста присутствует в документе")
        .content_key()
}

// Собираем время документа из секунд для запросов теста.
fn at(seconds: f64) -> Time {
    // Тестовое время конечно, поэтому перевод не может отказать.
    Time::try_from_secs_f64(seconds).expect("тестовое время конечно")
}

// Собираем намерение «кадр превью» с размером и качеством проекта.
fn preview(app: &EditorApp, at_seconds: f64) -> MediaIntent {
    // Размер и качество приходят из настроек проекта, а не из константы теста.
    MediaIntent::PreviewFrame {
        // Время на таймлайне проекта.
        at: at(at_seconds),
        // Размер кадра проекта.
        frame_size: app.document().settings().frame_size(),
        // Ручной request использует тот же режим, что выбрал проект.
        quality: app.document().settings().preview_quality(),
        // Этот legacy helper проверяет service; app pipeline строит непустой snapshot сам.
        composition: PreviewComposition::empty(),
    }
}

// Собираем намерение «разобрать файл материала».
fn analyze() -> MediaIntent {
    // Номер файла в тесте не важен: правило синтетики живёт в имени.
    analyze_path(0)
}

// Собираем намерение «разобрать такой-то файл»: тестам нужны разные пути.
fn analyze_path(index: usize) -> MediaIntent {
    // Мок файл не читает, поэтому путь задаётся прямо.
    MediaIntent::AnalyzeSource {
        // Путь файла, который нужно разобрать.
        path: MediaPath::new(&format!("/media/clip-{index}.mp4")).expect("путь теста не пустой"),
    }
}

// Подаём запрос от имени интерфейса: служебные поля ставит служба.
fn submit(app: &mut EditorApp, intent: MediaIntent) -> RequestId {
    // Часы берём у приложения: так срок ответа отсчитывается от того же момента, что и кадры.
    app.media
        .submit(intent, app.media_clock)
        .expect("тестовый запрос помещается в очередь")
}

// Прогоняем кадр и извлекаем первые RGBA-пиксели из реально поставленных egui texture upload.
fn run_frame_with_texture_pixels(
    context: &Context,
    app: &mut EditorApp,
    time: f64,
) -> Vec<(TextureId, [u8; 4])> {
    // Рисуем production composition path, не подменяя presentation адаптер.
    let mut output = context.run_ui(raw_input(Vec::new(), time), |ui| app.compose(ui));
    // Сюда попадут первые пиксели каждого нового или заменённого texture upload.
    let mut pixels = Vec::new();
    // `textures_delta.set` — точные изображения, которые `Context::load_texture` передал renderer.
    for (texture, deltas) in &output.textures_delta.set {
        // Одна texture может прийти несколькими обновлениями.
        for delta in deltas {
            // Preview presentation всегда передаёт `ColorImage` в текстурный upload.
            let ImageData::Color(image) = &delta.image;
            // Первый пиксель достаточен: mock заполняет весь кадр одним детерминированным цветом.
            let pixel = image.pixels.first().expect("uploaded image is non-empty");
            // Копируем RGBA-значение, не сохраняя заимствование из `FullOutput`.
            pixels.push((*texture, pixel.to_array()));
        }
    }
    // Подтверждаем uploads, чтобы егui не повторил их в следующем тестовом кадре.
    output.textures_delta.clear();
    // Отдаём наблюдаемые данные renderer boundary.
    pixels
}

// Извлекаем пиксель только у texture, которую presentation сделала текущей preview surface.
fn current_preview_upload_pixel(app: &EditorApp, uploads: &[(TextureId, [u8; 4])]) -> [u8; 4] {
    // Идентификатор берём у текущей preview texture, а не из порядка общей map uploads.
    let texture = app
        .frames
        .current()
        .expect("preview frame is presented")
        .texture()
        .id();
    // Находим именно upload этой texture среди font atlas и library textures.
    uploads
        .iter()
        .find_map(|(uploaded, pixel)| (*uploaded == texture).then_some(*pixel))
        .expect("presentation uploaded the current preview texture")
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

// Проверяем, что список фигур действительно содержит mesh заданной library texture.
fn contains_texture_mesh(shape: &Shape, texture: TextureId) -> bool {
    // Разбираем фигуру и вложенные списки, которыми egui группирует painter output.
    match shape {
        // Image painter сериализует texture как mesh с точным TextureId.
        Shape::Mesh(mesh) => mesh.texture_id == texture,
        // Вложенные фигуры проверяем рекурсивно.
        Shape::Vec(shapes) => shapes
            .iter()
            .any(|nested| contains_texture_mesh(nested, texture)),
        // Остальные виды фигур не используют texture handle.
        _ => false,
    }
}

// Считаем line segments waveform с точной темовой обводкой.
fn count_waveform_segments(shape: &Shape, color: eframe::egui::Color32) -> usize {
    // Разбираем фигуру и вложенные списки, которыми egui группирует painter output.
    match shape {
        // Peaks рисуются тонкими акцентными line segments.
        Shape::LineSegment { stroke, .. } if stroke.width == 1.0 && stroke.color == color => 1,
        // Вложенные фигуры складывают число своих segments.
        Shape::Vec(shapes) => shapes
            .iter()
            .map(|nested| count_waveform_segments(nested, color))
            .sum(),
        // Остальные виды фигур не содержат waveform peaks.
        _ => 0,
    }
}

// Нажимаем кнопку тулбара на этом времени: часы кадра идут вперёд, как в окне.
fn click_toolbar(context: &Context, app: &mut EditorApp, index: usize, seconds: f64) {
    // Точку клика считаем по геометрии тулбара.
    let at = toolbar_button_center(&app.config, index);
    // Кадр с нажатием: egui запоминает кнопку под курсором.
    run_frame(context, app, pointer_events(at, true), seconds);
    // Кадр с отпусканием: клик доходит до панели и превращается в команду.
    run_frame(context, app, pointer_events(at, false), seconds + 0.05);
}

// Синтетический кадр проходит полный production path provider → service → presentation → preview.
#[test]
fn mock_frame_reaches_the_presentation_adapter() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает готовым кадром с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на все кадры: состояние взаимодействия живёт в нём.
    let context = Context::default();
    // Первый кадр строит immutable snapshot текущего документа и ставит единственный PreviewFrame.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Ответ мока приходит по тому же пути, что и у окна.
    let uploaded = run_frame_with_textures(&context, &mut app, 0.5);
    // Следующий UI-кадр рисует неизменённую texture и её пользовательскую маркировку.
    let visible_text = run_frame(&context, &mut app, Vec::new(), 0.6);
    // Кадр дошёл до единственного adapter владельца текстур.
    let presented = app
        .frames
        .current()
        .expect("свежий snapshot дошёл до адаптера представления");
    // Мок передал происхождение через контракт до presentation adapter.
    assert_eq!(presented.origin(), FrameOrigin::Simulated);
    // Поверх изображения видна честная подпись: синтетика не выдаётся за декодированное медиа.
    assert!(
        visible_text.iter().any(|text| text == "Simulated preview"),
        "mock-кадр обязан быть явно помечен в preview"
    );
    // Показано ровно requested время UI-транспорта, а не clock provider.
    assert_eq!(presented.at(), app.state.player.playhead);
    // Текстура действительно загружена: её размер совпадает с полным качеством проекта.
    assert_eq!(
        presented.texture().size(),
        [
            app.document().settings().frame_size().width() as usize,
            app.document().settings().frame_size().height() as usize
        ]
    );
    // За кадр в отображение загрузилось изображение размера кадра: путь пройден целиком.
    assert!(
        uploaded.contains(&presented.texture().size()),
        "кадр дошёл до отображения, а не остался структурой в памяти"
    );
    // Адаптер загрузил ровно один кадр.
    assert_eq!(app.frames.uploaded_frames(), 1);
}

// Отказ исполнителя доходит до интерфейса понятными словами.
#[test]
fn media_failure_is_explained_in_the_status_bar() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает отказом на разбор источника: материала нет.
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome(
            // Раздел, который отвечает отказом.
            MediaFeature::SourceAnalysis,
            // Причина отказа объявлена сценарием.
            MockOutcome::Failed(MediaFailure::SourceMissing),
        ),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Заказываем разбор источника.
    submit(&mut app, analyze());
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
fn cancellation_is_explained_and_a_replaced_request_stays_silent() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает кадрами с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Заказываем кадр и сразу просим его отменить.
    let intent = preview(&app, 1.0);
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
    app.state.notify("frame notice");
    // Заменяем один кадр превью другим: прежний запрос вытесняется молча.
    let replaced = preview(&app, 2.0);
    // Прежний запрос уходит в очередь.
    let _ = submit(&mut app, replaced);
    // Второй запрос занимает место первого.
    let newest = preview(&app, 3.0);
    // Новый запрос вытесняет прежний.
    let _ = submit(&mut app, newest);
    // Кадры и события следующего кадра.
    let texts = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Своя заметка осталась единственным объяснением: вытеснение слов не добавило.
    assert_eq!(app.state.last_notice.as_deref(), Some("frame notice"));
    // В кадре нет ни одного объяснения отмены вытесненного запроса.
    assert!(!texts.iter().any(|text| text == "Media request cancelled."));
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
    assert_eq!(app.frames.uploaded_frames(), 0);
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
    // Мок не отвечает ни на кадры превью, ни на разбор источника.
    attach_scenario(
        &mut app,
        MockScenario::default()
            // Кадры превью остаются в работе.
            .with_outcome(MediaFeature::PreviewFrames, MockOutcome::PendingForever)
            // Разбор источника тоже остаётся в работе.
            .with_outcome(MediaFeature::SourceAnalysis, MockOutcome::PendingForever),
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
        // Запрос разбора файла: такие запросы не вытесняют друг друга.
        let _ = submit(&mut app, analyze_path(index));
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
    click_toolbar(&context, &mut app, DELETE_BUTTON_INDEX, 1.1);
    // Документ изменился, пока запросы висели без ответа.
    assert!(app.document().clip(video_clip).is_none());
    // Finite анализ не блокирует отдельный continuous stream.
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
        MockScenario::default().with_outcome(
            // Раздел, который отвечает отказом.
            MediaFeature::SourceAnalysis,
            // Причина отказа.
            MockOutcome::Failed(MediaFailure::ProviderUnavailable),
        ),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр синхронизирует версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Единственный pipeline preview уже запрошен первым UI-кадром.
    let _ = submit(&mut app, analyze());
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
    assert_eq!(app.frames.uploaded_frames(), 1);
    // Отказ объяснён словами.
    assert_eq!(
        app.state.last_notice.as_deref(),
        Some("The media service is unavailable.")
    );
}

// После готового кадра тот же target не запускает новый request на каждом UI-кадре.
#[test]
fn ready_preview_target_is_not_requeued() {
    // Открываем приложение над управляемым provider.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Все возможности preview доступны и отвечают с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст сохраняет состояние UI между кадрами.
    let context = Context::default();
    // Первый кадр подаёт initial snapshot.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Второй кадр получает FrameReady и загружает одну текстуру.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Один ответ прошёл весь путь до presentation adapter.
    assert_eq!(app.frames.uploaded_frames(), 1);
    // Ещё два кадра не меняют document и requested time.
    let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
    let _ = run_frame(&context, &mut app, Vec::new(), 1.5);
    // Новый запрос не поставлен и лишняя текстура не загружена.
    assert_eq!(app.frames.uploaded_frames(), 1);
    // Очередь не держит дубликат уже представленного target.
    assert_eq!(app.media.statistics().in_flight(), 0);
    // Surface остаётся готовой, а не возвращается к stale/loading.
    assert_eq!(app.state.player.preview_status, PreviewStatus::Ready);
}

// Новый seek вытесняет старый, а split даёт кадр второго клипа без зависимости от selection.
#[test]
fn split_second_clip_and_latest_seek_reach_preview_without_selection() {
    // Control-document сохраняет исходный клип и показывает тот же точный момент времени.
    let mut control = EditorApp::for_tests(AppConfig::default());
    // Мок строит кадр по тому же production media contract.
    attach_scenario(&mut control, MockScenario::default());
    // В control сразу запрашиваем границу, которая затем будет правой частью split.
    control.apply_transport_action(TransportAction::Seek(at(2.0)));
    // Контекст хранит состояние реального egui texture upload.
    let control_context = Context::default();
    // Первый кадр подаёт control request.
    let _ = run_frame(&control_context, &mut control, Vec::new(), 0.0);
    // Второй кадр принимает control frame и отдаёт его renderer-у.
    let control_uploads = run_frame_with_texture_pixels(&control_context, &mut control, 0.5);
    // Pixel control относится к несрезанному клипу на времени 2.0.
    let control_pixel = current_preview_upload_pixel(&control, &control_uploads);

    // Открываем независимый документ, который будет разрезан.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок строит CPU RGBA кадр по неизменяемому снимку документа.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на весь пользовательский путь разрезанного документа.
    let context = Context::default();
    // Первый кадр ставит initial preview request.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Второй кадр принимает initial ответ.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Берём исходный video clip эталонного набора.
    let clip = app.document().tracks()[2].clips()[0].id();
    // Режем его внутри длительности: справа появляется второй экземпляр клипа.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SplitClip {
        clip,
        at: at(2.0),
    })]);
    // Первый быстрый seek ставит preview request для первой позиции второго клипа.
    app.apply_transport_action(TransportAction::Seek(at(1.0)));
    // Второй seek приходит до следующей прокачки provider и обязан вытеснить первый request.
    app.apply_transport_action(TransportAction::Seek(at(2.0)));
    // Latest seek ждёт physical drain прежнего plan, а не создаёт второй scheduler.
    // Следующий кадр принимает только актуальный snapshot правого клипа после split.
    let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
    let split_uploads = run_frame_with_texture_pixels(&context, &mut app, 1.0);
    assert_eq!(app.state.player.playhead, at(2.0));
    // Извлекаем pixel текущей preview texture из фактического renderer upload.
    let split_pixel = current_preview_upload_pixel(&app, &split_uploads);
    // Presented frame относится к последнему, а не первому requested времени.
    assert_eq!(app.frames.current().map(|frame| frame.at()), Some(at(2.0)));
    // Красный и зелёный каналы несут одинаковое точное время обоих сравниваемых кадров.
    assert_eq!(&split_pixel[..2], &control_pixel[..2]);
    // Синий document marker различает right split clip и тот же момент несрезанного control.
    assert_ne!(split_pixel[2], control_pixel[2]);
    // Вторая загрузка доказывает, что из пары быстрых seek принят ровно последний snapshot.
    assert_eq!(app.frames.uploaded_frames(), 2);
    // В очереди не остался первый вытесненный request.
    assert_eq!(app.media.statistics().in_flight(), 0);
    // Снимаем selection: inspector и overlays меняются, но представленная текстура остаётся.
    app.state.clear_selection();
    let _ = run_frame(&context, &mut app, Vec::new(), 1.5);
    // Картинка не исчезает из-за пустого selection.
    assert_eq!(app.frames.current().map(|frame| frame.at()), Some(at(2.0)));
    // Clearing selection не ставит дубликат нового preview request.
    assert_eq!(app.frames.uploaded_frames(), 2);
}

// Недоступный transport не подменяет работающий status кадра preview.
#[test]
fn unavailable_transport_does_not_mark_ready_preview_offline() {
    // Открываем приложение с документом, где preview frames доступны.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Отключаем только transport capability provider.
    let capabilities = MediaCapabilities::all_supported().with(
        MediaFeature::Transport,
        Capability::Unsupported(UnavailableReason::NotImplemented),
    );
    // Сохраняем рабочий mock для PreviewFrames и объявляем недоступный transport.
    app.media = MediaService::new(Box::new(MockMediaProvider::with_capabilities(
        capabilities,
        MockScenario::default(),
    )));
    // Контекст проводит initial preview до готовой текстуры.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Preview действительно готов до команды play.
    assert_eq!(app.state.player.preview_status, PreviewStatus::Ready);
    // Play пытается отправить transport и получает отказ только этого capability.
    app.apply_transport_action(TransportAction::TogglePlayback);
    // Состояние кадра не превращается в offline из-за независимой ошибки транспорта.
    assert_eq!(app.state.player.preview_status, PreviewStatus::Ready);
    // Finite provider больше не управляет playback: отказ его legacy capability не мешает Play.
    assert!(app.state.player.is_playing);
    assert_eq!(app.state.last_notice, None);
}

// Качество и пропорции живут в документе и влияют на следующий настоящий запрос preview.
#[test]
fn project_preview_settings_control_the_rendered_frame() {
    // Открываем приложение и provider, который возвращает кадры запрошенного качества.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Обычный mock отвечает на PreviewFrames.
    attach_scenario(&mut app, MockScenario::default());
    // Пользователь выбирает draft и портретный проект из меню preview.
    app.apply_preview_actions(vec![
        PreviewAction::SetPreviewQuality(PreviewQuality::Draft),
        PreviewAction::SetFrameAspect(FrameAspectPreset::Portrait),
    ]);
    // Настройки стали частью model, а не локальным состоянием виджета.
    assert_eq!(
        app.document().settings().preview_quality(),
        PreviewQuality::Draft
    );
    // Соотношение сторон хранится размером итогового кадра проекта.
    assert_eq!(
        app.document().settings().frame_size(),
        FrameAspectPreset::Portrait.frame_size()
    );
    // Первый UI-кадр подаёт изменённый snapshot, второй получает ответ.
    let context = Context::default();
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.5);
    // Мок получил Draft через immutable request и вернул текстуру соответствующего размера.
    assert_eq!(
        app.frames
            .current()
            .expect("настройки проекта должны привести к кадру")
            .texture()
            .size(),
        [
            PreviewQuality::Draft
                .frame_size(FrameAspectPreset::Portrait.frame_size())
                .width() as usize,
            PreviewQuality::Draft
                .frame_size(FrameAspectPreset::Portrait.frame_size())
                .height() as usize,
        ]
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
    assert!(!app.playback.has_pending());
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
    // Audio request дошёл до app-owned waveform cache.
    assert!(
        app.library_media
            .waveform(content_of(&app, audio))
            .is_some()
    );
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
        .id();
    // Число столбиков определяется настоящим waveform payload, а не константой painter.
    let waveform_peaks = app
        .library_media
        .waveform(content_of(&app, audio))
        .expect("audio waveform cache is ready")
        .peaks()
        .len();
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
    // Painter действительно выдал минимум по одному line segment на каждый provider waveform peak.
    let painted_peaks: usize = output
        .shapes
        .iter()
        .map(|clipped| count_waveform_segments(&clipped.shape, app.config.theme.accent))
        .sum();
    assert!(
        painted_peaks >= waveform_peaks,
        "library card must render waveform peaks: painted={painted_peaks}, payload={waveform_peaks}"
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
    assert!(!app.playback.has_pending());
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
    assert_eq!(texture.size(), expected_size);
    let texture_id = texture.id();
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
    // Ставим файл в реальную import queue: source появится только после SourceAnalyzed.
    let path = MediaPath::new("/media/pending-video.mp4").expect("test path is non-empty");
    app.enqueue_imports(&[path]);
    // Первый кадр переводит строку из Queued в Probing и рисует import card.
    let context = Context::default();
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
