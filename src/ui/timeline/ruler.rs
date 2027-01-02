//! Линейка времени: деления, подписи, маркеры проекта и работа с ними.
//!
//! Шаг делений выбирает [`RulerPlan`] из масштаба и частоты кадров проекта, а координаты
//! приходят из общего окна времени [`TimelineView`] — той же формулы, что у клипов и плейхеда.
//! Поэтому деление линейки и граница клипа не могут разойтись.
//!
//! Клик и перетаскивание по линейке двигают плейхед: клик даёт скачок, перетаскивание —
//! непрерывный скраббинг. Но маркер проекта лежит на той же полосе, поэтому у него приоритет:
//! попадание по маркеру выбирает и тянет **маркер**, а не плейхед. Порядок разбора один:
//! 1. попадание по маркеру в его полосе захвата — выбор, перетаскивание, двойной клик;
//! 2. иначе клик и скраббинг двигают плейхед.
//!
//! Линейка не меняет документ и не хранит плейхед: она отправляет намерения.

// Импортируем прямоугольник, живописец, отклик и текст: линейка только рисует и слушает ввод.
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::LeadsTo as _;
use egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType};

// Импортируем конфиг: цвета делений и маркеров берутся из него.
use super::pointing_marks;
use crate::config::AppConfig;
// Импортируем действия интерфейса: сдвиг маркера идёт командой документа.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем устойчивый идентификатор маркера.
// Импортируем маркер проекта: линейка их не хранит и не копирует список.
use crate::model::marker::Marker;
// Импортируем документ: из него берутся цели прилипания маркера.
use crate::model::project::Project;
// Импортируем частоту кадров проекта: от неё зависит шаг кадровых делений и подпись кадра.
use crate::model::settings::FrameRate;
// Импортируем точное время: маркер стоит во времени документа.
use crate::model::time::Time;
// Импортируем состояние интерфейса: выбор и перетаскивание маркера живут в нём.
use crate::state::UiState;
// Импортируем состояние жеста маркера.
use crate::state::marker::MarkerDrag;
// Импортируем вид цели прилипания для направляющей линии.
use crate::state::timeline::SnapGuide;
// Импортируем области панели и перевод времени в координаты.
use crate::timeline::layout::TimelineFrame;
// Импортируем план делений линейки и высоты рисок.
use crate::timeline::ruler::{
    Divisions, LabelPrecision, MAJOR_TICK_HEIGHT_PX, MINOR_TICK_HEIGHT_PX, RulerPlan, TickKind,
};
// Импортируем прилипание времени и сбор целей: маркеры свой набор не используют.
use crate::timeline::snap::{self, snap_time};
// Импортируем видимое окно времени: из него считаются все координаты.
use crate::timeline::view::TimelineView;
// Импортируем короткие подписи времени.
use crate::state::{format_timecode_compact, format_timecode_frames};
// Импортируем намерения панели таймлайна.
use crate::ui::timeline::TimelineAction;
// Импортируем маленькое поле имени маркера.
use crate::ui::timeline::{marker_editor, range_band};

// Отступ подписи деления от его риски по горизонтали.
const LABEL_OFFSET_PX: f32 = 8.0;
// Отступ подписи от верха линейки.
const LABEL_TOP_INSET_PX: f32 = 2.0;
// Толщина риски деления.
const TICK_WIDTH: f32 = 1.0;
// Толщина линии маркера проекта.
const MARKER_WIDTH: f32 = 2.0;
// Ширина полосы захвата маркера: за неё маркер выбирают и тянут.
const MARKER_HIT_WIDTH_PX: f32 = 9.0;
// Ширина головки маркера: видимая метка поверх линии.
const MARKER_HEAD_WIDTH_PX: f32 = 7.0;
// Высота головки маркера: она выделяется на фоне делений.
const MARKER_HEAD_HEIGHT_PX: f32 = 7.0;
// Отступ подписи имени маркера от его линии.
const MARKER_LABEL_OFFSET_PX: f32 = 4.0;

