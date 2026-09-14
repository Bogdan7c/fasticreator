//! Режимы монтажа на настоящем кадре: прилипание, магнит и связь клипов.
//!
//! Эти тесты отвечают на вопрос приёмки шага: переключатели режимов имеют проверяемое действие.
//! Каждый сценарий повторяется дважды — с включённым и выключенным переключателем, — поэтому
//! разницу в результате нельзя объяснить ничем другим.
//!
//! Тесты идут тем же путём, что окно: панель → действие → документ. Плашки ищутся по фигурам
//! кадра, поэтому тест не знает про внутреннее устройство панели.

// Импортируем приложение под тестом.
use super::EditorApp;
// Импортируем помощники кадров: направляющая линия ищется по фигурам кадра.
use super::tests::{
    HEADLESS_WINDOW, collect_vertical_lines, pointer_events, raw_input, run_frame, run_frame_output,
};
// Импортируем помощники кадров: тесты идут тем же путём, что окно.
// Импортируем общие помощники жестов: жесты проверяются настоящими событиями egui.
use super::gesture_tests::{
    drag_from_to, project_with_two_clips, secs, video_chips, without_step_eleven_modes,
};
// Импортируем конфиг приложения: цвета плашек берутся из него.
use crate::config::AppConfig;
// Импортируем наборы данных: сценарий связи проверяется на наборе со связанной парой.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем устойчивый идентификатор дорожки.
use crate::model::ids::TrackId;
// Импортируем вид материала: тестовый документ добавляет источники.
use crate::model::media::MediaKind;
// Импортируем типы документа: тестовый документ собирается настоящими командами.
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};
use eframe::egui::{Context, Modifiers, Pos2, RawInput, Rect};

