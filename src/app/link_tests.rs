//! Связанные клипы на настоящем кадре: пара едет, режется и удаляется вместе.
//!
//! Связь — это явная метка группы в документе, а не соседство на таймлайне. Поэтому сценарии
//! проверяются на наборе со связанной парой: ролик и его голос лежат на разных дорожках и обязаны
//! оставаться синхронными по времени. Каждая правка пары — одно действие, поэтому отмена
//! возвращает оба клипа сразу.

// Импортируем приложение под тестом.
use super::EditorApp;
use crate::test_support::DirectEdits;
use crate::widgets::timeline_icons::TimelineIconKind;
// Импортируем помощники кадров: тесты идут тем же путём, что окно.
use super::tests::{run_headless_click, settle_frame, toolbar_button_center};
// Импортируем общий помощник перетаскивания: жест идёт настоящими событиями egui.
use super::gesture_tests::{drag_from_to, secs, video_chips};
// Импортируем идентификатор клипа: он называет половины связанной пары.
use crate::model::ids::ClipId;
// Импортируем вид материала и описание клипа: документ теста собирается настоящими командами.
use crate::model::media::MediaKind;
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
use crate::model::settings::ProjectSettings;
// Импортируем точное время и интервалы: ими задаются диапазоны клипов.
use crate::model::time::{Time, TimeRange};
// Импортируем конфиг приложения: цвета плашек берутся из него.
use crate::config::AppConfig;
// Импортируем наборы данных: сценарий проверяется на наборе со связанной парой.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем инструмент таймлайна: разрез идёт инструментом, а не кнопкой.
use crate::state::timeline::TimelineTool;
use egui::{Context, Pos2};

// Открываем приложение на наборе со связанной парой и отдаём идентификаторы пары.
//
// Порядок дорожек набора: два текста, видео, голос, музыка. Ролик и голос связаны явной меткой.
fn linked_pair_app() -> (EditorApp, Context, ClipId, ClipId) {
    // Документ набора смешанного типа.
    let project = Fixture::load(FixtureId::MixedMedia).into_project();
    // Клип видеодорожки и клип голоса: в наборе они связаны друг с другом.
    let video_clip = project.tracks()[2].clips()[0].id();
    let audio_clip = project.tracks()[3].clips()[0].id();
    // Соседство связью не является: связь действительно стоит в документе.
    assert_eq!(project.linked_partners(video_clip), vec![audio_clip]);
    // Собираем приложение: связь включена по умолчанию.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели: по нему считаются точки кликов и жестов.
    let _ = video_chips(&context, &mut app);
    // Возвращаем приложение, контекст и оба клипа пары.
    (app, context, video_clip, audio_clip)
}

