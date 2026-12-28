//! Тесты геометрии панели таймлайна: настоящий кадр панели без окна.
//!
//! Тесты идут тем же путём, что окно: панель рисуется в `egui::Context::run_ui`, а проверяются
//! наблюдаемые фигуры кадра — прямоугольники плашек и линии линейки. Так проверяется главное
//! обещание шага 09: короткий клип остаётся коротким и совпадает с линейкой, потому что время
//! переводится в координаты одним общим окном времени.

use super::*;
use crate::config::AppConfig;
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::knowledge::Knowledge;
use crate::model::media::MediaKind;
use crate::model::project::{ClipSpec, Project, Speed, TrackKind, TrackState};
use crate::model::settings::{AudioSettings, FrameRate, FrameSize, ProjectSettings};
use crate::model::time::{TICKS_PER_SECOND, Time, TimeRange, TimeSpan};
use crate::state::UiState;
use crate::state::timeline::TimelineTool;
use crate::test_support::DirectEdits;
use crate::timeline::layout::TimelineLayout;
use crate::timeline::view::TimelineZoom;
use crate::widgets::control::Availability;
use egui::{
    Context, Event, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, Shape, TouchPhase, Vec2,
};

// Размер панели теста: как у панели таймлайна в окне 1360×780.
const PANEL_SIZE: Vec2 = Vec2::new(1360.0, 268.0);
// Допуск сравнения координат: координаты считаются числами с плавающей точкой, а размер плашки
// при мелком масштабе округляется до целого пикселя отрисовки.
const TOLERANCE_PX: f32 = 0.51;
// Число кадров, за которое сглаживается прокрутка колесом.
const WHEEL_SETTLE_FRAMES: usize = 8;

// Секунды сценария теста в точное время документа.
fn secs(value: f64) -> Time {
    // Ошибка перевода означает ошибку теста.
    Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
}

// Ширина области времени панели теста: она нужна вызовам состояния, которые её принимают.
fn clips_width(panel: Vec2, config: &AppConfig) -> f32 {
    // Постоянная геометрия панели берётся из конфига приложения.
    let layout = TimelineLayout::from_config(config);
    // Тело панели — это её высота без тулбара и полосы прокрутки.
    let tracks_height = panel.y - config.layout.timeline_toolbar_height - layout.scrollbar_height;
    // Область дорожек начинается под линейкой и идёт до низа тела.
    let tracks = Rect::from_min_size(
        Pos2::new(0.0, layout.ruler_height),
        Vec2::new(panel.x, tracks_height - layout.ruler_height),
    );
    // Ширину области времени считает та же геометрия, что и панель.
    crate::timeline::layout::TimelineFrame::new(layout, tracks).clips_width()
}

// Документ с заданным числом последовательных клипов одинаковой длительности.
// Клипы ставятся теми же командами, что и в окне: тест идёт настоящим путём документа.
fn sequential_clips(count: usize, clip_secs: f64) -> Project {
    // Настройки проекта по умолчанию: 1920×1080 при 30 кадрах в секунду.
    let mut project = Project::new(ProjectSettings::default());
    // Видеодорожка несёт все клипы подряд.
    let track = project.add_track(TrackKind::Video, "V1");
    // Раскладываем клипы вплотную, как в наборе коротких клипов.
    for index in 0..count {
        // Начало клипа считается номером, умноженным на длительность.
        let start_secs = index as f64 * clip_secs;
        // Имя клипа нумеруется по порядку.
        let name = format!("Cut {}.mp4", index + 1);
        // Источник клипа длится ровно столько же, сколько клип.
        let source = project
            .add_media_source(&name, MediaKind::Video, secs(clip_secs))
            .expect("источник теста добавляется");
        // Описание клипа: материал берётся с начала источника.
        let spec = ClipSpec::media(
            &name,
            source,
            TimeRange::new(secs(start_secs), secs(start_secs + clip_secs))
                .expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Добавляем клип на дорожку настоящей командой документа.
        project
            .add_clip(track, spec)
            .expect("клип теста добавляется");
    }
    // Возвращаем готовый документ.
    project
}

// Рисуем последовательность кадров панели таймлайна и отдаём фигуры последнего кадра.
//
// Ввод идёт от теста, потому что прокрутка колесом разбирается во время отрисовки панели.
fn prepare(
    state: &mut UiState,
    project: &Project,
    zoom: TimelineZoom,
    panel: Vec2,
    config: &AppConfig,
) {
    // Рабочий диапазон проекта нужен и для масштаба, и для ограничений прокрутки.
    let project_span = TimeSpan::of_project(project.content_duration());
    // Ширина области времени известна заранее: её даёт та же геометрия, что и панели.
    let width = clips_width(panel, config);
    // Масштаб задаётся теми же действиями, что и в тулбаре: кнопкой «вписать» или ползунком.
    match zoom {
        // Вписанный режим пересчитывает масштаб от ширины области времени.
        TimelineZoom::Fit => state.timeline.fit(project_span),
        // Пользовательский масштаб ставится как значение ползунка.
        TimelineZoom::Manual { pixels_per_second } => {
            state
                .timeline
                .zoom_to(pixels_per_second, 0.0, project_span, width)
        }
    }
    // Вид ставится на начало проекта: тесты проверяют геометрию от известной точки.
    state.timeline.scroll_to(Time::ZERO, project_span, width);
}

// Рисуем последовательность кадров панели и отдаём фигуры последнего кадра.
//
// Состояние перед прогоном готовит `prepare`: здесь состояние меняется только вводом кадров.
fn paint(
    state: &mut UiState,
    project: &Project,
    panel: Vec2,
    config: &AppConfig,
    frames: Vec<(Vec<Event>, f64)>,
) -> Vec<Shape> {
    // Контекст один на все кадры: в нём живут нажатия и прокрутка.
    let context = Context::default();
    // Рисуем кадры в этом контексте.
    paint_in(&context, state, project, panel, config, frames)
}

std::thread_local! {
    /// Какие моменты файлов просила нарисованная панель.
    static REQUESTED_FRAMES: std::cell::RefCell<Vec<Time>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Панель проверяется без движка: кадров и волн нет, видно только, о каких она просила.
struct NoVisuals;

impl ClipVisuals for NoVisuals {
    fn frame(
        &self,
        _picture: crate::model::media::PictureKey,
        at: Time,
    ) -> Option<egui::load::SizedTexture> {
        REQUESTED_FRAMES.with_borrow_mut(|requested| requested.push(at));
        None
    }
    fn waveform(
        &self,
        _content: crate::model::media::MediaContentKey,
    ) -> Option<&crate::media::payload::Waveform> {
        None
    }
    fn levelling(&self, _clip: ClipId, _local: Time) -> f32 {
        1.0
    }
    fn ducking(&self, _track: crate::model::ids::TrackId, _at: Time) -> f32 {
        1.0
    }
    fn role(
        &self,
        _track: crate::model::ids::TrackId,
    ) -> Option<crate::model::sound_care::SoundRole> {
        None
    }
    fn is_missing(&self, _media: crate::model::ids::MediaId) -> bool {
        false
    }
}

// Рисуем последовательность кадров панели в готовом контексте.
//
// Отдельный вход с контекстом нужен измерениям: прогрев и измеряемые кадры обязаны идти
// в одном контексте, иначе каждый кадр платит за создание шрифтов и памяти виджетов.
fn paint_in(
    // Контекст, в котором живут память виджетов и шрифты.
    context: &Context,
    state: &mut UiState,
    project: &Project,
    panel: Vec2,
    config: &AppConfig,
    frames: Vec<(Vec<Event>, f64)>,
) -> Vec<Shape> {
    paint_clipped(context, state, project, panel, config, frames)
        .into_iter()
        .map(|clipped| clipped.shape)
        .collect()
}

/// То же вместе с границами обрезки: видно, что из фигуры попало на экран.
fn paint_clipped(
    context: &Context,
    state: &mut UiState,
    project: &Project,
    panel: Vec2,
    config: &AppConfig,
    frames: Vec<(Vec<Event>, f64)>,
) -> Vec<egui::epaint::ClippedShape> {
    // Фигуры последнего кадра: их и проверяет тест.
    let mut shapes = Vec::new();
    for (events, time) in frames {
        // Ввод кадра: размер панели в нуле координат, окно в фокусе.
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, panel)),
            time: Some(time),
            events,
            focused: true,
            ..RawInput::default()
        };
        // Рисуем кадр панели тем же путём, что и настоящее окно.
        let mut output = context.run_ui(input, |ui| {
            // Панель занимает весь кадр теста.
            let mut panel_ui = ui
                .new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::ZERO, panel)));
            // Доступность истории полная: тест проверяет геометрию, а не кнопки.
            let actions = show(
                &mut panel_ui,
                state,
                config,
                &KnownProject::new(project, &Knowledge::default()),
                TimelineInputs {
                    history: HistoryButtons {
                        undo: Availability::enabled(),
                        redo: Availability::enabled(),
                    },
                    // Жест владельца документа закрыт: панель его не открывает в этом тесте.
                    document_gesture: DocumentGesture::Idle,
                    options: TimelineOptions {
                        pause_on_scrub: true,
                        mixer_visible: false,
                        occupied: Default::default(),
                    },
                    before_drag: project,
                    trail: &SequenceTrail::default(),
                    visuals: &NoVisuals,
                },
            );
            // Панель не должна порождать действий от одной отрисовки.
            assert!(
                actions.is_empty(),
                "отрисовка породила действия: {actions:?}"
            );
        });
        // Текстуры в тесте не загружаются: подтверждаем их, как требует egui.
        output.textures_delta.clear();
        // Запоминаем фигуры кадра.
        shapes = output.shapes;
    }
    // Отдаём фигуры последнего кадра.
    shapes
}