// Фаза скраббинга, которую линейка отдаёт владельцу транспорта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrubPhase {
    // Одиночный клик переходит к времени и останавливает воспроизведение.
    Seek(Time),
    // Начало drag фиксирует настройку паузы у владельца панели.
    Begin(Time),
    // Промежуточное движение указателя обновляет requested time.
    Update(Time),
    // Отпускание закрывает жест скраббинга на последней позиции.
    End(Time),
}

// Что линейка отдаёт панели за кадр.
//
// Линейка не меняет плейхед: transport принадлежит `PlayerState`, а маркеры — документу.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RulerOutcome {
    // Фазы клика и скраббинга, которые панель переведёт в TransportAction.
    pub scrub: Vec<ScrubPhase>,
    // Намерения по маркерам: сдвиг, переименование, удаление.
    pub actions: Vec<TimelineAction>,
    // Нужно ли подтвердить жест маркера этим кадром.
    pub finish_marker_drag: bool,
}

// Рисуем линейку времени со всеми делениями и маркерами проекта.
pub fn show(
    // Полоса линейки в экранных координатах.
    ui: &mut Ui,
    // Области кадра: полоса времени линейки и общий перевод координат.
    frame: TimelineFrame,
    // Видимое окно времени: из него считаются все координаты.
    view: TimelineView,
    // Документ проекта: из него берутся деления по частоте кадров и маркеры.
    document: &Project,
    // Состояние интерфейса: выбор и перетаскивание маркера.
    state: &mut UiState,
    // Режимы монтажа кадра: прилипание действует и на маркеры.
    modes: crate::ui::timeline::gesture::EditModes,
    // Конфиг с цветами и шрифтами.
    config: &AppConfig,
) -> RulerOutcome {
    // Частота кадров проекта задаёт шаг кадровых делений и подпись кадра.
    let frame_rate = document.settings().frame_rate();
    // Маркеры проекта: линейка не копирует список.
    let markers = document.markers();
    // Полоса времени внутри линейки: часть делений и клик живут только здесь.
    let ruler_clips = frame.ruler_clips();
    // Клик и перетаскивание по линейке ловим по прямоугольнику, не занимая места в раскладке:
    // место панели уже поделено между тулбаром, телом и полосой прокрутки.
    let response = ui.interact(
        ruler_clips,
        ui.make_persistent_id("timeline_ruler"),
        // Перетаскивание даёт скраббинг и перетаскивание маркера.
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Time ruler"));
    // Без маркеров линейка только ведёт просмотр: правки за ней нет.
    let response = response.leads_to(if markers.is_empty() {
        &["player.seek"]
    } else {
        &["player.seek", "marker.move"]
    });
    // Живописец ограничен полосой времени: деления не вылезают в колонку заголовков.
    let painter = ui.painter_at(ruler_clips);
    // План делений выбирается по текущему масштабу и частоте кадров проекта.
    let plan = RulerPlan::for_view(view, frame_rate);
    // Считаем видимый диапазон времени: за его пределами рисовать нечего.
    let visible = view.visible_range(ruler_clips.width());
    // Рисуем деления и подписи.
    draw_divisions(
        &painter,
        ruler_clips,
        view,
        frame_rate,
        plan.divisions(visible.start(), visible.end()),
        plan.precision(),
        config,
    );
    // Маркеры проекта рисуются поверх делений отдельной линией.
    draw_markers(&painter, ruler_clips, view, markers, state, config);
    // Итог кадра: что линейка просит у панели.
    let mut outcome = RulerOutcome::default();
    // Точка нажатия нужна жесту маркера: на кадре начала перетаскивания egui сообщает
    // уже сдвинутый курсор, и по нему нельзя решать, за какой маркер взялся пользователь.
    let press_origin = ui.input(|input| input.pointer.press_origin());
    // Работа с маркерами идёт первой: маркер лежит на той же полосе, что и клик по времени.
    let marker_takes_input = handle_markers(
        MarkersInput {
            // Отклик полосы линейки: место курсора и события ввода.
            response: &response,
            // Живописец полосы: на нём рисуется направляющая линия прилипания.
            painter: &painter,
            // Области кадра: перевод координаты в точное время документа.
            frame,
            // Видимое окно времени.
            view,
            // Документ проекта: цели прилипания и список маркеров.
            document,
            // Точка нажатия: по ней выбирается маркер, за который взялись.
            press_origin,
            // Режимы монтажа кадра: прилипание действует и на маркеры.
            modes,
            // Конфиг: цвета направляющей линии.
            config,
        },
        // Состояние интерфейса: выбор и жест маркера.
        state,
        // Итог кадра: сюда пишутся действия и завершение жеста.
        &mut outcome,
    );
    // Поле имени маркера рисуется поверх линейки: оно открывается двойным кликом.
    outcome
        .actions
        .extend(marker_editor::show(ui, frame, view, markers, state, config));
    // Клик и скраббинг по линейке переводят время в точное время документа.
    // Попадание по маркеру забирает клик себе: иначе выбор маркера двигал бы плейхед.
    range_band::show_menu(&response, config, &mut outcome.actions);
    if drag_range(&response, frame, view, document, state, marker_takes_input) {
        return outcome;
    }
    if !marker_takes_input {
        // Текущая позиция нужна только для действительно начатого click/drag события.
        let pointer = response.interact_pointer_pos();
        let shown_frame = |position: Pos2| pointed_time(document, frame, view, modes, position.x);
        // Начало drag объявляет фазу скраббинга до промежуточных обновлений.
        if response.drag_started()
            && let Some(position) = pointer
        {
            outcome.scrub.push(ScrubPhase::Begin(shown_frame(position)));
        }
        // Движение drag обновляет requested time без прямой записи в PlayerState.
        if response.dragged()
            && let Some(position) = pointer
        {
            outcome
                .scrub
                .push(ScrubPhase::Update(shown_frame(position)));
        }
        // Отпускание завершает жест на последней позиции.
        if response.drag_stopped()
            && let Some(position) = pointer
        {
            outcome.scrub.push(ScrubPhase::End(shown_frame(position)));
        }
        // Обычный клик не является drag и отдаёт одиночный seek.
        if response.clicked()
            && let Some(position) = pointer
        {
            outcome.scrub.push(ScrubPhase::Seek(shown_frame(position)));
        }
    }
    // Отдаём итог кадра.
    outcome
}

/// Куда встаёт курсор от указателя: в начало кадра под ним, туда же ляжет и правка.
///
/// У самого конца монтажа при включённом прилипании это сам конец. Иначе щелчок на волосок левее
/// ставил бы за кадр до него, и правка под курсором отрезала бы этот кадр от последнего клипа.
fn pointed_time(
    document: &Project,
    frame: TimelineFrame,
    view: TimelineView,
    modes: crate::ui::timeline::gesture::EditModes,
    x: f32,
) -> Time {
    let end = document.content_duration();
    let is_at_end = modes.snapping
        && end > Time::ZERO
        && (frame.screen_x(view, end) - x).abs() <= modes.snap_threshold_px;
    if is_at_end {
        return end;
    }
    let under = frame.time_at_screen_x(view, x).max(Time::ZERO);
    document.settings().frame_rate().frame_start_at(under)
}

/// Отрезок времени тянут по линейке с Shift. Возвращает `true`, пока указатель занят им.
fn drag_range(
    response: &egui::Response,
    frame: TimelineFrame,
    view: TimelineView,
    document: &Project,
    state: &mut UiState,
    marker_takes_input: bool,
) -> bool {
    let (origin, shift) = response
        .ctx
        .input(|input| (input.pointer.press_origin(), input.modifiers.shift));
    let frame_edge = |position: Pos2| {
        let at = frame.time_at_screen_x(view, position.x).max(Time::ZERO);
        document.settings().frame_rate().nearest_frame_start(at)
    };
    if response.drag_started()
        && shift
        && !marker_takes_input
        && let Some(origin) = origin
    {
        state.begin_range(frame_edge(origin));
    }
    if !state.timeline.range.is_dragging() {
        return false;
    }
    if let Some(pointer) = response.interact_pointer_pos() {
        state.timeline.range.drag_to(frame_edge(pointer));
    }
    if !response.dragged() {
        state.timeline.range.end_drag();
    }
    true
}

// Всё, что нужно работе с маркерами за кадр: ввод, геометрия и режимы.
//
// Поля собраны в одну структуру не ради краткости: у них разные владельцы (ввод, документ,
// состояние, конфиг), и по списку параметров уже не видно, что чему принадлежит.
struct MarkersInput<'a> {
    // Отклик полосы линейки: место курсора и события ввода.
    response: &'a egui::Response,
    // Живописец полосы: на нём рисуется направляющая линия прилипания.
    painter: &'a Painter,
    // Области кадра: перевод координаты в точное время документа.
    frame: TimelineFrame,
    // Видимое окно времени.
    view: TimelineView,
    // Документ проекта: цели прилипания и список маркеров.
    document: &'a Project,
    // Точка нажатия: по ней выбирается маркер, за который взялись.
    press_origin: Option<Pos2>,
    // Режимы монтажа кадра: прилипание действует и на маркеры.
    modes: crate::ui::timeline::gesture::EditModes,
    // Конфиг: цвета направляющей линии.
    config: &'a AppConfig,
}