// Проверяем приёмку связи: связанная пара едет и режется вместе и не расходится по времени.
#[test]
fn linked_video_and_audio_move_and_split_together() {
    // Приложение на наборе со связанной парой.
    let (mut app, context, video_clip, audio_clip) = linked_pair_app();
    // Плашка ролика: он занимает весь проект.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал ролик");
    // Клик по ролику выделяет пару: связанные клипы работают как один объект.
    run_headless_click(&context, &mut app, chip.center());
    assert!(
        app.state.is_clip_selected(audio_clip),
        "связь не расширила выделение на голос"
    );
    // Прилипание в этой приёмке не участвует: проверяется, что пара дошла ровно за курсором,
    // а не остановилась на середине пути. Прилипание проверяют свои тесты.
    // Свободный перенос: магнит сам решал бы, где стоять единственному клипу.
    app.state.timeline.toggle_main_magnet();
    app.state.timeline.toggle_snapping();
    // Длительность ролика на момент жеста: по ней считается цена плашки в пикселях.
    let duration = app
        .document()
        .clip(video_clip)
        .expect("ролик на месте")
        .timeline()
        .duration();
    // Стартовое начало ролика: от него считается ожидаемое место.
    let start_before = app
        .document()
        .clip(video_clip)
        .expect("ролик на месте")
        .start();
    // Цена секунды в пикселях: плашка занимает ровно свою длительность.
    let pixels_per_second = chip.width() as f64 / duration.as_secs_f64();
    // Тянем ролик вправо на тридцать точек: голос едет вместе с ним.
    drag_from_to(
        &context,
        &mut app,
        chip.center(),
        Pos2::new(chip.center().x + 30.0, chip.center().y),
    );
    // Начала пары совпадают: синхронность не потеряна.
    let video_start = app
        .document()
        .clip(video_clip)
        .expect("ролик остался")
        .start();
    let audio_start = app
        .document()
        .clip(audio_clip)
        .expect("голос остался")
        .start();
    // Ролик встал туда, куда его вели: тридцать точек от прежнего места.
    let expected = secs(start_before.as_secs_f64() + 30.0 / pixels_per_second);
    // Точность ограничена переводом координат курсора во время: пиксели считаются во `f32`.
    let tolerance = secs(2.0 / pixels_per_second);
    assert!(
        (video_start.ticks() - expected.ticks()).abs() <= tolerance.ticks(),
        "пара встала не туда, куда её вели: {video_start:?} вместо {expected:?}"
    );
    assert_eq!(
        audio_start, video_start,
        "связанная пара разошлась по времени: {audio_start:?} против {video_start:?}"
    );
    // Один переезд пары — одна запись истории.
    app.controller.undo().expect("отмена переезда проходит");
    assert!(
        !app.controller.can_undo(),
        "переезд пары записался несколькими записями истории"
    );
    // Плейхед встаёт внутрь обоих клипов пары.
    app.apply_transport_action(crate::state::player::TransportAction::Seek(secs(2.0)));
    // Инструмент разреза срабатывает по клику на ролик.
    app.state.timeline.select_tool(TimelineTool::Split);
    // Клик по ролику режет пару в позиции плейхеда.
    run_headless_click(&context, &mut app, chip.center());
    // Обе дорожки получили по второму клипу: пара разрезалась целиком.
    assert_eq!(
        app.document().tracks()[2].clips().len(),
        2,
        "ролик не разрезался"
    );
    assert_eq!(
        app.document().tracks()[3].clips().len(),
        2,
        "голос не разрезался вместе с роликом"
    );
    // Временные диапазоны половин совпадают у обеих дорожек: синхронность сохранена.
    let video_ranges: Vec<TimeRange> = app.document().tracks()[2]
        .clips()
        .iter()
        .map(|clip| clip.timeline())
        .collect();
    let audio_ranges: Vec<TimeRange> = app.document().tracks()[3]
        .clips()
        .iter()
        .map(|clip| clip.timeline())
        .collect();
    assert_eq!(
        audio_ranges, video_ranges,
        "половины пары разошлись по времени"
    );
    // Разрез пары — одна запись истории: отмена возвращает обе дорожки.
    app.controller.undo().expect("отмена разреза проходит");
    assert_eq!(app.document().tracks()[2].clips().len(), 1);
    assert_eq!(app.document().tracks()[3].clips().len(), 1);
    assert!(
        !app.controller.can_undo(),
        "разрез пары записался несколькими записями истории"
    );
}