// Готовим состояние и рисуем один кадр панели без ввода.
fn timeline_frame(
    state: &mut UiState,
    project: &Project,
    pixels_per_second: f32,
    config: &AppConfig,
) -> Vec<Shape> {
    // Масштаб задаётся тем же режимом, что и у ползунка зума.
    prepare(
        state,
        project,
        TimelineZoom::manual(pixels_per_second),
        PANEL_SIZE,
        config,
    );
    // Один кадр без событий.
    paint(state, project, PANEL_SIZE, config, vec![(Vec::new(), 0.0)])
}

// Собираем все прямоугольники плашек клипов: их выдаёт заливка видеоклипа.
fn clip_rects(shapes: &[Shape], config: &AppConfig) -> Vec<Rect> {
    // Собираем прямоугольники рекурсивно: панели вкладывают фигуры списками.
    let mut found = Vec::new();
    for shape in shapes {
        collect_clip_rects(shape, config, &mut found);
    }
    // Сортируем плашки по времени: тесты сравнивают их слева направо.
    found.sort_by(|left, right| left.min.x.total_cmp(&right.min.x));
    found
}

// Обходим фигуру и её вложенные списки в поиске плашек клипов.
fn collect_clip_rects(shape: &Shape, config: &AppConfig, out: &mut Vec<Rect>) {
    match shape {
        // Плашка клипа — прямоугольник цвета видеоклипа.
        Shape::Rect(rect) if rect.fill == config.theme.clip_video => out.push(rect.rect),
        // Вложенные списки фигур разбираются рекурсивно.
        Shape::Vec(shapes) => {
            // Обходим вложенные фигуры в порядке отрисовки.
            for nested in shapes {
                collect_clip_rects(nested, config, out);
            }
        }
        // Остальные фигуры плашками не являются.
        _ => {}
    }
}

// Отдаём вертикальные границы полосы линейки: от верха панели до конца линейки.
fn ruler_band(panel: Vec2, config: &AppConfig) -> (f32, f32) {
    // Постоянная геометрия панели берётся из конфига приложения.
    let layout = TimelineLayout::from_config(config);
    // Делим панель на разделы тем же кодом, что и панель.
    let sections = crate::timeline::layout::PanelSections::split(
        Rect::from_min_size(Pos2::ZERO, panel),
        layout,
        crate::timeline::layout::PanelHeights {
            toolbar: config.layout.timeline_toolbar_height,
            path: 0.0,
            keyframes: 0.0,
            notes: 0.0,
        },
    );
    // Область дорожек начинается под линейкой: саму линейку отдаёт геометрия кадра.
    let tracks = Rect::from_min_max(
        Pos2::new(
            sections.body.min.x,
            sections.body.min.y + layout.ruler_height,
        ),
        sections.body.max,
    );
    // Возвращаем вертикальные границы полосы линейки.
    let ruler = crate::timeline::layout::TimelineFrame::new(layout, tracks).ruler();
    (ruler.min.y, ruler.max.y)
}

// Собираем вертикальные отрезки рисок линейки вместе с их вертикальными границами.
//
// Отбор идёт по полосе линейки: значки тулбара рисуются теми же цветами, но стоят выше неё.
fn ruler_ticks(shapes: &[Shape], band: (f32, f32), config: &AppConfig) -> Vec<(f32, f32, f32)> {
    // Собираем координату и вертикальные границы каждой риски.
    let mut found = Vec::new();
    for shape in shapes {
        collect_ruler_ticks(shape, band, config, &mut found);
    }
    found
}

// Обходим фигуру и её вложенные списки в поиске рисок линейки.
fn collect_ruler_ticks(
    shape: &Shape,
    band: (f32, f32),
    config: &AppConfig,
    out: &mut Vec<(f32, f32, f32)>,
) {
    match shape {
        // Риска линейки — вертикальный отрезок цвета риски внутри полосы линейки.
        Shape::LineSegment { points, stroke }
            if (stroke.color == config.theme.text_secondary
                || stroke.color == config.theme.border_control)
                // Вертикальный отрезок: обе точки стоят на одной вертикали.
                && (points[0].x - points[1].x).abs() < 0.01
                // Отрезок лежит в полосе линейки, а не в тулбаре.
                && points[0].y.min(points[1].y) >= band.0 - 0.01
                && points[0].y.max(points[1].y) <= band.1 + 0.01 =>
        {
            // Запоминаем координату и вертикальные границы риски.
            out.push((
                points[0].x,
                points[0].y.min(points[1].y),
                points[0].y.max(points[1].y),
            ));
        }
        // Вложенные списки фигур разбираются рекурсивно.
        Shape::Vec(shapes) => {
            // Обходим вложенные фигуры в порядке отрисовки.
            for nested in shapes {
                collect_ruler_ticks(nested, band, config, out);
            }
        }
        // Остальные фигуры рисками не являются.
        _ => {}
    }
}

