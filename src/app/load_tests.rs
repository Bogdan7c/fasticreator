//! Тесты нагрузки шага 20: стоимость кадра и объём работы следуют за видимой частью.
//!
//! Эти проверки идут тем же путём, что настоящее окно: полный кадр приложения, настоящий
//! контроллер документа и управляемый мок медиасервиса. Поэтому они измеряют не отдельные
//! структуры, а поведение интерфейса: сколько работы кадр действительно породил.
//!
//! Здесь проверяется четыре обещания шага:
//!
//! 1. Библиотека из тысяч источников не превращается в тысячи запросов: работа идёт по видимым
//!    карточкам, а бюджет кадра ограничен.
//! 2. Задержанные ответы мока не вызывают роста очереди без предела: одна карточка не просит
//!    одно и то же дважды, пока ответ не пришёл.
//! 3. Успокоившееся окно с большим документом не просит постоянной перерисовки.
//! 4. Большой документ не теряет ни выделение, ни историю правок.
//!
//! Измерения времени кадра здесь не утверждаются числом FPS: они печатаются как факт конкретного
//! прогона, а проверяется то, что от машины не зависит, — объём работы кадра.

// Импортируем всё из родительского модуля приложения.
use super::*;
use crate::media::{MockMediaProvider, MockScenario};
use crate::test_support::DirectEdits;
// Импортируем помощники кадровых тестов: путь кадра тот же, что у настоящего окна.
use super::tests::{raw_input, run_frame, run_frame_output};
// Импортируем egui-контекст headless-кадра.
use egui::Context;
// Импортируем задержку: ею настраивается сценарий мока.
use core::time::Duration;

use std::sync::Arc;
// Импортируем исход сценария: он задаёт отсутствие ответа.
use crate::media::mock::MockOutcome;
// Импортируем разделы работы: сценарий адресует миниатюры и форму волны.
use crate::media::capability::MediaFeature;
// Импортируем границу очереди: по ней проверяется, что очередь не растёт без предела.
use crate::media::service::IN_FLIGHT_CAPACITY;
// Импортируем действие и команду документа: большой документ проверяется настоящей правкой.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем наборы данных: нагрузочные документы собираются штатным механизмом наборов.
use crate::model::fixtures::{Fixture, FixtureId};

// Собираем приложение на синтетическом наборе заданного размера.
fn load_app(id: FixtureId) -> EditorApp {
    // Набор грузится тем же путём, что и в окне: наборы — данные, а не второй документ.
    EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(id))
}

/// Больше кадров в полоски клипов одного окна не помещается: дорожек и пикселей не хватит.
const STRIP_FRAMES_PER_WINDOW: u64 = 90;

// Прогоняем заданное число кадров окна без ввода и отдаём время последнего кадра.
fn run_frames(
    // Контекст кадров: в нём живут состояние прокрутки и памяти виджетов.
    context: &Context,
    // Приложение, которому адресованы кадры.
    app: &mut EditorApp,
    // Сколько кадров нарисовать.
    frames: u32,
) -> f64 {
    // Шаг кадра выбран по частоте окна: шестьдесят кадров в секунду.
    let step = 1.0 / 60.0;
    // Время последнего кадра нужно проверкам, которые идут сразу после прогона.
    let mut time = 0.0;
    for index in 0..frames {
        // Время кадра растёт по шагу: часы мока отсчитывают сроки ответов по нему.
        time = f64::from(index) * step;
        // Кадр без ввода.
        let _ = run_frame(context, app, Vec::new(), time);
    }
    // Отдаём время последнего кадра.
    time
}