// Проверяем удаление связанной пары кнопкой тулбара: уходит весь материал, а не половина.
#[test]
fn deleting_a_linked_clip_removes_the_pair_and_undo_returns_both() {
    // Приложение на наборе со связанной парой.
    let (mut app, context, video_clip, audio_clip) = linked_pair_app();
    // Плашка ролика: клик по ней выделяет пару целиком.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал ролик");
    // Клик по ролику выделяет оба клипа пары.
    run_headless_click(&context, &mut app, chip.center());
    // Кадр нужен панели, чтобы обновиться после смены выделения.
    settle_frame(&context, &mut app, 0.1);
    // Кнопка удаления клипа стирает пару целиком.
    let delete_button = toolbar_button_center(&context, TimelineIconKind::Delete);
    run_headless_click(&context, &mut app, delete_button);
    // Оба клипа пары исчезли из документа.
    assert!(
        app.document().clip(video_clip).is_none(),
        "ролик остался в документе"
    );
    assert!(
        app.document().clip(audio_clip).is_none(),
        "голос остался в документе после удаления пары"
    );
    // Отмена возвращает обоих: удаление пары — одна запись истории.
    app.controller.undo().expect("отмена удаления проходит");
    assert!(app.document().clip(video_clip).is_some());
    assert!(app.document().clip(audio_clip).is_some());
    assert!(
        !app.controller.can_undo(),
        "удаление пары записалось несколькими записями истории"
    );
}

// Проверяем обратную сторону связи: выключенный переключатель оставляет партнёра на месте.
//
// Это проверка того, что переключатель доходит до слоя правок: без неё выключенная связь
// выглядела бы работающей только на словах.
#[test]
fn linkage_off_deletes_only_the_clicked_clip() {
    // Приложение на наборе со связанной парой.
    let (mut app, context, video_clip, audio_clip) = linked_pair_app();
    // Выключаем связь тем же переключателем, что и кнопка тулбара.
    app.state.timeline.toggle_linked_tracks();
    // Плашка ролика: клик по ней выделяет только его.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал ролик");
    // Клик по ролику при выключенной связи выделяет один клип.
    run_headless_click(&context, &mut app, chip.center());
    assert!(
        !app.state.is_clip_selected(audio_clip),
        "выключенная связь всё равно расширила выделение на голос"
    );
    // Кадр нужен панели, чтобы обновиться после смены выделения.
    settle_frame(&context, &mut app, 0.1);
    // Кнопка удаления стирает только выбранный клип.
    let delete_button = toolbar_button_center(&context, TimelineIconKind::Delete);
    run_headless_click(&context, &mut app, delete_button);
    // Ролик удалён, а его голос остался: связь выключена пользователем.
    assert!(
        app.document().clip(video_clip).is_none(),
        "ролик остался в документе"
    );
    assert!(
        app.document().clip(audio_clip).is_some(),
        "выключенная связь всё равно удалила второй клип пары"
    );
    // Отмена возвращает ролик: удаление осталось одной записью истории.
    app.controller.undo().expect("отмена удаления проходит");
    assert!(app.document().clip(video_clip).is_some());
}

// Документ с двумя связанными парами: ролики встык на главной дорожке, голоса под ними.
//
// Такая раскладка проверяет сразу и связь, и магнит: хвост едет по главной дорожке, а его
// партнёр — по звуковой, и без переноса партнёра пары разошлись бы по времени.
fn two_linked_pairs_project() -> (Project, Vec<ClipId>, Vec<ClipId>) {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Видеодорожка становится главной: на ней два ролика.
    let video = project.add_track(TrackKind::Video, "V1");
    // Звуковая дорожка несёт голоса.
    let audio = project.add_track(TrackKind::Audio, "A1");
    // Материалы длятся дольше проекта.
    let video_source = project
        .add_media_source("Shot.mp4", MediaKind::Video, secs(30.0))
        .expect("источник теста добавляется");
    // Звуковой материал.
    let audio_source = project
        .add_media_source("Voice.wav", MediaKind::Audio, secs(30.0))
        .expect("источник теста добавляется");
    // Собираем две пары по две секунды встык.
    let mut videos = Vec::new();
    let mut voices = Vec::new();
    for index in 0..2 {
        // Начало пары на таймлайне.
        let start = index as f64 * 2.0;
        // Интервал пары: две секунды.
        let span = TimeRange::new(secs(start), secs(start + 2.0)).expect("интервал верен");
        // Ролик на главной дорожке.
        videos.push(
            project
                .add_clip(
                    video,
                    ClipSpec::media("Shot.mp4", video_source, span, Time::ZERO, Speed::NORMAL),
                )
                .expect("клип теста добавляется"),
        );
        // Голос под роликом.
        voices.push(
            project
                .add_clip(
                    audio,
                    ClipSpec::media("Voice.wav", audio_source, span, Time::ZERO, Speed::NORMAL)
                        .with_stream(MediaKind::Audio),
                )
                .expect("клип теста добавляется"),
        );
        // Связываем пару явной командой.
        project
            .link_clips(&[videos[index], voices[index]])
            .expect("пара связывается");
    }
    // Возвращаем документ и обе пары.
    (project, videos, voices)
}