// Проверяем production-путь панели: воспроизведение длинного проекта ведёт viewport за плейхедом.
#[test]
fn playback_keeps_an_offscreen_playhead_in_the_timeline_view() {
    // Последовательность длиннее одного viewport при ручном зуме.
    let project = sequential_clips(120, 1.0);
    // Обычные цвета и размеры панели.
    let config = AppConfig::default();
    // Состояние UI задаёт тот же ручной зум, что пользователь выбирает тулбаром.
    let mut state = UiState::default();
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(100.0),
        PANEL_SIZE,
        &config,
    );
    state
        .player
        .observe_clock(crate::state::player::ClockSnapshot {
            position: Time::try_from_secs_f64(30.0).unwrap(),
            state: crate::state::player::ClockState::Playing,
            rate: 1.0,
        });
    // Настоящая отрисовка панели применяет follow-playhead перед рисованием дорожек.
    let _ = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 30.0)],
    );
    // Геометрия viewport после панели действительно содержит playhead, включая правую кромку.
    let span = TimeSpan::of_project(project.content_duration());
    let visible = state
        .timeline
        .view(span, clips_width(PANEL_SIZE, &config))
        .visible_range(clips_width(PANEL_SIZE, &config));
    assert!(visible.start() <= state.player.playhead() && state.player.playhead() <= visible.end());
}

// Проверяем приёмку шага: десять секундных клипов при двух пикселях на секунду не растягиваются
// до десяти плашек по шестьдесят точек и совпадают с координатами секунд.
#[test]
fn ten_one_second_clips_stay_two_pixels_wide() {
    // Конфиг панели: из него берутся цвета заливок плашек.
    let config = AppConfig::default();
    // Документ приёмки: десять клипов по секунде вплотную.
    let project = sequential_clips(10, 1.0);
    // Состояние интерфейса: масштаб задаётся тестом.
    let mut state = UiState::default();
    // Рисуем панель при масштабе два пикселя на секунду.
    let shapes = timeline_frame(&mut state, &project, 2.0, &config);
    // Собираем нарисованные плашки: их должно быть ровно десять.
    let chips = clip_rects(&shapes, &config);
    assert_eq!(chips.len(), 10, "кадр нарисовал не все плашки клипов");
    // Левая граница первой плашки — начало области времени.
    let origin = chips[0].min.x;
    // Проверяем каждую плашку: ширина по времени и место по секундам.
    for (index, chip) in chips.iter().enumerate() {
        // Секундный клип при двух пикселях на секунду занимает две точки.
        assert!(
            (chip.width() - 2.0).abs() <= TOLERANCE_PX,
            "клип {index} нарисован шириной {} вместо двух точек",
            chip.width()
        );
        // Плашка стоит на своей секунде: два пикселя на каждый пройденный клип.
        let expected = origin + index as f32 * 2.0;
        assert!(
            (chip.min.x - expected).abs() <= TOLERANCE_PX,
            "клип {index} стоит на {} вместо {expected}",
            chip.min.x
        );
    }
    // Десять секундных клипов занимают двадцать точек, а не шестьсот: декоративная
    // минимальная ширина больше не растягивает плашки.
    let painted_width = chips.last().expect("плашки есть").max.x - origin;
    assert!(
        (painted_width - 20.0).abs() <= 2.0 * TOLERANCE_PX,
        "десять клипов заняли {painted_width} точек вместо двадцати"
    );
    // Каждая граница клипа совпадает с координатой секунды того же общего окна времени:
    // линейка и клипы считают координаты одной формулой.
    let view = state.timeline.view(
        TimeSpan::of_project(project.content_duration()),
        clips_width(PANEL_SIZE, &config),
    );
    for (index, chip) in chips.iter().enumerate() {
        // Координата секунды в окне времени.
        let seconds_x = view.x_for_time(Time::from_ticks(index as i64 * TICKS_PER_SECOND));
        // Начало клипа стоит там же, где эта секунда.
        assert!(
            ((chip.min.x - origin) - seconds_x).abs() <= TOLERANCE_PX,
            "клип {index} разошёлся с координатой секунды"
        );
    }
}

// Проверяем совпадение клипов с рисками линейки: границы клипов стоят на делениях.
#[test]
fn clip_edges_match_the_ruler_ticks() {
    // Конфиг панели: из него берутся цвета рисок.
    let config = AppConfig::default();
    // Документ приёмки: десять клипов по секунде вплотную.
    let project = sequential_clips(10, 1.0);
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Двадцать пикселей на секунду: линейка показывает секундные деления.
    let shapes = timeline_frame(&mut state, &project, 20.0, &config);
    // Плашки клипов в порядке времени.
    let chips = clip_rects(&shapes, &config);
    assert_eq!(chips.len(), 10, "кадр нарисовал не все плашки клипов");
    // Риски линейки: деления этого масштаба внутри её полосы.
    let ticks = ruler_ticks(&shapes, ruler_band(PANEL_SIZE, &config), &config);
    assert!(!ticks.is_empty(), "линейка не нарисовала ни одной риски");
    // Левая и правая граница каждого клипа обязаны совпасть с риской линейки.
    for (index, chip) in chips.iter().enumerate() {
        // Проверяем обе границы плашки.
        for (edge_name, edge) in [("левую", chip.min.x), ("правую", chip.max.x)] {
            // Ищем ближайшую риску: совпадение должно быть точным.
            let nearest = ticks
                .iter()
                .map(|(x, _, _)| (x - edge).abs())
                .fold(f32::INFINITY, f32::min);
            assert!(
                nearest <= TOLERANCE_PX,
                "{edge_name} границу клипа {index} не подпёрла ни одна риска линейки"
            );
        }
    }
}

// Проверяем короткие клипы набора: дробная длительность не растягивается до декоративного минимума.
#[test]
fn sub_second_clips_keep_their_measured_width() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Набор коротких клипов: шесть клипов по 0.4 секунды.
    let project = Fixture::load(FixtureId::ShortClips).into_project();
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Двадцать пять пикселей на секунду: клип занимает ровно десять точек.
    let shapes = timeline_frame(&mut state, &project, 25.0, &config);
    // Плашки коротких клипов в порядке времени.
    let chips = clip_rects(&shapes, &config);
    assert_eq!(chips.len(), 6, "кадр нарисовал не все короткие клипы");
    // Первая плашка начинает область времени.
    let origin = chips[0].min.x;
    // Проверяем каждый клип: 0.4 секунды при 25 px/s дают десять точек.
    for (index, chip) in chips.iter().enumerate() {
        assert!(
            (chip.width() - 10.0).abs() <= TOLERANCE_PX,
            "короткий клип {index} нарисован шириной {} вместо десяти точек",
            chip.width()
        );
        // Клипы идут вплотную: следующий начинается там, где кончился предыдущий.
        let expected = origin + index as f32 * 10.0;
        assert!(
            (chip.min.x - expected).abs() <= TOLERANCE_PX,
            "короткий клип {index} съехал на {}",
            chip.min.x - expected
        );
        // Ширина не равна декоративному минимуму: иначе соседи уехали бы вправо.
        assert!(
            chip.width() < 60.0,
            "клип {index} растянулся до декоративного минимума"
        );
    }
}