// Проверяем, что работа библиотеки идёт по видимым карточкам, а не по каталогу источников.
#[test]
fn library_work_follows_the_visible_cards() {
    // Документ с тысячами источников и крошечным монтажом.
    let mut app = load_app(FixtureId::BigLibrary);
    // Контекст кадров один на весь прогон.
    let context = Context::default();
    // Каталог источника берём у документа: величина проверки не должна быть константой теста.
    let catalog = app.document().media_sources().len();
    // Прогоняем кадры, пока видимые карточки не получат свои результаты.
    run_frames(&context, &mut app, 24);
    // Видимая часть библиотеки — это адреса карточек, нарисованных панелью.
    let visible = app.visible_library_media.len();
    // Видимых карточек не может быть больше, чем помещается на экране.
    assert!(visible > 0, "панель не назвала ни одной видимой карточки");
    assert!(
        visible * 10 < catalog,
        "видимой части библиотеки оказалось {visible} карточек из {catalog}"
    );
    // По одному запросу на вид результата видимой карточки и полоски кадров видимых клипов.
    let submitted = app.media.statistics().submitted();
    assert!(
        submitted <= (visible * 2) as u64 + STRIP_FRAMES_PER_WINDOW,
        "на {visible} видимых карточек отправлено {submitted} запросов"
    );
    // Очередь службы не приблизилась к границе: работа идёт порциями по видимой части.
    assert!(app.media.statistics().in_flight() <= IN_FLIGHT_CAPACITY);
    // Удержанные ресурсы отображения ограничены ёмкостью кэша, а не числом источников.
    assert!(app.library_media.thumbnail_count() <= super::library_media::THUMBNAIL_CAPACITY);
    // Волны окно лишь называет, и тоже только видимые. Пока на экране всё то же, список не собирают заново.
    let sought = app.engine_ports.attention().sounds_sought();
    assert!(sought.waves.len() <= visible);
    run_frames(&context, &mut app, 2);
    let again = app.engine_ports.attention().sounds_sought();
    assert!(
        Arc::ptr_eq(&sought, &again),
        "кадр собрал список звуков заново"
    );
    // Измерение для отчёта шага.
    eprintln!(
        "библиотека: {catalog} источников, {visible} видимых карточек, {submitted} запросов, \
         {} миниатюр в кэше и {} волн на экране",
        app.library_media.thumbnail_count(),
        sought.waves.len()
    );
}

// Проверяем, что задержанные ответы мока не растут в бесконечный долг.
//
// Сценарий мока не отвечает на миниатюры вообще: карточки обязаны остаться
// в состоянии ожидания, а очередь — не пополняться одними и теми же запросами каждый кадр.
#[test]
fn delayed_library_answers_do_not_grow_the_queue() {
    // Документ с тысячами источников.
    let mut app = load_app(FixtureId::BigLibrary);
    // Мок не отвечает на визуальные запросы: ответов не будет вовсе.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(
        MockScenario::default().with_outcome(MediaFeature::Thumbnails, MockOutcome::PendingForever),
    )));
    // Контекст кадров один на весь прогон.
    let context = Context::default();
    // Первый прогон: работа подаётся по видимым карточкам.
    run_frames(&context, &mut app, 20);
    // Счётчики после первой порции кадров.
    let submitted_first = app.media.statistics().submitted();
    // Очередь не превышает границу службы даже при полном отсутствии ответов.
    assert!(app.media.statistics().in_flight() <= IN_FLIGHT_CAPACITY);
    // Второй прогон: кадров столько же, а работы быть не должно.
    run_frames(&context, &mut app, 20);
    // Одна карточка не просит один результат дважды, пока ответ не пришёл.
    assert_eq!(
        app.media.statistics().submitted(),
        submitted_first,
        "работа накопилась: {submitted_first} запросов, потом ещё"
    );
    // Очередь осталась ограниченной.
    assert!(app.media.statistics().in_flight() <= IN_FLIGHT_CAPACITY);
    // Ожидание не переросло в терминальное состояние карточек.
    assert!(app.library_media.has_pending());
    // Измерение для отчёта шага.
    eprintln!(
        "задержанные ответы: {submitted_first} запросов и {} в очереди после сорока кадров",
        app.media.statistics().in_flight()
    );
}

// Проверяем, что успокоившееся окно с большим документом не просит постоянной перерисовки.
#[test]
fn idle_big_document_stops_asking_for_frames() {
    // Документ с тысячами клипов и одним длинным звуковым клипом.
    let mut app = load_app(FixtureId::ManyClips);
    // Контекст кадров один на весь прогон.
    let context = Context::default();
    // Прогреваем окно: запросы кадра и миниатюр должны завершиться.
    let time = run_frames(&context, &mut app, 30);
    // Ничего больше не ждём: ни кадр превью, ни результат библиотеки.
    assert!(
        !app.playback.awaits_frame(),
        "кадр превью остался в ожидании"
    );
    assert!(
        !app.library_media.has_pending(),
        "результат библиотеки остался в ожидании"
    );
    // Кадр незанятого окна: он не должен порождать новую работу.
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), time + 1.0));
    // Запроса следующего кадра нет: большая длительность сама по себе кадров не требует.
    assert!(
        !output
            .viewport_output
            .values()
            .any(|viewport| { viewport.repaint_delay != Duration::MAX }),
        "успокоившееся окно просит следующий кадр"
    );
}