// Проверяем приёмку магнита со связью: расширение края первой пары везёт вторую пару целиком.
//
// Клип хвоста на дорожке участника связи (голос второй пары) уезжает вместе с ним, поэтому
// обычная проверка края не должна его блокировать. Одна отмена возвращает обе пары.
#[test]
fn extending_the_first_pair_pushes_the_second_pair_and_undo_restores_everything() {
    // Документ с двумя связанными парами.
    let (project, videos, voices) = two_linked_pairs_project();
    // Запоминаем исходные диапазоны: после отмены они обязаны вернуться.
    let before: Vec<TimeRange> = videos
        .iter()
        .chain(voices.iter())
        .map(|clip| project.clip(*clip).expect("клип есть").timeline())
        .collect();
    // Собираем приложение: магнит включён по умолчанию.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Прилипание выключаем: проверяется магнит, а не притягивание к границам.
    app.state.timeline.toggle_snapping();
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки видеоклипов идут по времени: первый ролик и второй.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Пиксели на секунду считаются по плашке: ролик занимает две секунды.
    let pixels_per_second = chips[0].width() / 2.0;
    // Тянем правый край первого ролика вправо на секунду: он заходит на место второго.
    let press = Pos2::new(chips[0].max.x - 1.0, chips[0].center().y);
    let release = Pos2::new(press.x + pixels_per_second, chips[0].center().y);
    drag_from_to(&context, &mut app, press, release);
    // Читаем клипы после жеста.
    let first_video = app.document().clip(videos[0]).expect("ролик остался");
    let second_video = app
        .document()
        .clip(videos[1])
        .expect("второй ролик остался");
    let first_voice = app.document().clip(voices[0]).expect("голос остался");
    let second_voice = app
        .document()
        .clip(voices[1])
        .expect("второй голос остался");
    // Первый ролик вырос: жест дошёл до документа.
    assert!(
        first_video.end() > secs(2.0),
        "правый край не поехал: {:?}",
        first_video.timeline()
    );
    // Пара осталась выровненной: голос вырос ровно так же.
    assert_eq!(
        first_voice.timeline(),
        first_video.timeline(),
        "пара разошлась при расширении края"
    );
    // Второй ролик поехал встык за первым: хвост дорожки сдвинулся на ту же величину.
    assert_eq!(
        second_video.start(),
        first_video.end(),
        "хвост дорожки не сдвинулся на ту же величину"
    );
    // И его голос поехал вместе с ним: вторая пара тоже осталась выровненной.
    assert_eq!(
        second_voice.timeline(),
        second_video.timeline(),
        "вторая пара разошлась при сдвиге хвоста"
    );
    // Вся правка — одна запись истории: отмена возвращает все четыре клипа.
    app.controller.undo().expect("отмена проходит");
    let after: Vec<TimeRange> = videos
        .iter()
        .chain(voices.iter())
        .map(|clip| app.document().clip(*clip).expect("клип остался").timeline())
        .collect();
    assert_eq!(after, before, "отмена не восстановила обе пары");
    assert!(
        !app.controller.can_undo(),
        "правка записалась несколькими записями истории"
    );
}