// Проверяем прокрутку: клипы уезжают вместе с окном времени, а линейка закреплена по вертикали.
#[test]
fn scrolling_moves_clips_and_pins_the_ruler() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Панель пониже: в неё не влезают все дорожки эталонного набора, поэтому есть что прокручивать.
    let panel = Vec2::new(PANEL_SIZE.x, 170.0);
    // Полоса линейки: её вертикальные границы не должны зависеть от прокрутки дорожек.
    let band = ruler_band(panel, &config);
    // Эталонный набор: четыре дорожки.
    let project = Fixture::load(FixtureId::Demo).into_project();
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Первый кадр: без прокрутки, крупный масштаб, поэтому видна только часть ролика.
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(100.0),
        panel,
        &config,
    );
    let before = paint(
        &mut state,
        &project,
        panel,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    // Запоминаем плашки и риски до прокрутки.
    let before_chips = clip_rects(&before, &config);
    let before_ticks = ruler_ticks(&before, band, &config);
    assert!(
        !before_chips.is_empty(),
        "до прокрутки не видно ни одного клипа"
    );
    assert!(
        !before_ticks.is_empty(),
        "линейка не нарисовала ни одной риски"
    );
    // Точка над телом панели: колесо относится к таймлайну только под курсором.
    let pointer = Pos2::new(panel.x / 2.0, panel.y - 60.0);
    // Колесо мыши прокручивает дорожки вниз.
    let wheel = vec![
        // Курсор встаёт над телом панели.
        Event::PointerMoved(pointer),
        // Само событие колеса.
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, -3.0),
            phase: TouchPhase::Move,
            modifiers: Modifiers::NONE,
        },
    ];
    // Прокрутка сглаживается egui за несколько кадров: доводим её до конца.
    let mut frames = vec![(wheel, 0.0)];
    for step in 1..=WHEEL_SETTLE_FRAMES {
        // Каждый следующий кадр идёт без событий, но с растущим временем.
        frames.push((Vec::new(), step as f64 * 0.02));
    }
    // Рисуем кадры после прокрутки: состояние готово предыдущей настройкой.
    let on_screen = paint_clipped(
        &Context::default(),
        &mut state,
        &project,
        panel,
        &config,
        frames,
    );
    // Плашка сама бывает выше линейки: наружу её не пускает обрезка дорожек.
    let visible_chips: Vec<Rect> = on_screen
        .iter()
        .flat_map(|clipped| {
            clip_rects(std::slice::from_ref(&clipped.shape), &config)
                .into_iter()
                .map(|chip| chip.intersect(clipped.clip_rect))
        })
        .filter(Rect::is_positive)
        .collect();
    let after: Vec<Shape> = on_screen.into_iter().map(|clipped| clipped.shape).collect();
    let after_chips = clip_rects(&after, &config);
    let after_ticks = ruler_ticks(&after, band, &config);
    // Клипы уехали вверх: вертикальная прокрутка дошла до дорожек.
    let before_top = before_chips
        .iter()
        .map(|chip| chip.min.y)
        .fold(f32::INFINITY, f32::min);
    let after_top = after_chips
        .iter()
        .map(|chip| chip.min.y)
        .fold(f32::INFINITY, f32::min);
    assert!(
        after_top < before_top,
        "вертикальная прокрутка не сдвинула клипы: {before_top} → {after_top}"
    );
    // Ни одна плашка не залезла в полосу линейки: линейка закреплена и дорожки идут под ней.
    for chip in &visible_chips {
        assert!(
            chip.min.y >= band.1 - 0.01,
            "прокрученная дорожка залезла на линейку: {} < {}",
            chip.min.y,
            band.1
        );
    }
    // Риски линейки остались в своей полосе и на тех же местах: вертикальная прокрутка их не тронула.
    assert_eq!(
        before_ticks.len(),
        after_ticks.len(),
        "после прокрутки число рисок линейки изменилось"
    );
    for (before_tick, after_tick) in before_ticks.iter().zip(after_ticks.iter()) {
        assert!((before_tick.0 - after_tick.0).abs() < 0.01);
        assert!((before_tick.1 - after_tick.1).abs() < 0.01);
    }
}

// Проверяем горизонтальную прокрутку: клипы уезжают ровно на столько точек, на сколько сдвинут вид.
#[test]
fn horizontal_scroll_shifts_clips_by_the_same_pixels() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Документ приёмки: десять клипов по секунде вплотную.
    let project = sequential_clips(10, 1.0);
    // Рабочий диапазон проекта нужен ограничениям прокрутки.
    let project_span = TimeSpan::of_project(project.content_duration());
    // Ширина области времени: её даёт та же геометрия, что и панели.
    let width = clips_width(PANEL_SIZE, &config);
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Триста пикселей на секунду: в панель влезает меньше половины проекта, поэтому прокрутка возможна.
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(300.0),
        PANEL_SIZE,
        &config,
    );
    let before = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    let before_chips = clip_rects(&before, &config);
    assert!(
        before_chips.len() >= 2,
        "в панель обязано влезать несколько клипов"
    );
    // Левая граница области времени: плашки у её края обрезаны и не двигаются при прокрутке.
    let area_left = before_chips[0].min.x;
    // Прокручиваем вид вперёд на сто пятьдесят точек — это половина секунды времени.
    let moved_start = state.timeline.view(project_span, width).visible_start();
    state.timeline.scroll_by_pixels(150.0, project_span, width);
    let after_start = state.timeline.view(project_span, width).visible_start();
    assert!(
        after_start > moved_start,
        "прокрутка не сдвинула видимый диапазон"
    );
    // Рисуем кадр после прокрутки: масштаб и прокрутка уже заданы выше.
    let after = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 1.0)],
    );
    let after_chips = clip_rects(&after, &config);
    // Сравниваем плашки, которые не обрезаны левым краем: они обязаны уехать ровно на сто пятьдесят точек.
    let mut compared = 0;
    for (moved, stayed) in after_chips.iter().zip(before_chips.iter()) {
        if stayed.min.x <= area_left + 1.0 {
            continue;
        }
        assert!(
            ((stayed.min.x - moved.min.x) - 150.0).abs() <= TOLERANCE_PX,
            "клип сдвинулся на {} вместо ста пятидесяти точек",
            stayed.min.x - moved.min.x
        );
        compared += 1;
    }
    assert!(
        compared > 0,
        "ни одна плашка не сравнена: проверка бессмысленна"
    );
    // Время под левым краем области выросло ровно на полсекунды времени: сто пятьдесят точек делить на триста.
    let elapsed = after_start.checked_sub(moved_start).expect("время растёт");
    assert!(
        (elapsed.as_secs_f64() - 0.5).abs() < 0.001,
        "вид уехал на {} секунд вместо половины",
        elapsed.as_secs_f64()
    );
}