// Обслуживаем маркеры: выбор, перетаскивание, двойной клик и снятие выбора.
//
// Возвращаем признак, что ввод забрал маркер: тогда плейхед не двигается. Маркер лежит
// на той же полосе, что и клик по времени, и без этого правила клик по маркеру уводил бы плейхед.
fn handle_markers(
    // Ввод кадра: отклик линейки, геометрия, документ и режимы.
    input: MarkersInput<'_>,
    // Состояние интерфейса: выбор и жест маркера.
    state: &mut UiState,
    // Итог кадра: сюда пишутся действия и завершение жеста.
    outcome: &mut RulerOutcome,
) -> bool {
    // Разбираем ввод кадра по частям: так обработчик остаётся читаемым.
    let MarkersInput {
        response,
        painter,
        frame,
        view,
        document,
        press_origin,
        modes,
        config,
    } = input;
    // Маркеры проекта в порядке времени.
    let markers = document.markers();
    // Полоса времени линейки: по ней считаются координаты маркеров.
    let ruler_clips = frame.ruler_clips();
    // Место курсора в этом кадре: по нему определяется попадание по маркеру.
    let pointer = response.interact_pointer_pos();
    // Маркер под курсором: он забирает ввод себе.
    let hovered = pointer.and_then(|pos| marker_at(markers, view, ruler_clips, pos.x));
    // Маркер, за который взялись: ищется по точке нажатия, а не по уехавшему курсору.
    let grabbed = press_origin.and_then(|pos| marker_at(markers, view, ruler_clips, pos.x));
    // Точное время под курсором: им считаются и сдвиг маркера, и скраббинг.
    let pointer_time = pointer.map(|pos| frame.time_at_screen_x(view, pos.x));
    // Время точки нажатия: оно задаёт стартовое место жеста.
    let press_time = press_origin.map(|pos| frame.time_at_screen_x(view, pos.x));
    // Начинаем жест перетаскивания маркера: за него берутся нажатием с движением.
    if response.drag_started()
        && let (Some(marker), Some(pointer_time)) = (grabbed, press_time)
    {
        // Маркер под курсором становится выбранным: с ним работают кнопки.
        state.select_marker(marker.id());
        // Жест помнит стартовые значения: время маркера и место нажатия.
        state
            .marker
            .begin_drag(MarkerDrag::begin(marker.id(), marker.at(), pointer_time));
        // Открываем транзакцию: весь жест станет одной записью истории.
        outcome
            .actions
            .push(TimelineAction::Document(EditorAction::BeginGesture));
    }
    // Ведение жеста: маркер едет за курсором, прилипая к соседним границам.
    if response.dragged()
        && let (Some(drag), Some(pointer_time)) = (state.marker.drag(), pointer_time)
    {
        // Новое время маркера: стартовое плюс полный сдвиг жеста.
        let target = drag.target_time(drag.shift(pointer_time));
        // Прилипание маркера: он тоже цепляется за границы клипов и плейхед.
        let (snapped, guide) = snap_marker(document, view, state, target, modes);
        // Направляющая линия прилипания: она живёт один кадр.
        state.timeline.set_snap_guide(guide);
        // Сдвиг маркера уходит командой документа в открытом жесте.
        outcome
            .actions
            .push(TimelineAction::Document(EditorAction::Command(
                EditorCommand::MoveMarker {
                    // Маркер, который сдвигают.
                    marker: drag.marker(),
                    // Новое время маркера на линейке.
                    at: snapped,
                },
            )));
    }
    // Отпускание подтверждает жест: история получает одну запись.
    if response.drag_stopped() && state.marker.is_dragging() {
        // Забираем жест у состояния: панель сама закрывает транзакцию.
        state.marker.end_drag();
        // Подтверждение жеста идёт тем же маршрутом, что и правка клипов.
        outcome
            .actions
            .push(TimelineAction::Document(EditorAction::CommitGesture));
        // Направляющая линия прилипания больше не нужна.
        state.timeline.clear_snap_guide();
    }
    // Двойной клик открывает поле имени маркера, обычный клик — выбирает или снимает выбор.
    //
    // Ветки не могут сработать вместе: второй клик двойного egui сообщает и как обычный клик,
    // поэтому «иначе» здесь обязательно — без него поле закрывалось бы в том же кадре.
    if response.was_double_clicked() {
        // Поле имени открывается для маркера под курсором, если он там есть.
        if let Some(marker) = hovered {
            // Открываем правку имени: маркер становится и выбранным.
            state.open_marker_name(marker.id());
        }
    } else if response.clicked() {
        // Разбираем попадание клика.
        match hovered {
            // Маркер под курсором становится выбранным.
            Some(marker) => {
                state.select_marker(marker.id());
            }
            // Клик по пустому месту линейки снимает выбор маркера.
            None => state.leave_marker(),
        }
        // Клик заканчивает правку имени: поле имени живёт до следующего действия.
        state.marker.close_editor();
    }
    // Направляющая линия прилипания маркера рисуется поверх линейки.
    if let Some(guide) = state.timeline.snap_guide() {
        // Координата цели считается тем же окном времени, что и всё остальное.
        let x = ruler_clips.min.x + view.x_for_time(guide.at);
        // Линия идёт во всю высоту полосы времени.
        painter.line_segment(
            [
                Pos2::new(x, ruler_clips.top()),
                Pos2::new(x, ruler_clips.bottom()),
            ],
            Stroke::new(
                // Толщина линии чуть больше риски деления.
                MARKER_WIDTH,
                // Цвет направляющей берётся из темы: плейхед и границы различаются.
                snap_guide_color(guide, config),
            ),
        );
    }
    // Ввод забрал маркер, если клик или жест попали по нему.
    hovered.is_some() || state.marker.is_dragging()
}