// Проверяем, что число запросов кадра не зависит от длительности документа.
//
// Сравниваются два документа с одинаковым числом источников и разной длительностью: кадр
// запрашивается по запрошенному времени и ревизии документа, а не по содержимому целиком,
// поэтому «пройти всю длительность» кадру нечем.
#[test]
fn frame_requests_do_not_follow_document_duration() {
    // Большой документ: тысяча пятьсот секунд материалов.
    let mut large = load_app(FixtureId::ManyClips);
    // Короткий документ с тем же числом источников: сравнение идёт именно по длительности.
    let mut brief = load_app(FixtureId::Demo);
    // Разное число источников сделало бы сравнение бессмысленным.
    assert_eq!(
        large.document().media_sources().len(),
        brief.document().media_sources().len()
    );
    // Контексты прогонов свои: состояние прокрутки у документов разное.
    let large_context = Context::default();
    let brief_context = Context::default();
    // Прогоняем одинаковое число кадров у обоих документов.
    let frames = 12;
    run_frames(&large_context, &mut large, frames);
    run_frames(&brief_context, &mut brief, frames);
    // Считаем запросы обоих прогонов.
    let large_requests = large.media.statistics().submitted();
    let brief_requests = brief.media.statistics().submitted();
    // Работу ограничивает ширина окна, а не полторы тысячи секунд материала.
    assert!(
        large_requests <= STRIP_FRAMES_PER_WINDOW,
        "большой документ породил {large_requests} запросов за {frames} кадров"
    );
    // Прошло много кадров: новой работы у окна не появилось, потому что время идёт вхолостую.
    run_frames(&large_context, &mut large, 100);
    let settled = large.media.statistics().submitted();
    assert!(settled <= STRIP_FRAMES_PER_WINDOW, "{settled}");
    run_frames(&large_context, &mut large, 100);
    assert_eq!(large.media.statistics().submitted(), settled);
    // Измерение для отчёта шага.
    eprintln!(
        "длительность: {large_requests} запросов у документа на {:.0} секунд против \
         {brief_requests} у документа на {:.0} секунд, без роста за сто кадров вперёд",
        large.document().content_duration().as_secs_f64(),
        brief.document().content_duration().as_secs_f64()
    );
}

// Проверяем, что большой документ не теряет ни выделение, ни историю правок.
#[test]
fn a_large_document_keeps_selection_and_history() {
    // Документ с тысячами клипов.
    let mut app = load_app(FixtureId::ManyClips);
    // Контекст кадров.
    let context = Context::default();
    // Берём клип из середины документа: он далеко и от начала, и от конца последовательности.
    let clip = app
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .nth(1_500)
        .expect("документ набора достаточно длинный")
        .id();
    // Клип выбран пользователем до правок.
    app.state.select_clip(clip);
    // Число клипов до правки: по нему проверяется отмена.
    let before = app.document().clip_count();
    // Отрисовка большого документа не меняет ни выделение, ни сам документ.
    run_frames(&context, &mut app, 4);
    assert!(app.state.is_clip_selected(clip));
    assert_eq!(app.document().clip_count(), before);
    // Удаляем выбранный клип настоящей командой владельца документа.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::IgnoreLinks,
    })]);
    assert_eq!(app.document().clip_count(), before - 1);
    // Клипа больше нет в документе.
    assert!(app.document().clip(clip).is_none());
    // Выделение не осталось на исчезнувшем объекте: оно не указывает в пустоту.
    assert!(!app.state.is_clip_selected(clip));
    // Отменяем правку: документ обязан вернуться целиком, включая клип.
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(app.document().clip_count(), before);
    assert!(app.document().clip(clip).is_some());
    // Выделение восстанавливает пользователь, а не история: отмена возвращает документ, не выбор.
    app.state.select_clip(clip);
    // Отрисовка после отмены тоже ничего не меняет.
    run_frames(&context, &mut app, 2);
    assert_eq!(app.document().clip_count(), before);
    assert!(app.state.is_clip_selected(clip));
}