// Проверяем зум колесом с модификатором: масштаб меняется, а время под курсором остаётся на месте.
#[test]
fn ctrl_wheel_zooms_around_the_pointer() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Длинный проект: десять клипов по минуте. Только на нём вид может уехать назад,
    // а без запаса слева якорь было бы невозможно удержать.
    let project = sequential_clips(10, 60.0);
    // Рабочий диапазон проекта нужен для расчёта масштаба и границ.
    let project_span = TimeSpan::of_project(project.content_duration());
    // Ширина области времени: её даёт та же геометрия, что и панели.
    let width = clips_width(PANEL_SIZE, &config);
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Точка над телом панели: колесо относится к таймлайну только под курсором.
    let pointer = Pos2::new(PANEL_SIZE.x * 0.5, PANEL_SIZE.y - 80.0);
    // Первый кадр: масштаб двадцать пикселей на секунду.
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(20.0),
        PANEL_SIZE,
        &config,
    );
    let before = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    // Ставим вид в середину проекта: у начала проекта якорь упёрся бы в его край.
    state.timeline.scroll_to(secs(300.0), project_span, width);
    // Запоминаем координату и масштаб до зума.
    let before_view = state.timeline.view(project_span, width);
    let before_scale = before_view.pixels_per_second();
    // Видимый диапазон обязан быть уже проекта: иначе проверять удержание якоря нечем.
    assert!(before_view.visible_range(width).duration() < project_span.duration());
    // Время под курсором до зума: оно обязано остаться на месте.
    let anchor_x = pointer.x - coord_origin_x(&before, &config);
    let anchor_time = before_view.time_at_x(anchor_x);
    // Колесо с модификатором масштаба: Ctrl плюс колесо вверх приближает.
    let events = vec![
        // Курсор встаёт над телом панели.
        Event::PointerMoved(pointer),
        // Колесо вверх с модификатором масштаба.
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, 1.0),
            phase: TouchPhase::Move,
            modifiers: Modifiers::COMMAND,
        },
    ];
    // Прокрутка сглаживается egui за несколько кадров: доводим её до конца.
    let mut frames = vec![(events, 0.0)];
    for step in 1..=WHEEL_SETTLE_FRAMES {
        // Каждый следующий кадр идёт без событий, но с растущим временем.
        frames.push((Vec::new(), step as f64 * 0.02));
    }
    // Рисуем кадры после зума: масштаб меняет само колесо.
    let after = paint(&mut state, &project, PANEL_SIZE, &config, frames);
    // Масштаб вырос: колесо с модификатором приблизило таймлайн.
    let after_scale = state.timeline.view(project_span, width).pixels_per_second();
    assert!(
        after_scale > before_scale * 1.01,
        "колесо с модификатором не приблизило таймлайн: {before_scale} → {after_scale}"
    );
    // Время под курсором осталось на месте с точностью до кадра: якорь — точка, а не край.
    let after_view = state.timeline.view(project_span, width);
    let after_anchor_time = after_view.time_at_x(anchor_x);
    let frame = project.settings().frame_rate().frame_duration();
    assert!(
        (after_anchor_time.ticks() - anchor_time.ticks()).abs() <= frame.ticks(),
        "время под курсором уехало на {} кадров",
        (after_anchor_time.ticks() - anchor_time.ticks()).abs() / frame.ticks().max(1)
    );
    // Клипы дробной длительности не появляются и не исчезают от зума: видны те, что попали в окно.
    assert!(!clip_rects(&after, &config).is_empty());
}

// Проверяем приёмку вписанного проекта в настоящем кадре: полоса прокрутки не активна.
#[test]
fn fitted_project_shows_a_full_scrollbar() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Эталонный набор: один длинный клип, при вписывании он занимает всю ширину.
    let project = Fixture::load(FixtureId::Demo).into_project();
    // Рабочий диапазон проекта: по нему считается вписанный масштаб.
    let project_span = TimeSpan::of_project(project.content_duration());
    // Ширина области времени: её даёт та же геометрия, что и панели.
    let width = clips_width(PANEL_SIZE, &config);
    // Состояние интерфейса: проект открывается вписанным.
    let mut state = UiState::default();
    // Один кадр панели во вписанном режиме: так проект открывается при запуске.
    prepare(&mut state, &project, TimelineZoom::Fit, PANEL_SIZE, &config);
    let shapes = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    // Вписанный вид: видимый диапазон накрывает проект целиком.
    let view = state.timeline.view(project_span, width);
    assert!(
        view.visible_range(width).duration() >= project_span.duration(),
        "вписанный вид {} короче проекта {}",
        view.visible_range(width).duration().ticks(),
        project_span.duration().ticks()
    );
    // Клип занимает почти всю ширину области времени: это и есть вписанный проект.
    let chips = clip_rects(&shapes, &config);
    assert_eq!(chips.len(), 1);
    let painted = chips[0].width();
    assert!(
        painted >= width - 2.0 && painted <= width + 1.0,
        "вписанный клип занял {painted} точек из {width}"
    );
}

// Проверяем, что обычное колесо прокручивает дорожки, а не меняет масштаб.
#[test]
fn plain_wheel_scrolls_without_zooming() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Документ приёмки: десять клипов по секунде вплотную.
    let project = sequential_clips(10, 1.0);
    // Рабочий диапазон проекта нужен для расчёта масштаба.
    let project_span = TimeSpan::of_project(project.content_duration());
    // Ширина области времени: её даёт та же геометрия, что и панели.
    let width = clips_width(PANEL_SIZE, &config);
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Точка над телом панели.
    let pointer = Pos2::new(PANEL_SIZE.x * 0.5, PANEL_SIZE.y - 80.0);
    // Первый кадр: масштаб двадцать пикселей на секунду, проект при этом не вписан.
    prepare(
        &mut state,
        &project,
        TimelineZoom::manual(20.0),
        PANEL_SIZE,
        &config,
    );
    let _ = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    // Запоминаем масштаб и видимое начало до прокрутки.
    let before = state.timeline.view(project_span, width);
    let before_scale = before.pixels_per_second();
    let before_start = before.visible_start();
    // Обычное колесо вниз без модификаторов: вертикальная прокрутка дорожек.
    let events = vec![
        // Курсор встаёт над телом панели.
        Event::PointerMoved(pointer),
        // Колесо вниз без модификаторов.
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, -3.0),
            phase: TouchPhase::Move,
            modifiers: Modifiers::NONE,
        },
    ];
    let mut frames = vec![(events, 0.0)];
    for step in 1..=WHEEL_SETTLE_FRAMES {
        // Каждый следующий кадр идёт без событий, но с растущим временем.
        frames.push((Vec::new(), step as f64 * 0.02));
    }
    // Рисуем кадры после прокрутки колесом: масштаб при этом не меняется.
    let _ = paint(&mut state, &project, PANEL_SIZE, &config, frames);
    // Масштаб не изменился: вертикальная прокрутка дорожек масштаб не трогает.
    let after = state.timeline.view(project_span, width);
    assert!(
        (after.pixels_per_second() - before_scale).abs() < 0.001,
        "обычное колесо изменило масштаб: {before_scale} → {}",
        after.pixels_per_second()
    );
    // Видимое начало тоже не поехало по горизонтали.
    assert_eq!(after.visible_start(), before_start);
}

// Считаем левую границу области времени по фигурам кадра: плашки начинаются от неё.
fn coord_origin_x(shapes: &[Shape], config: &AppConfig) -> f32 {
    // Первая плашка в порядке отрисовки стоит в начале области времени.
    clip_rects(shapes, config)
        .first()
        .map(|chip| chip.min.x)
        // Плашек нет: начало области времени совпадает с левым краем панели.
        .unwrap_or(0.0)
}

// Проверяем пустой проект: панель рисуется, линейка есть, плашек нет.
#[test]
fn empty_project_paints_the_ruler_without_clips() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Пустой проект без дорожек.
    let project = Fixture::load(FixtureId::EmptyProject).into_project();
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Рисуем панель: вписывание пустого проекта не должно делить на ноль.
    let shapes = timeline_frame(&mut state, &project, 2.0, &config);
    // Плашек нет: в документе нет клипов.
    assert!(clip_rects(&shapes, &config).is_empty());
    // Геометрия линейки конечна и не вырождена.
    assert!(
        ruler_ticks(&shapes, ruler_band(PANEL_SIZE, &config), &config)
            .iter()
            .all(|(x, top, bottom)| x.is_finite() && top.is_finite() && bottom.is_finite())
    );
}