// Отдаём цвет направляющей линии прилипания.
//
// Цвета берутся из темы, а не из литералов: притягивание к плейхеду должно быть отличимо
// от притягивания к границам клипов, но в той же палитре, что и остальное окно.
fn snap_guide_color(guide: SnapGuide, config: &AppConfig) -> egui::Color32 {
    // Разбираем вид цели прилипания.
    match guide.kind {
        // Плейхед подсвечивается акцентным цветом окна.
        crate::timeline::snap::SnapKind::Playhead => config.theme.accent,
        // Границы клипов и маркеры того же цвета, что и сами маркеры.
        _ => config.theme.marker,
    }
}

// Находим маркер под координатой курсора.
fn marker_at(
    // Маркеры проекта в порядке времени.
    markers: &[Marker],
    // Видимое окно времени.
    view: TimelineView,
    // Полоса времени линейки.
    ruler_clips: Rect,
    // Координата курсора по горизонтали.
    x: f32,
) -> Option<&Marker> {
    // Ищем маркер, чья полоса захвата накрывает курсор.
    markers.iter().find(|marker| {
        // Координата линии маркера внутри полосы времени.
        let marker_x = ruler_clips.min.x + view.x_for_time(marker.at());
        // Полоса захвата симметрична линии маркера.
        (marker_x - x).abs() <= MARKER_HIT_WIDTH_PX / 2.0
    })
}