// Проверяем приёмку прилипания: границы клипа тянутся к цели, а отключение меняет результат.
//
// Один и тот же жест повторяется дважды: с прилипанием и без него. Магнит выключен в обоих
// случаях, поэтому разница в результате объясняется только прилипанием. Длительность проекта
// держит балластный клип в конце: масштаб вписывания не меняется по ходу жеста, поэтому
// перевод пикселей во время одинаков в обоих прогонах.
#[test]
fn snapping_pulls_the_clip_edge_and_turning_it_off_changes_the_result() {
    // Документ: ролик в начале главной дорожки, клип для переноса и балласт в конце.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя видеодорожка становится оверлейной: на ней клип, который тянут.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Средняя видеодорожка — главная: на ней ролик [0, 2).
    let main = project.add_track(TrackKind::Video, "V2");
    // Нижняя видеодорожка несёт балласт: он держит длительность проекта неизменной.
    let ballast = project.add_track(TrackKind::Video, "V3");
    // Источник длится столько, сколько занимают все клипы.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(60.0))
        .expect("источник теста добавляется");
    // Клип заданного интервала на заданной дорожке.
    let mut add = |track: TrackId, from: f64, to: f64| {
        project
            .add_clip(
                track,
                ClipSpec::media(
                    "Shot",
                    source,
                    TimeRange::new(secs(from), secs(to)).expect("интервал верен"),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется")
    };
    // Ролик занимает первые две секунды главной дорожки.
    add(main, 0.0, 2.0);
    // Клип оверлея стоит далеко от цели: его и тянем.
    let overlay_clip = add(overlay, 6.0, 8.0);
    // Балласт держит длительность проекта: масштаб вписывания не поедет во время жеста.
    add(ballast, 20.0, 24.0);
    // Собираем приложение: прилипание включено по умолчанию, магнит выключаем.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project.clone());
    app.state.timeline.toggle_main_magnet();
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Плашки видеоклипов идут по времени: ролик, клип для переноса, балласт.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 3, "кадр нарисовал не три плашки: {chips:?}");
    // Берутся за клип у его начала, а не за середину: смещение указателя тогда равно
    // смещению начала клипа, и цель можно задать точно.
    let grab_offset = 10.0;
    // Курсор ведут на конец ролика: начало клипа встанет туда же. Три точки промаха
    // дают разницу между прилипшим и неприлипшим положением.
    let release_x = chips[0].max.x + grab_offset + 3.0;
    // Тянем клип оверлея влево: цель — конец ролика на второй секунде.
    drag_from_to(
        &context,
        &mut app,
        Pos2::new(chips[1].min.x + grab_offset, chips[1].center().y),
        Pos2::new(release_x, chips[1].center().y),
    );
    // Начало клипа встало ровно на конец ролика: прилипание сработало.
    let snapped_start = app
        .document()
        .clip(overlay_clip)
        .expect("клип остался в документе")
        .start();
    assert_eq!(
        snapped_start,
        secs(2.0),
        "прилипание не притянуло начало клипа к цели"
    );
    // Тот же жест на документе без прилипания.
    let mut plain = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Прилипание и магнит выключены: жест ведёт себя как на шаге 10.
    without_step_eleven_modes(&mut plain);
    // Контекст нового окна: плашки прошлого кадра к нему не относятся.
    let plain_context = Context::default();
    // Плашки того же документа: геометрия совпадает с первым прогоном.
    let plain_chips = video_chips(&plain_context, &mut plain);
    assert_eq!(plain_chips.len(), 3, "кадр нарисовал не три плашки");
    // Тот же жест: та же точка нажатия и та же точка отпускания.
    drag_from_to(
        &plain_context,
        &mut plain,
        Pos2::new(
            plain_chips[1].min.x + grab_offset,
            plain_chips[1].center().y,
        ),
        Pos2::new(
            plain_chips[0].max.x + grab_offset + 3.0,
            plain_chips[1].center().y,
        ),
    );
    // Без прилипания начало клипа не совпадает с целью: переключатель действительно работает.
    let plain_start = plain
        .document()
        .clip(overlay_clip)
        .expect("клип остался в документе")
        .start();
    assert_ne!(
        plain_start,
        secs(2.0),
        "выключенное прилипание всё равно притянуло клип к цели"
    );
    // Промах без прилипания остался маленьким: разница объясняется только прилипанием.
    let miss = (plain_start.as_secs_f64() - 2.0).abs();
    assert!(
        miss < 0.1,
        "без прилипания клип встал далеко от цели: промах {miss} секунды"
    );
}

// Проверяем приёмку магнита: переезд клипа везёт следующий клип и полностью отменяется.
#[test]
fn main_track_magnet_pushes_the_next_clip_and_undo_restores_both() {
    // Два клипа вплотную: второй начинается там, где кончается первый.
    let (project, _track, first, second) = project_with_two_clips((0.0, 2.0), (2.0, 4.0));
    // Запоминаем, сколько дорожек было до жеста.
    let tracks_before = project.tracks().len();
    // Собираем приложение: магнит включён по умолчанию.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки обоих клипов идут по времени.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Тянем первый клип вправо, на место второго.
    drag_from_to(
        &context,
        &mut app,
        chips[0].center(),
        Pos2::new(chips[1].center().x, chips[1].center().y),
    );
    // Читаем начала обоих клипов после жеста.
    let first_start = app
        .document()
        .clip(first)
        .expect("первый клип остался")
        .start();
    let second_start = app
        .document()
        .clip(second)
        .expect("второй клип остался")
        .start();
    // Жест вёл клип на ширину второго клипа, то есть ровно на две секунды: положение сверяется
    // с ожидаемым, а не с «куда-нибудь вправо». Иначе неудачный предпросмотр, который остановился
    // на середине пути, прошёл бы проверку и коммит оставил бы клип не там, куда его вели.
    let expected = secs(2.0);
    // Точность ограничена переводом координат курсора в время: пиксели считаются во `f32`.
    let tolerance = secs(0.05);
    // Первый клип встал на место второго.
    assert!(
        (first_start.ticks() - expected.ticks()).abs() <= tolerance.ticks(),
        "клип встал не туда, куда его вели: {first_start:?}"
    );
    // Следующий клип поехал вместе с ним: взаимное расстояние сохранилось и он уехал на столько же.
    assert_eq!(
        second_start.ticks() - first_start.ticks(),
        secs(2.0).ticks(),
        "магнит не повёз следующий клип: {second_start:?}"
    );
    // Второй клип стоит там, куда его сдвинул магнит: своё место плюс тот же сдвиг.
    assert!(
        (second_start.ticks() - secs(4.0).ticks()).abs() <= tolerance.ticks(),
        "хвост не доехал до конца жеста: {second_start:?}"
    );
    // Магнит работает по той же дорожке: новая дорожка под клип не появилась.
    assert_eq!(
        app.document().tracks().len(),
        tracks_before,
        "магнит создал лишнюю дорожку"
    );
    // Весь переезд — одна запись истории: отмена возвращает оба клипа.
    app.controller.undo().expect("отмена проходит");
    assert_eq!(
        app.document().clip(first).map(|clip| clip.start()),
        Some(secs(0.0)),
        "отмена не вернула первый клип"
    );
    assert_eq!(
        app.document().clip(second).map(|clip| clip.start()),
        Some(secs(2.0)),
        "отмена не вернула второй клип"
    );
    // Второй отмены нет: магнит записался одной записью.
    assert!(
        !app.controller.can_undo(),
        "магнит записался несколькими записями истории"
    );
}

// Проверяем переключатель связи на обрезке: включённый обрезает пару, выключенный — один клип.
#[test]
fn linkage_toggle_changes_whether_trim_touches_the_pair() {
    // Документ набора смешанного типа: ролик и голос связаны явной меткой группы.
    let mut project = Fixture::load(FixtureId::MixedMedia).into_project();
    // Балластный клип в конце проекта уводит правый край ролика от кромки окна:
    // у кромки живёт зона изменения размера, и нажатие у края ушло бы туда, а не в обрезку.
    let ballast_track = project
        .tracks()
        .last()
        .map(|track| track.id())
        .expect("в наборе есть дорожки");
    // Источник балласта длится дольше проекта.
    let ballast_source = project
        .add_media_source("Ballast.wav", MediaKind::Audio, secs(40.0))
        .expect("источник теста добавляется");
    // Балласт занимает конец проекта и держит его длительность.
    project
        .add_clip(
            ballast_track,
            ClipSpec::media(
                "Ballast.wav",
                ballast_source,
                TimeRange::new(secs(20.0), secs(24.0)).expect("интервал верен"),
                Time::ZERO,
                Speed::NORMAL,
            )
            .with_stream(MediaKind::Audio),
        )
        .expect("балластный клип добавляется");
    // Клип видеодорожки и клип голоса: в наборе они связаны друг с другом.
    let video_clip = project.tracks()[2].clips()[0].id();
    let audio_clip = project.tracks()[3].clips()[0].id();
    // Длительность ролика набора: по ней считается шкала времени панели.
    let video_seconds = project.tracks()[2].clips()[0].duration().as_secs_f64();
    // Обрезаем правый край ролика при заданном положении переключателя связи.
    let trim_with_linkage = |linked: bool| {
        // Каждый прогон идёт по своему документу: правка не должна влиять на второй прогон.
        let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project.clone());
        // Прилипание и магнит выключены: проверяется связь, а не режимы правки.
        without_step_eleven_modes(&mut app);
        // Связь включается или выключается тем же переключателем, что и кнопка тулбара.
        if !linked {
            app.state.timeline.toggle_linked_tracks();
        }
        // Контекст один на все кадры прогона.
        let context = Context::default();
        // Первый кадр раскладывает панели: по нему считаются точки жеста.
        let chip = video_chips(&context, &mut app)
            .into_iter()
            .next()
            .expect("кадр нарисовал ролик");
        // Шкала времени: ролик занимает ровно свою длительность.
        let pixels_per_second = chip.width() / video_seconds as f32;
        // Тянем правый край влево примерно на секунду: край имеет приоритет над телом.
        let press = Pos2::new(chip.max.x - 1.0, chip.center().y);
        let release = Pos2::new(press.x - pixels_per_second, chip.center().y);
        drag_from_to(&context, &mut app, press, release);
        // Читаем длины обоих клипов пары после обрезки.
        (
            app.document()
                .clip(video_clip)
                .expect("ролик остался")
                .duration(),
            app.document()
                .clip(audio_clip)
                .expect("голос остался")
                .duration(),
        )
    };
    // Со связью обрезка касается обоих клипов пары.
    let (linked_video, linked_audio) = trim_with_linkage(true);
    // Без связи обрезается только клип, за край которого взялись.
    let (own_video, own_audio) = trim_with_linkage(false);
    // Ролик обрезался в обоих прогонах одинаково: разница объясняется только связью.
    assert_eq!(
        linked_video, own_video,
        "ролик обрезался по-разному: связь влияет не только на пару"
    );
    // Ролик действительно стал короче: жест дошёл до документа.
    assert!(
        linked_video < project.tracks()[2].clips()[0].duration(),
        "правый край не обрезался вовсе"
    );
    // Голос обрезался вместе с роликом: длины пары совпадают.
    assert_eq!(
        linked_audio, linked_video,
        "связанный голос отстал от ролика при обрезке"
    );
    // Без связи голос остался целым.
    assert_eq!(
        own_audio,
        project.tracks()[3].clips()[0].duration(),
        "выключенная связь всё равно обрезала второй клип пары"
    );
    // Невозможная правка не выполняется частично: ни один клип пары не меняется,
    // и записи истории не появляется.
    let mut refused = EditorApp::for_tests_with_project(AppConfig::default(), project.clone());
    // Прилипание и магнит выключены: проверяется отказ по материалу.
    without_step_eleven_modes(&mut refused);
    // Контекст прогона.
    let refused_context = Context::default();
    // Плашка ролика: его правый край тянется за конец материала.
    let refused_chip = video_chips(&refused_context, &mut refused)
        .into_iter()
        .next()
        .expect("кадр нарисовал ролик");
    // Пиксели на секунду считаются по длительности ролика.
    let refused_pixels = refused_chip.width() / video_seconds as f32;
    // Тянем правый край вправо, далеко за конец материала.
    drag_from_to(
        &refused_context,
        &mut refused,
        Pos2::new(refused_chip.max.x - 1.0, refused_chip.center().y),
        Pos2::new(
            refused_chip.max.x - 1.0 + refused_pixels,
            refused_chip.center().y,
        ),
    );
    // Документ не изменился: невозможная правка не выполняется частично.
    assert_eq!(
        refused
            .document()
            .clip(video_clip)
            .map(|clip| clip.duration()),
        Some(project.tracks()[2].clips()[0].duration()),
        "невозможная обрезка всё равно изменила ролик"
    );
    assert_eq!(
        refused
            .document()
            .clip(audio_clip)
            .map(|clip| clip.duration()),
        Some(project.tracks()[3].clips()[0].duration()),
        "невозможная обрезка всё равно изменила голос"
    );
    // И истории правок она не оставила: подтверждать нечего.
    assert!(
        !refused.controller.can_undo(),
        "невозможная обрезка записалась в историю"
    );
    // И документ целиком отменяется одной записью истории: правка пары — одно действие.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project.clone());
    // Прилипание и магнит выключены: проверяется связь.
    without_step_eleven_modes(&mut app);
    // Контекст прогона.
    let context = Context::default();
    // Кадр раскладки и плашка ролика.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал ролик");
    // Пиксели на секунду считаются по длительности ролика.
    let pixels_per_second = chip.width() / video_seconds as f32;
    // Обрезаем правый край ролика влево на секунду.
    let press = Pos2::new(chip.max.x - 1.0, chip.center().y);
    let release = Pos2::new(press.x - pixels_per_second, chip.center().y);
    drag_from_to(&context, &mut app, press, release);
    // Отмена возвращает пару к прежним длинам одной записью истории.
    app.controller.undo().expect("отмена обрезки проходит");
    assert_eq!(
        app.document().clip(video_clip).map(|clip| clip.duration()),
        Some(project.tracks()[2].clips()[0].duration()),
        "отмена не вернула длину ролика"
    );
    assert_eq!(
        app.document().clip(audio_clip).map(|clip| clip.duration()),
        Some(project.tracks()[3].clips()[0].duration()),
        "отмена не вернула длину голоса"
    );
    // Второй отмены нет: обрезка пары записалась одной записью.
    assert!(
        !app.controller.can_undo(),
        "обрезка пары записалась несколькими записями истории"
    );
}