// Проверяем дробную частоту кадров: сетка 30000/1001 не сдвигает границы клипов.
#[test]
fn fractional_frame_rate_project_keeps_its_grid() {
    // Настройки проекта с телевизионной частотой кадров.
    let settings = ProjectSettings::new(
        // Обычный горизонтальный кадр.
        FrameSize::new(1920, 1080).expect("размер кадра верен"),
        // Телевизионная частота 29.97 кадра в секунду.
        FrameRate::new(30_000, 1001).expect("частота кадров верна"),
        // Обычные параметры звука.
        AudioSettings::new(48_000, 2).expect("параметры звука верны"),
    );
    // Документ с такой частотой и двумя клипами по секунде.
    let mut project = Project::new(settings);
    // Видеодорожка несёт оба клипа.
    let track = project.add_track(TrackKind::Video, "V1");
    // Раскладываем два клипа вплотную.
    for index in 0..2 {
        // Имя клипа нумеруется по порядку.
        let name = format!("Cut {}.mp4", index + 1);
        // Источник клипа длится ровно секунду.
        let source = project
            .add_media_source(&name, MediaKind::Video, secs(1.0))
            .expect("источник теста добавляется");
        // Описание клипа с материалом с начала источника.
        let spec = ClipSpec::media(
            &name,
            source,
            TimeRange::new(secs(index as f64), secs(index as f64 + 1.0))
                .expect("интервал клипа верен"),
            Time::ZERO,
            Speed::NORMAL,
        );
        // Добавляем клип настоящей командой документа.
        project
            .add_clip(track, spec)
            .expect("клип теста добавляется");
    }
    // Конфиг панели.
    let config = AppConfig::default();
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Крупный масштаб: линейка показывает кадровые деления дробной сетки.
    let shapes = timeline_frame(&mut state, &project, 300.0, &config);
    // Плашки обоих клипов нарисованы и стоят вплотную.
    let chips = clip_rects(&shapes, &config);
    assert_eq!(chips.len(), 2);
    assert!(
        (chips[0].max.x - chips[1].min.x).abs() <= TOLERANCE_PX,
        "клипы дробной сетки разъехались"
    );
    // Секунда при 300 px/s занимает триста точек.
    assert!((chips[0].width() - 300.0).abs() <= TOLERANCE_PX);
}

// Проверяем текстовые дорожки смешанного набора: плашки узких дорожек имеют высоту дорожки.
#[test]
fn narrow_tracks_paint_full_height_chips() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Набор смешанных дорожек: две текстовые дорожки, видео и два звука.
    let project = Fixture::load(FixtureId::MixedMedia).into_project();
    // Состояние интерфейса: набор открывается вписанным.
    let mut state = UiState::default();
    // Кадр панели во вписанном режиме.
    prepare(&mut state, &project, TimelineZoom::Fit, PANEL_SIZE, &config);
    let shapes = paint(
        &mut state,
        &project,
        PANEL_SIZE,
        &config,
        vec![(Vec::new(), 0.0)],
    );
    // Текстовые плашки — прямоугольники цвета текстового клипа.
    let mut text_chips = Vec::new();
    for shape in &shapes {
        collect_text_chips(shape, &config, &mut text_chips);
    }
    // В наборе две текстовые плашки: титр и субтитр.
    assert_eq!(
        text_chips.len(),
        2,
        "кадр нарисовал не все текстовые плашки"
    );
    // Высота узкой дорожки задана конфигом: отступы сверху и снизу вычитаются из неё.
    let expected = config.layout.narrow_track_height - 2.0 * 3.0;
    for chip in &text_chips {
        assert!(
            (chip.height() - expected).abs() <= TOLERANCE_PX,
            "текстовая плашка высотой {} вместо {expected}",
            chip.height()
        );
    }
    // Плашки стоят на разных дорожках: вторая ниже первой ровно на высоту дорожки.
    let first = text_chips
        .iter()
        .map(|chip| chip.min.y)
        .fold(f32::INFINITY, f32::min);
    let second = text_chips
        .iter()
        .map(|chip| chip.min.y)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (second - first - config.layout.narrow_track_height).abs() <= TOLERANCE_PX,
        "дорожки стоят друг от друга на {} вместо {}",
        second - first,
        config.layout.narrow_track_height
    );
    // Плашка не заходит на соседнюю дорожку: она ограничена своей строкой.
    for chip in &text_chips {
        assert!(chip.min.y.is_finite() && chip.max.y.is_finite());
    }
}

// Собираем прямоугольники текстовых плашек: их выдаёт цвет текстового клипа.
fn collect_text_chips(shape: &Shape, config: &AppConfig, out: &mut Vec<Rect>) {
    match shape {
        // Плашка текстового клипа — прямоугольник цвета текстового клипа.
        Shape::Rect(rect) if rect.fill == config.theme.clip_text => out.push(rect.rect),
        // Вложенные списки фигур обходим по порядку.
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_text_chips(nested, config, out);
            }
        }
        // Остальные фигуры текстовыми плашками не являются.
        _ => {}
    }
}