// Прилипаем время маркера к границам клипов и плейхеду.
//
// Маркер — лёгкая пометка на линейке, поэтому притягивается он по своему времени, а не по краям.
fn snap_marker(
    // Документ проекта: из него собираются цели прилипания.
    document: &Project,
    // Видимое окно времени: через него порог переводится во время.
    view: TimelineView,
    // Состояние интерфейса: плейхед — одна из целей прилипания.
    state: &UiState,
    // Новое время маркера без прилипания.
    requested: Time,
    // Режимы монтажа кадра.
    modes: crate::ui::timeline::gesture::EditModes,
) -> (Time, Option<SnapGuide>) {
    let rate = document.settings().frame_rate();
    // Выключенное прилипание не ищет целей.
    if !modes.snapping {
        // Маркер встаёт на ближайший кадр.
        return (rate.nearest_frame_start(requested), None);
    }
    // Своих границ у маркера нет, а другие маркеры целью не считаются: прежнее место
    // притягивало бы сам жест, а чужой маркер в том же кадре команда отклоняет.
    let targets = snap::targets_without_markers(document, state.player.playhead(), &[]);
    // Прилипаем время маркера.
    let snapped = snap_time(view, requested, &targets, modes.snap_threshold_px);
    // Направляющая линия показывает, к чему притянулся маркер.
    let guide = snapped.target.map(|target| SnapGuide {
        // Время цели.
        at: target.at,
        // Вид цели: по нему выбирается цвет линии.
        kind: target.kind,
    });
    // Без цели маркер встаёт на ближайший кадр.
    let at = if guide.is_some() {
        snapped.at
    } else {
        rate.nearest_frame_start(requested)
    };
    (at, guide)
}