// Проверяем, что прилипание показывает направляющую линию на месте цели.
//
// Линия — единственная видимая подсказка прилипания, поэтому она проверяется по фигурам кадра:
// цвет берётся из темы, координата сравнивается с координатой цели. Смотрим кадр самого движения:
// направляющая живёт ровно пока тянется жест.
#[test]
fn snapping_draws_a_guide_line_at_the_target() {
    // Документ: ролик в начале главной дорожки и клип для переноса на оверлейной дорожке.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя видеодорожка становится оверлейной: на ней клип, который тянут.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Нижняя видеодорожка — главная: на ней ролик [0, 2).
    let main = project.add_track(TrackKind::Video, "V2");
    // Источник длится столько, сколько занимают оба клипа.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(30.0))
        .expect("источник теста добавляется");
    // Ролик занимает первые две секунды главной дорожки.
    project
        .add_clip(
            main,
            ClipSpec::media(
                "Shot",
                source,
                TimeRange::new(secs(0.0), secs(2.0)).expect("интервал верен"),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("клип теста добавляется");
    // Второй клип стоит на оверлейной дорожке в конце проекта.
    project
        .add_clip(
            overlay,
            ClipSpec::media(
                "Shot",
                source,
                TimeRange::new(secs(6.0), secs(8.0)).expect("интервал верен"),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("клип теста добавляется");
    // Собираем приложение: прилипание включено, магнит выключаем.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Магнит не участвует: проверяется прилипание.
    app.state.timeline.toggle_main_magnet();
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Плашки обоих клипов: слева ролик, справа клип для переноса.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Берутся за клип у его начала: смещение указателя равно смещению начала клипа.
    let grab_offset = 10.0;
    // Нажатие начинает жест.
    run_frame(
        &context,
        &mut app,
        pointer_events(
            Pos2::new(chips[1].min.x + grab_offset, chips[1].center().y),
            true,
        ),
        1.0,
    );
    // Цель прилипания: конец ролика на второй секунде проекта.
    let target_x = chips[0].max.x;
    // Кадр движения: клип встаёт началом на конец ролика, и направляющая линия уже нарисована.
    let shapes = run_frame_output(
        &context,
        &mut app,
        raw_input(
            vec![eframe::egui::Event::PointerMoved(Pos2::new(
                target_x + grab_offset + 3.0,
                chips[1].center().y,
            ))],
            1.05,
        ),
    )
    .shapes;
    // Линия рисуется цветом границы клипа: цель — граница, а не плейхед.
    let mut lines = Vec::new();
    // Обходим фигуры кадра и собираем вертикальные отрезки этого цвета.
    for clipped in &shapes {
        collect_vertical_lines(&clipped.shape, app.config.theme.accent_teal, &mut lines);
    }
    // Направляющая линия стоит на конце ролика: там и есть цель прилипания.
    assert!(
        lines.iter().any(|line| (line.0 - target_x).abs() <= 1.0),
        "направляющей линии прилипания нет на месте цели: {lines:?}"
    );
    // Отпускание подтверждает жест.
    run_frame(
        &context,
        &mut app,
        pointer_events(
            Pos2::new(target_x + grab_offset + 3.0, chips[1].center().y),
            false,
        ),
        1.1,
    );
    // После жеста направляющей линии нет: она живёт только во время правки.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 1.2)).shapes;
    // Ищем линии того же цвета на месте цели.
    let mut lines = Vec::new();
    for clipped in &shapes {
        collect_vertical_lines(&clipped.shape, app.config.theme.accent_teal, &mut lines);
    }
    assert!(
        !lines.iter().any(|line| (line.0 - target_x).abs() <= 1.0),
        "направляющая линия осталась после жеста"
    );
}

// Проверяем, что во время жеста вид не пересчитывается: клип не едет сам по себе.
//
// В режиме вписывания масштаб зависит от длительности проекта, а перетаскивание её меняет.
// Без заморозки масштаба клип продолжал бы двигаться при неподвижном курсоре, а направляющая
// прилипания слетала бы на следующем кадре — это и есть «дрожание» результата.
#[test]
fn dragging_keeps_the_clip_still_when_the_pointer_stands_still() {
    // Документ: ролик в начале главной дорожки и клип на оверлейной дорожке.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя видеодорожка становится оверлейной.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Нижняя видеодорожка — главная: на ней ролик [0, 2).
    let main = project.add_track(TrackKind::Video, "V2");
    // Источник длится столько, сколько занимают оба клипа.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(30.0))
        .expect("источник теста добавляется");
    // Ролик занимает первые две секунды главной дорожки.
    project
        .add_clip(
            main,
            ClipSpec::media(
                "Shot",
                source,
                TimeRange::new(secs(0.0), secs(2.0)).expect("интервал верен"),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("клип теста добавляется");
    // Клип для переноса стоит на оверлейной дорожке.
    let moved = project
        .add_clip(
            overlay,
            ClipSpec::media(
                "Shot",
                source,
                TimeRange::new(secs(6.0), secs(8.0)).expect("интервал верен"),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .expect("клип теста добавляется");
    // Собираем приложение: прилипание включено, магнит выключаем.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Магнит не участвует: проверяется устойчивость вида.
    app.state.timeline.toggle_main_magnet();
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки обоих клипов: слева ролик, справа клип для переноса.
    let chips = video_chips(&context, &mut app);
    // Берутся за клип у его начала.
    let grab_offset = 10.0;
    // Нажатие начинает жест.
    run_frame(
        &context,
        &mut app,
        pointer_events(
            Pos2::new(chips[1].min.x + grab_offset, chips[1].center().y),
            true,
        ),
        1.0,
    );
    // Кадр движения: клип встаёт началом на конец ролика (прилипание срабатывает).
    run_frame(
        &context,
        &mut app,
        vec![eframe::egui::Event::PointerMoved(Pos2::new(
            chips[0].max.x + grab_offset + 3.0,
            chips[1].center().y,
        ))],
        1.05,
    );
    // Положение клипа после движения и направляющая прилипания.
    let after_move = app.document().clip(moved).expect("клип остался").start();
    let guide_after_move = app.state.timeline.snap_guide();
    // Кадр без ввода: курсор стоит на месте.
    run_frame(&context, &mut app, Vec::new(), 1.1);
    // Клип остался там же: вид не пересчитал себя под изменившуюся длительность проекта.
    assert_eq!(
        app.document().clip(moved).expect("клип остался").start(),
        after_move,
        "клип уехал сам по себе при неподвижном курсоре"
    );
    // Направляющая прилипания тоже осталась на месте: результат не дрожит.
    assert_eq!(
        app.state.timeline.snap_guide(),
        guide_after_move,
        "направляющая прилипания пропала без движения курсора"
    );
}

// Проверяем временное отключение прилипания клавишей Alt.
//
// Модификатор снимает прилипание только на время удержания: переключатель в состоянии остаётся
// включённым, а правка ведёт себя как без прилипания. Это ровно то, зачем модификатор и нужен —
// поставить клип точно мимо цели, не выключая режим кнопкой.
#[test]
fn alt_temporarily_disables_snapping_without_touching_the_toggle() {
    // Документ: ролик в начале главной дорожки, клип для переноса и балласт в конце.
    let mut project = Project::new(ProjectSettings::default());
    // Верхняя видеодорожка становится оверлейной.
    let overlay = project.add_track(TrackKind::Video, "V1");
    // Средняя видеодорожка — главная: на ней ролик [0, 2).
    let main = project.add_track(TrackKind::Video, "V2");
    // Нижняя видеодорожка несёт балласт: он держит длительность проекта неизменной,
    // поэтому перевод пикселей во время не зависит от хода жеста.
    let ballast = project.add_track(TrackKind::Video, "V3");
    // Источник длится столько, сколько занимают клипы.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(60.0))
        .expect("источник теста добавляется");
    // Собираем клип заданного интервала на заданной дорожке.
    let mut add = |track: TrackId, from: f64, to: f64| {
        project
            .add_clip(
                track,
                ClipSpec::media(
                    "Shot",
                    source,
                    TimeRange::new(secs(from), secs(to)).expect("интервал верен"),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .expect("клип теста добавляется")
    };
    // Ролик занимает первые две секунды главной дорожки.
    add(main, 0.0, 2.0);
    // Клип для переноса стоит на оверлейной дорожке.
    let moved = add(overlay, 6.0, 8.0);
    // Балласт держит длительность проекта.
    add(ballast, 20.0, 24.0);
    // Собираем приложение: прилипание включено, магнит выключаем.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Магнит не участвует: проверяется прилипание.
    app.state.timeline.toggle_main_magnet();
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки видеоклипов идут по времени: ролик, клип для переноса, балласт.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 3, "кадр нарисовал не три плашки: {chips:?}");
    // Берутся за клип у его начала.
    let grab_offset = 10.0;
    // Цель прилипания: конец ролика на второй секунде проекта.
    let target_x = chips[0].max.x;
    // Нажатие с зажатым Alt: прилипание снято на время удержания.
    let press = Pos2::new(chips[1].min.x + grab_offset, chips[1].center().y);
    let release = Pos2::new(target_x + grab_offset + 3.0, chips[1].center().y);
    // Ведём жест так же, как настоящая мышь: нажатие и несколько кадров движения.
    run_frame_with_alt(&context, &mut app, pointer_events_alt(press, true), 1.0);
    // Курсор идёт к точке отпускания за три шага: так egui видит перетаскивание, а не прыжок.
    for step in 1..=3 {
        // Доля пути между точками.
        let ratio = step as f32 / 3.0;
        // Промежуточная точка курсора.
        let at = Pos2::new(
            press.x + (release.x - press.x) * ratio,
            press.y + (release.y - press.y) * ratio,
        );
        // Кадр движения: только перемещение курсора, кнопка остаётся нажатой.
        run_frame_with_alt(
            &context,
            &mut app,
            vec![eframe::egui::Event::PointerMoved(at)],
            1.0 + 0.01 * step as f64,
        );
    }
    // Отпускание подтверждает жест.
    run_frame_with_alt(&context, &mut app, pointer_events_alt(release, false), 1.1);
    // Переключатель прилипания остался включённым: модификатор его не трогает.
    assert!(
        app.state.timeline.snapping,
        "модификатор выключил переключатель прилипания"
    );
    // А правка прошла без прилипания: начало клипа не совпало с целью.
    let start = app.document().clip(moved).expect("клип остался").start();
    assert_ne!(
        start,
        secs(2.0),
        "с зажатым Alt клип всё равно притянулся к цели"
    );
    // Промах остался маленьким: дело именно в прилипании, а не в другом месте.
    let miss = (start.as_secs_f64() - 2.0).abs();
    assert!(
        miss < 0.1,
        "клип встал далеко от цели: промах {miss} секунды"
    );
}

// Прогоняем кадр с зажатым Alt: модификатор приходит отдельным событием кадра.
//
// egui хранит состояние модификаторов между кадрами и меняет его по событию `ModifiersChanged`,
// поэтому «зажать Alt» — это отправить это событие; состояние держится до следующего такого же.
fn run_frame_with_alt(
    // Контекст окна: один на все кадры взаимодействия.
    context: &Context,
    // Приложение под тестом.
    app: &mut EditorApp,
    // События кадра: курсор и кнопка мыши.
    mut events: Vec<eframe::egui::Event>,
    // Время кадра.
    time: f64,
) {
    // Событие модификатора идёт первым: остальные события кадра его видят.
    events.insert(0, eframe::egui::Event::ModifiersChanged(Modifiers::ALT));
    // Экран как у окна теста, фокус у окна.
    let input = RawInput {
        // Экран совпадает со стартовым окном теста: раскладка панелей должна быть той же.
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, HEADLESS_WINDOW)),
        // Время кадра нужно egui для разбора клика и жестов.
        time: Some(time),
        // События ввода приходят от теста.
        events,
        // Фокус окна есть.
        focused: true,
        // Остальной ввод пуст.
        ..RawInput::default()
    };
    // Рисуем кадр тем же путём, что окно.
    let mut output = context.run_ui(input, |ui| app.compose(ui));
    // Текстуры шрифтов в тесте не загружаются: подтверждаем их, как требует egui.
    output.textures_delta.clear();
}

// Собираем события мыши: нажатие или отпускание в точке.
fn pointer_events_alt(
    // Точка курсора.
    at: Pos2,
    // Нажата ли кнопка.
    pressed: bool,
) -> Vec<eframe::egui::Event> {
    // Курсор встаёт в точку, затем нажимается или отпускается кнопка.
    vec![
        // Курсор встаёт в точку события.
        eframe::egui::Event::PointerMoved(at),
        // Кнопка мыши нажимается или отпускается.
        eframe::egui::Event::PointerButton {
            // Точка нажатия.
            pos: at,
            // Левая кнопка.
            button: eframe::egui::PointerButton::Primary,
            // Нажатие или отпускание.
            pressed,
            // Модификатор события: Alt зажат.
            modifiers: Modifiers::ALT,
        },
    ]
}