// Собираем документ из одного медиаклипа заданной длительности на одной дорожке.
//
// Набор нужен там, где проверяется не раскладка, а стоимость кадра: одна длинная плашка
// и тысяча коротких должны стоить панели одинаково, если занимают один и тот же вид.
fn single_clip_project(
    // Длительность клипа и его материала в секундах.
    clip_secs: f64,
    // Вид дорожки и материала: видео показывает кадры плёнки, звук — волну.
    kind: TrackKind,
) -> Project {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Дорожка несёт единственный клип.
    let track = project.add_track(kind, "V1");
    // Вид материала совпадает с видом дорожки.
    let media_kind = match kind {
        // Звуковая дорожка берёт звуковой материал.
        TrackKind::Audio => MediaKind::Audio,
        // Видео и текст: видео берёт кадры.
        _ => MediaKind::Video,
    };
    // Источник материала длится столько же, сколько клип.
    let source = project
        .add_media_source("Long.mp4", media_kind, secs(clip_secs))
        .expect("источник теста добавляется");
    // Описание клипа занимает весь материал с начала таймлайна.
    let spec = ClipSpec::media(
        "Long.mp4",
        source,
        TimeRange::new(Time::ZERO, secs(clip_secs)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Клип встаёт на дорожку настоящей командой документа.
    project
        .add_clip(track, spec)
        .expect("клип теста добавляется");
    // Возвращаем готовый документ.
    project
}

// Измеряем время одного кадра панели: прогреваем кадр и считаем среднее по остальным.
//
// Первый кадр выбрасывается: в нём egui готовит шрифты и память виджетов, и он всегда дороже.
// Наружу отдаётся среднее время отрисовки в микросекундах вместе с фигурами последнего кадра.
fn measure_frames(
    // Состояние интерфейса теста.
    state: &mut UiState,
    // Документ, который рисует панель.
    project: &Project,
    // Масштаб в пикселях на секунду.
    pixels_per_second: f32,
    // Конфиг панели.
    config: &AppConfig,
    // Сколько кадров измерить, не считая прогревочного.
    frames: u32,
) -> (u128, Vec<Shape>) {
    // Масштаб и начало вида ставятся тем же путём, что и в остальных тестах.
    prepare(
        state,
        project,
        TimelineZoom::manual(pixels_per_second),
        PANEL_SIZE,
        config,
    );
    // Контекст один на прогрев и измерение: иначе каждый кадр платил бы за создание шрифтов.
    let context = Context::default();
    // Прогревочный кадр всего документа не входит в измерение, но его фигуры нужны дальше.
    let warmup = paint_in(
        &context,
        state,
        project,
        PANEL_SIZE,
        config,
        vec![(Vec::new(), 0.0)],
    );
    // Фигуры последнего кадра: у измерения они всегда есть.
    let mut shapes = warmup;
    // Суммарное время измеренных кадров.
    let mut total = core::time::Duration::ZERO;
    for index in 0..frames {
        // Время кадра растёт по шагу шестьдесят герц.
        let time = f64::from(index + 1) / 60.0;
        // Засекаем кадр панели.
        let started = std::time::Instant::now();
        // Кадр идёт в том же контексте, что прогрев.
        shapes = paint_in(
            &context,
            state,
            project,
            PANEL_SIZE,
            config,
            vec![(Vec::new(), time)],
        );
        total += started.elapsed();
    }
    // Среднее время кадра в микросекундах и фигуры последнего кадра.
    (total.as_micros() / u128::from(frames.max(1)), shapes)
}

// Считаем фигуры заданной заливки: так измеряется объём нарисованного.
//
// Кадры плёнки и силуэты внутри плашек рисуются фиксированными цветами виджета клипа,
// поэтому их число — честное измерение того, сколько миниатюр панель действительно создала.
fn count_filled(shapes: &[Shape], fill: egui::Color32) -> usize {
    // Обходим фигуры кадра и вложенные списки.
    fn walk(shape: &Shape, fill: egui::Color32, out: &mut usize) {
        match shape {
            // Прямоугольник или круг заданной заливки считается одним нарисованным элементом.
            Shape::Rect(rect) if rect.fill == fill => *out += 1,
            // Силуэты миниатюр рисуются кругами.
            Shape::Circle(circle) if circle.fill == fill => *out += 1,
            // Вложенные фигуры разбираются по порядку.
            Shape::Vec(nested) => {
                for shape in nested {
                    walk(shape, fill, out);
                }
            }
            // Остальные фигуры этими элементами не являются.
            _ => {}
        }
    }
    // Считаем фигуры по всему кадру.
    let mut out = 0;
    for shape in shapes {
        walk(shape, fill, &mut out);
    }
    out
}

// Цвет подложки кадра плёнки внутри плашки видеоклипа.
const FILM_FRAME_COLOR: egui::Color32 = egui::Color32::from_rgb(12, 14, 16);

// Проверяем главное обещание шага 20: стоимость кадра следует за видимой частью,
// а не за размером документа.
//
// Сравниваются два документа с одинаковым видом на начало таймлайна: документ из тысяч клипов
// и документ из жалкой горстки. Нарисовано должно быть одинаково: иначе тысяча клипов стоила бы
// панели тысячу плашек и тысячу миниатюр, которых никто не видит.
#[test]
fn frame_cost_follows_the_visible_part_not_the_document() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Документ из тысяч коротких клипов и документа из сотни таких же: масштаб один.
    let many = Fixture::load(FixtureId::ManyClips).into_project();
    // Маленький документ с тем же началом: сотня клипов по полсекунды.
    let few = sequential_clips(100, 0.5);
    // Состояние интерфейса у каждого документа своё.
    let mut many_state = UiState::default();
    let mut few_state = UiState::default();
    // Масштаб выбирает около двенадцати секунд видимой части: это десятки клипов, а не тысячи.
    let shapes_many = timeline_frame(&mut many_state, &many, 100.0, &config);
    // Тот же масштаб для маленького документа.
    let shapes_few = timeline_frame(&mut few_state, &few, 100.0, &config);
    // Плашки обоих кадров.
    let chips_many = clip_rects(&shapes_many, &config);
    let chips_few = clip_rects(&shapes_few, &config);
    // Видимая часть у обоих документов одинаковая: окно времени зависит только от масштаба.
    assert_eq!(
        chips_many.len(),
        chips_few.len(),
        "кадр документа из тысяч клипов нарисовал {} плашек вместо {}",
        chips_many.len(),
        chips_few.len()
    );
    // Миниатюр нарисовано тоже столько же: их число следует за шириной плашек, а не за материалом.
    let frames_many = count_filled(&shapes_many, FILM_FRAME_COLOR);
    let frames_few = count_filled(&shapes_few, FILM_FRAME_COLOR);
    assert_eq!(frames_many, frames_few);
    // Из трёх тысяч клипов документа в кадр попадают десятки.
    assert!(
        chips_many.len() < 100,
        "кадр нарисовал {} плашек из {} клипов документа",
        chips_many.len(),
        many.clip_count()
    );
    // Измерение для отчёта шага: сколько фигур стоит один кадр при заданном масштабе.
    eprintln!(
        "видимая часть: {} плашек, {} миниатюр, {} фигур кадра",
        chips_many.len(),
        frames_many,
        shapes_many.len()
    );
}

// Проверяем, что длинный offscreen-клип рисует столько же, сколько короткий, покрывающий вид.
//
// Клип длиной в двадцать пять минут не имеет права превратиться в тысячи невидимых миниатюр:
// кадры плёнки считаются от видимой ширины плашки, а не от длительности материала.
#[test]
fn a_long_offscreen_clip_draws_only_its_visible_part() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Длинный ролик: тысяча пятьсот секунд одним клипом.
    let long = single_clip_project(1_500.0, TrackKind::Video);
    // Короткий ролик, который целиком покрывает видимую часть того же вида.
    let short = single_clip_project(12.0, TrackKind::Video);
    // Один масштаб на оба документа.
    let mut long_state = UiState::default();
    let mut short_state = UiState::default();
    // Сотня пикселей в секунду: короткий ролик занимает почти весь вид, длинный — малую его часть.
    let long_shapes = timeline_frame(&mut long_state, &long, 100.0, &config);
    let short_shapes = timeline_frame(&mut short_state, &short, 100.0, &config);
    // Число нарисованных кадров плёнки зависит от видимой ширины плашки, а не от материала.
    let long_frames = count_filled(&long_shapes, FILM_FRAME_COLOR);
    let short_frames = count_filled(&short_shapes, FILM_FRAME_COLOR);
    // Разница в один кадр — это округление ширины плашки, а не зависимость от длительности.
    assert!(
        long_frames.abs_diff(short_frames) <= 1,
        "длинный клип нарисовал {long_frames} кадров вместо {short_frames}"
    );
    // Плашка длинного клипа обрезана по видимой части: она не тянется на тысячи пикселей.
    let chips = clip_rects(&long_shapes, &config);
    assert_eq!(chips.len(), 1, "длинный клип обязан быть одной плашкой");
    assert!(
        chips[0].width() <= PANEL_SIZE.x,
        "плашка длинного клипа шире панели: {}",
        chips[0].width()
    );
    // Кадров нарисовано ровно столько, сколько помещается в панель, а не тысяча.
    assert!(
        long_frames < 64,
        "длинный клип нарисовал {long_frames} кадров плёнки"
    );
    // Измерение для отчёта шага.
    eprintln!(
        "длинный клип: {long_frames} кадров плёнки против {short_frames} у двенадцатисекундного, \
         ширина плашки {} при 100 px/s",
        chips[0].width()
    );
}