// Рисуем деления линейки: высокие с подписями и короткие без подписей.
fn draw_divisions(
    painter: &Painter,
    area: Rect,
    view: TimelineView,
    frame_rate: FrameRate,
    divisions: Divisions,
    precision: LabelPrecision,
    config: &AppConfig,
) {
    // Обходим деления: перебор идёт по точной сетке тиков.
    for division in divisions {
        // Координата деления внутри полосы времени.
        let x = area.min.x + view.x_for_time(division.at);
        // Высота и цвет зависят от веса деления.
        let (height, color, label) = match division.kind {
            // Высокая риска получает подпись.
            TickKind::Major => (
                MAJOR_TICK_HEIGHT_PX,
                config.theme.text_secondary,
                Some(match precision {
                    // Кадровые деления подписываются кадром; часы появляются только у длинных проектов.
                    LabelPrecision::Frames => format_timecode_frames(division.at, frame_rate),
                    // Секундные деления подписываются коротко: часы появляются только у длинных проектов.
                    LabelPrecision::Seconds => format_timecode_compact(division.at),
                }),
            ),
            // Короткая риска остаётся без подписи и темнее фоном.
            TickKind::Minor => (MINOR_TICK_HEIGHT_PX, config.theme.border_control, None),
        };
        // Рисуем риску от низа полосы вверх.
        painter.line_segment(
            [
                Pos2::new(x, area.bottom()),
                Pos2::new(x, area.bottom() - height),
            ],
            // Толщина риски одна для всех делений.
            Stroke::new(TICK_WIDTH, color),
        );
        // Подпись ставится правее высокой риски.
        if let Some(text) = label {
            painter.text(
                // Позиция подписи с небольшим отступом.
                Pos2::new(x + LABEL_OFFSET_PX, area.top() + LABEL_TOP_INSET_PX),
                // Якорь текста по левому верху.
                Align2::LEFT_TOP,
                // Готовая строка времени.
                text,
                // Шрифт подписи.
                crate::theme::fonts::digits(9.5),
                // Приглушённый цвет подписей.
                config.theme.text_secondary,
            );
        }
    }
}