/// Стоимость кадра длинного монтажа: 1200 клипов в окне целиком, под курсором и при игре.
///
/// Числа печатаются, а не утверждаются: они зависят от машины. Запуск:
/// `cargo test --release -p fasticreator --bins long_project_frame_cost -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn long_project_frame_cost() {
    use crate::model::media::{MediaSourceSpec, MediaStreams};
    use crate::model::project::{ClipSpec, MediaPlace, NewTrackPlace, Speed};
    use crate::model::time::{Time, TimeRange};
    const CLIPS: i64 = 600;
    let second = Time::from_ticks(35_280_000);
    let mut document = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let source = MediaSourceSpec::new("talk.mp4", streams, Time::from_ticks(second.ticks() * 20))
        .with_path("/tmp/talk.mp4");
    let media = document.add_source(source).unwrap();
    let mut place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    for index in 0..CLIPS {
        let at = |clip: i64| Time::from_ticks(second.ticks() * 3 * clip);
        let range = TimeRange::new(at(index), at(index + 1)).unwrap();
        let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
        let inserted = document.insert_media(spec, place).unwrap();
        place = MediaPlace::Track(inserted.main.track);
    }
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), document);
    let context = Context::default();
    let mut clock = run_frames(&context, &mut app, 30);
    let mut measure = |name: &str, events: &dyn Fn(u32) -> Vec<egui::Event>| {
        const FRAMES: u32 = 200;
        let (mut compose, mut tessellate) = (Duration::ZERO, Duration::ZERO);
        for frame in 0..FRAMES {
            clock += 1.0 / 60.0;
            let started = std::time::Instant::now();
            let output = run_frame_output(&context, &mut app, raw_input(events(frame), clock));
            compose += started.elapsed();
            let started = std::time::Instant::now();
            let _ = context.tessellate(output.shapes, output.pixels_per_point);
            tessellate += started.elapsed();
        }
        println!(
            "{name}: кадр {:?}, треугольники {:?}",
            compose / FRAMES,
            tessellate / FRAMES
        );
    };
    measure("покой", &|_| Vec::new());
    let over_clips = |frame: u32| egui::Pos2::new(300.0 + (frame * 7 % 900) as f32, 510.0);
    measure("мышь над клипами", &|frame| {
        vec![egui::Event::PointerMoved(over_clips(frame))]
    });
}

/// Рамка, Ctrl+A и правка, когда выделено всё, на монтаже из трёх тысяч клипов: полторы тысячи роликов со своим звуком.
/// `cargo test -p fasticreator --bin fasticreator selection_cost -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn selection_cost_of_three_thousand_clips() {
    use super::editing_tests::{Window, seconds};
    use crate::model::{
        media::{MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed},
        time::{Time, TimeRange},
    };
    use crate::ui::editor_request::EditorActionRequest;

    const PAIRS: u32 = 1500;
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let spec = MediaSourceSpec::new("talk.mp4", streams, seconds(20.0));
    let media = project.add_source(spec).unwrap();
    let mut place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    for index in 0..PAIRS {
        let start = f64::from(index);
        let range = TimeRange::assume(seconds(start), seconds(start + 1.0));
        let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
        project.insert_media(spec, place).unwrap();
        place = MediaPlace::Track(project.tracks()[0].id());
    }
    let mut window = Window::new();
    window.app().replace_document(project, DocumentOrigin::New);
    window.settle();
    let clips: Vec<_> = window
        .app()
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .map(|clip| clip.id())
        .collect();
    assert_eq!(clips.len(), 3000);
    let measure = |window: &mut Window, what: &str, act: &mut dyn FnMut(&mut Window)| {
        const TIMES: u32 = 10;
        let began = std::time::Instant::now();
        for _ in 0..TIMES {
            act(window);
        }
        let one = began.elapsed().as_secs_f64() * 1000.0 / f64::from(TIMES);
        eprintln!("{what}: {one:.1} мс");
    };
    let frame = &mut |window: &mut Window| {
        window.harness.step();
    };
    measure(&mut window, "кадр, не выделено ничего", frame);
    let links = window.app().link_policy();
    // Рамка накрыла всё и каждый кадр спрашивает заново.
    timeline::gesture::begin_marquee(&mut window.app().state, 0.0, 0.0, false);
    let marquee = window.app().state.timeline.marquee_mut().unwrap();
    marquee.drag_to(500.0, 500.0);
    measure(
        &mut window,
        "рамка по всем: счёт выделения",
        &mut |window| {
            let app = window.app();
            let document = app.controller.document();
            timeline::gesture::apply_marquee(&mut app.state, document, &clips, links);
            app.settle_choice();
        },
    );
    window.app().state.timeline.cancel_interaction();
    let context = window.harness.ctx.clone();
    measure(&mut window, "Ctrl+A без кадра", &mut |window| {
        let app = window.app();
        app.state.clear_selection();
        app.invoke_editor_action(EditorActionRequest::SelectAllClips, &context);
        app.settle_choice();
    });
    measure(&mut window, "кадр, выделено всё", frame);
    measure(
        &mut window,
        "правка, выделено всё",
        &mut |window| {
            let at = window.app().state.player.playhead();
            let command = EditorCommand::AddMarker { at };
            window.app().state.set_selection(&clips, false);
            window
                .app()
                .apply_actions(vec![EditorAction::Command(command)]);
            window.app().apply_actions(vec![EditorAction::Undo]);
        },
    );
    measure(
        &mut window,
        "вырезать всё и отменить",
        &mut |window| {
            let app = window.app();
            app.state.set_selection(&clips, false);
            app.invoke_editor_action(EditorActionRequest::CutSelection, &context);
            assert_eq!(app.document().clip_count(), 0);
            app.apply_actions(vec![EditorAction::Undo]);
        },
    );
}