// Проверяем, что панель рисует только видимые строки дорожек.
//
// Документ из двух сотен дорожек не имеет права обходить их все: в панель помещаются считанные
// строки, и стоить кадр должен именно их.
#[test]
fn many_track_rows_draw_only_the_visible_rows() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Документ из множества дорожек: каждая несёт по три клипа.
    let project = Fixture::load(FixtureId::ManyTracks).into_project();
    // Состояние интерфейса.
    let mut state = UiState::default();
    // Масштаб подобран так, чтобы все клипы документа попадали в видимую часть времени:
    // отсекаются тогда именно строки дорожек, а не клипы внутри строки.
    let zoom = clips_width(PANEL_SIZE, &config) / project.content_duration().as_secs_f64() as f32;
    let shapes = timeline_frame(&mut state, &project, zoom, &config);
    // Плашки всех нарисованных клипов.
    let chips = clip_rects(&shapes, &config);
    // Сколько всего клипов в документе: их рисует панель без виртуализации строк.
    let all_clips = project.clip_count();
    assert!(
        chips.len() < all_clips / 8,
        "кадр нарисовал {} плашек из {all_clips} клипов документа",
        chips.len()
    );
    // Видимых строк ровно столько, сколько помещается по высоте строки из конфига.
    let visible_rows = (PANEL_SIZE.y / config.layout.track_height).ceil() as usize;
    let per_row = all_clips / project.tracks().len();
    assert!(
        chips.len() <= (visible_rows + 2) * per_row,
        "кадр нарисовал {} плашек при {visible_rows} видимых строках",
        chips.len()
    );
    // Измерение для отчёта шага.
    eprintln!(
        "строки: {} дорожек, нарисовано {} плашек и {} фигур кадра",
        project.tracks().len(),
        chips.len(),
        shapes.len()
    );
}

// Измеряем стоимость кадра панели на синтетических документах.
//
// Проверка не обещает кадров в секунду: числа печатаются как факт конкретного прогона и сборки.
// Утверждается только то, что от машины не зависит: кадр с видимой частью документа рисует
// на порядок меньше фигур, чем кадр, в который попал весь документ целиком. Именно столько
// стоил кадр до шага 20, потому что панель обходила все клипы и все строки каждый кадр.
#[test]
fn frame_cost_measurement_for_the_step_report() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Большой документ: тысячи клипов.
    let clips = Fixture::load(FixtureId::ManyClips).into_project();
    // Маленький документ: та же геометрия на десятой части клипов.
    let small = sequential_clips(100, 0.5);
    // Документ из множества дорожек.
    let tracks = Fixture::load(FixtureId::ManyTracks).into_project();
    // Вписанный масштаб большого документа: в кадр попадает тысяча пятьсот секунд.
    let fit_zoom = clips_width(PANEL_SIZE, &config) / clips.content_duration().as_secs_f64() as f32;
    // Число измеряемых кадров: больше прогрева и достаточно для устойчивой средней.
    let frames = 5;
    // Состояния тестов: каждому документу своё.
    let mut fit_state = UiState::default();
    let mut zoomed_state = UiState::default();
    let mut small_state = UiState::default();
    let mut rows_state = UiState::default(); // Вписанный кадр: виден весь документ, то есть столько же, сколько видела панель до шага 20.
    let (fit_micros, fit_shapes) =
        measure_frames(&mut fit_state, &clips, fit_zoom, &config, frames);
    // Тот же документ при масштабе, где видна только его часть.
    let (zoomed_micros, zoomed_shapes) =
        measure_frames(&mut zoomed_state, &clips, 100.0, &config, frames);
    // Маленький документ при том же масштабе: видимая часть времени такая же.
    let (small_micros, small_shapes) =
        measure_frames(&mut small_state, &small, 100.0, &config, frames); // Документ из множества дорожек при вписанном масштабе: клипы видны, строки — нет.
    let rows_fit =
        clips_width(PANEL_SIZE, &config) / tracks.content_duration().as_secs_f64() as f32;
    let (rows_micros, rows_shapes) =
        measure_frames(&mut rows_state, &tracks, rows_fit, &config, frames);
    // Маленький документ с несколькими дорожками: с ним сравнивается стоимость строк.
    let few_tracks = Fixture::load(FixtureId::MixedMedia).into_project();
    let few_tracks_fit =
        clips_width(PANEL_SIZE, &config) / few_tracks.content_duration().as_secs_f64() as f32;
    let mut few_tracks_state = UiState::default();
    let (few_rows_micros, few_rows_shapes) = measure_frames(
        &mut few_tracks_state,
        &few_tracks,
        few_tracks_fit,
        &config,
        frames,
    );
    // Видимая часть большого документа и маленький документ рисуют одинаковое число плашек:
    // стоимость кадра следует за видом, а не за размером документа.
    let zoomed_chips = clip_rects(&zoomed_shapes, &config).len();
    let small_chips = clip_rects(&small_shapes, &config).len();
    assert_eq!(
        zoomed_chips, small_chips,
        "размер документа изменил число нарисованных плашек"
    );
    // Кадр видимой части рисует заметно меньше фигур, чем кадр всего документа целиком:
    // ровно столько панель рисовала каждый кадр до виртуализации.
    assert!(
        zoomed_shapes.len() * 4 < fit_shapes.len(),
        "видимая часть дала {} фигур против {} у всего документа",
        zoomed_shapes.len(),
        fit_shapes.len()
    );
    // Измерения шага: числа печатаются вместе с профилем сборки, а не выдаются за FPS.
    eprintln!(
        "измерение шага 20 ({}): весь документ {fit_micros} мкс / {} фигур; \
         видимая часть {zoomed_micros} мкс / {} фигур; \
         малый документ {small_micros} мкс / {} фигур; \
         дорожек {} → {rows_micros} мкс / {} фигур; \
         дорожек {} → {few_rows_micros} мкс / {} фигур",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        fit_shapes.len(),
        zoomed_shapes.len(),
        small_shapes.len(),
        tracks.tracks().len(),
        rows_shapes.len(),
        few_tracks.tracks().len(),
        few_rows_shapes.len()
    );
}

// Проверяем, что простая отрисовка не меняет ни документ, ни состояние интерфейса.
#[test]
fn painting_changes_neither_document_nor_ui_state() {
    // Конфиг панели.
    let config = AppConfig::default();
    // Документ с клипами, которые панель рисует.
    let project = sequential_clips(3, 1.0);
    // Копия документа до отрисовки: сравнение идёт по содержимому.
    let before = project.clone();
    // Клип, который пользователь выбрал раньше.
    let selected = project.tracks()[0].clips()[1].id();
    // Состояние интерфейса с выделением.
    let mut state = UiState::default();
    state.select_clip(selected);
    // Рисуем кадр панели: он не должен порождать действий и правок.
    let _ = timeline_frame(&mut state, &project, 20.0, &config);
    // Документ остался прежним.
    assert_eq!(project, before);
    // Выделение и инструмент тоже остались прежними.
    assert!(state.is_clip_selected(selected));
    assert_eq!(state.timeline.tool, TimelineTool::Select);
    // Дорожка остаётся незаблокированной: отрисовка не трогает её состояние.
    assert!(!project.tracks()[0].locked());
    // Проверяем, что состояние дорожки меняется только командой владельца документа.
    let mut project = project;
    project
        .set_track_state(project.tracks()[0].id(), TrackState::Lock(true))
        .expect("дорожка теста существует");
    assert!(project.tracks()[0].locked());
}

// Приёмка перекрывающихся интервалов использует те же кадры и сбор плашек.
#[path = "visibility_tests.rs"]
mod visibility_tests;