// Рисуем маркеры проекта: линия, головка и подпись имени.
fn draw_markers(
    painter: &Painter,
    area: Rect,
    view: TimelineView,
    markers: &[Marker],
    state: &UiState,
    config: &AppConfig,
) {
    // Перебираем маркеры проекта: их порядок задан документом.
    for marker in markers {
        // Координата маркера считается тем же переводом, что и деления.
        let x = area.min.x + view.x_for_time(marker.at());
        // Выбранный маркер рисуется акцентным цветом окна, остальные — бирюзовым:
        // так видно, с каким маркером работают кнопки тулбара.
        let color = if state.marker.is_selected(marker.id()) {
            config.theme.accent
        } else {
            config.theme.marker
        };
        // Маркер выделяется линией во всю высоту линейки.
        painter.line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
            Stroke::new(MARKER_WIDTH, color),
        );
        // Головка маркера рисуется у верхней кромки: за неё удобно браться мышью.
        let head = Rect::from_center_size(
            Pos2::new(x, area.top() + MARKER_HEAD_HEIGHT_PX / 2.0),
            egui::Vec2::new(MARKER_HEAD_WIDTH_PX, MARKER_HEAD_HEIGHT_PX),
        );
        // Головка заливается тем же цветом, что и линия.
        painter.rect_filled(head, 1.0, color);
        if let Some(name) = state.pointing.at_marker(marker.id()) {
            pointing_marks::at_marker(painter, head, name, config);
        }
        // Подпись имени видна только у маркеров с именем.
        if let Some(name) = marker.name() {
            // Имя рисуется правее линии, чуть ниже головки.
            painter.text(
                // Позиция подписи с отступом от линии.
                Pos2::new(
                    x + MARKER_LABEL_OFFSET_PX,
                    area.top() + MARKER_HEAD_HEIGHT_PX,
                ),
                // Якорь текста по левому верху.
                Align2::LEFT_TOP,
                // Имя маркера целиком: длина уже ограничена моделью.
                name,
                // Шрифт подписи.
                FontId::proportional(10.0),
                // Приглушённый цвет подписей: имя не должно спорить с делениями.
                config.theme.text_secondary,
            );
        }
    }
}

// Тесты линейки: подписи и маркеры рисуются в границах полосы времени.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля линейки.
    use super::*;
    use crate::test_support::DirectEdits;
    // Импортируем документ и его настройки для проверки попадания по маркеру.
    use crate::model::settings::ProjectSettings;

    // Проверяем попадание по маркеру: полоса захвата накрывает курсор рядом с линией.
    #[test]
    fn marker_hit_band_covers_the_line() {
        // Документ с настройками по умолчанию: маркер ставится командой документа.
        let mut project = Project::new(ProjectSettings::default());
        // Маркер на пятой секунде.
        let marker = project
            .add_marker(Time::try_from_secs_f64(5.0).unwrap())
            .expect("маркер теста ставится");
        // Окно времени: 100 пикселей на секунду, начало проекта с нуля.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Полоса времени начинается на сотой точке экрана.
        let area = Rect::from_min_size(Pos2::new(100.0, 0.0), egui::Vec2::new(600.0, 22.0));
        // Маркер стоит на 600 точке: 100 + 5 секунд по 100 точек.
        let line_x = 600.0;
        // Курсор рядом с линией попадает по маркеру.
        let hit = marker_at(project.markers(), view, area, line_x + 3.0);
        assert_eq!(hit.map(Marker::id), Some(marker));
        // Курсор далеко от линии по маркеру не попадает.
        let miss = marker_at(project.markers(), view, area, line_x + 20.0);
        assert!(miss.is_none());
    }
}
