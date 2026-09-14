//! Тесты пути кадра медиасервиса в приложении: мок → служба → адаптер представления.
//! Это проверка подготовленного интерфейса на синтетических кадрах мока, а не декодера:
//! мок не читает файлы и не владеет ресурсами GPU, поэтому zero-copy здесь не проверяется.

// Импортируем всё из родительского модуля приложения.
use super::*;
// Импортируем помощники кадровых тестов: путь кадра тот же, что у настоящего окна.
use super::tests::{
    DELETE_BUTTON_INDEX, pointer_events, raw_input, run_frame, toolbar_button_center,
};
// Импортируем egui-контекст headless-кадра.
use eframe::egui::Context;
// Импортируем раздел работы и исходы сценария мока: ими настраивается поведение мока.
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
// Импортируем границу очереди: по ней проверяется, что очередь не растёт бесконечно.
use crate::media::service::IN_FLIGHT_CAPACITY;
// Импортируем идентификатор набора данных: он даёт второй документ для проверки смены проекта.
use crate::model::fixtures::FixtureId;
// Импортируем точное время: запросы называют время документа.
use crate::model::time::Time;

// Ставим приложению сценарий мока: служба принимает того же исполнителя, что и окно.
fn attach_scenario(app: &mut EditorApp, scenario: MockScenario) {
    // Заменяем исполнителя службы: сценарий задаёт задержки и исходы ответов.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
}

// Собираем время документа из секунд для запросов теста.
fn at(seconds: f64) -> Time {
    // Тестовое время конечно, поэтому перевод не может отказать.
    Time::try_from_secs_f64(seconds).expect("тестовое время конечно")
}

// Собираем намерение «кадр превью» с размером кадра проекта.
fn preview(app: &EditorApp, at_seconds: f64) -> MediaIntent {
    // Размер кадра приходит из настроек проекта, а не из константы теста.
    MediaIntent::PreviewFrame {
        // Время на таймлайне проекта.
        at: at(at_seconds),
        // Размер кадра проекта.
        frame_size: app.document().settings().frame_size(),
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

// Нажимаем кнопку тулбара на этом времени: часы кадра идут вперёд, как в окне.
fn click_toolbar(context: &Context, app: &mut EditorApp, index: usize, seconds: f64) {
    // Точку клика считаем по геометрии тулбара.
    let at = toolbar_button_center(&app.config, index);
    // Кадр с нажатием: egui запоминает кнопку под курсором.
    run_frame(context, app, pointer_events(at, true), seconds);
    // Кадр с отпусканием: клик доходит до панели и превращается в команду.
    run_frame(context, app, pointer_events(at, false), seconds + 0.05);
}

// Синтетический кадр мока доходит до адаптера представления и становится текстурой.
#[test]
fn mock_frame_reaches_the_presentation_adapter() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Мок отвечает готовым кадром с обычной задержкой.
    attach_scenario(&mut app, MockScenario::default());
    // Контекст один на все кадры: состояние взаимодействия живёт в нём.
    let context = Context::default();
    // Первый кадр: приложение узнаёт версию документа и часы.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Заказываем кадр превью на третью секунду проекта.
    let requested = at(3.0);
    // Намерение собирается до подачи: размер кадра берётся из настроек проекта.
    let intent = preview(&app, 3.0);
    // Запрос уходит через ту же службу, что и в будущем у панелей.
    submit(&mut app, intent);
    // Кадр приходит со следующим кадром окна: время ушло за задержку мока.
    let uploaded = run_frame_with_textures(&context, &mut app, 0.5);
    // Кадр дошёл до адаптера представления.
    let presented = app
        .frames
        .current()
        .expect("кадр мока доходит до адаптера представления");
    // Показан именно заказанный кадр: время совпадает с запросом.
    assert_eq!(presented.at(), requested);
    // Текстура действительно загружена: её размер совпадает с размером кадра.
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
    // Отказ ничего не показал на холсте: кадра не было.
    assert_eq!(app.frames.uploaded_frames(), 0);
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
    // Дошёл только кадр последнего запроса.
    assert_eq!(app.frames.current().map(|frame| frame.at()), Some(at(3.0)));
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
    // Заказываем кадр превью у прежнего проекта.
    let intent = preview(&app, 1.0);
    // Запрос уходит в очередь.
    let _ = submit(&mut app, intent);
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
    // Отброшенный ответ заметен в счётчиках службы.
    assert_eq!(app.media.statistics().stale_responses(), 1);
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
    // Подаём несколько запросов, по которым ответа не будет.
    for index in 0..IN_FLIGHT_CAPACITY - 1 {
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
    // Ни один кадр не показан: ответов так и не было.
    assert!(app.frames.current().is_none());
    // Запросы остались в очереди, но не вышли за её границу.
    assert_eq!(app.media.statistics().in_flight(), IN_FLIGHT_CAPACITY - 1);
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
    // Заказываем кадр и разбор источника.
    let frame_intent = preview(&app, 1.0);
    // Кадр уходит в очередь.
    let _ = submit(&mut app, frame_intent);
    // Разбор ответит отказом.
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
