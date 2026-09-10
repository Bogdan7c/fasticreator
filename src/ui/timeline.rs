//! Нижний таймлайн: тулбар с иконками, линейка, дорожки и плейхед.
//! Линейка и дорожки живут в одном скролле для синхронного сдвига.
//! Клик по линейке двигает плейхед, клик по клипу выделяет.

// Импортируем контекст панели для рисования.
use eframe::egui::Ui;
// Импортируем вектор размеров кнопок.
use eframe::egui::Vec2;
// Импортируем чувствительность к кликам.
use eframe::egui::Sense;
// Импортируем позицию для ручного рисования.
use eframe::egui::Pos2;
// Импортируем цвет текста меток.
use eframe::egui::Color32;
// Импортируем якорь текста меток.
use eframe::egui::Align2;
// Импортируем шрифт меток линейки.
use eframe::egui::FontId;
// Импортируем отклик egui: по нему видны клик, фокус и итог действия.
use eframe::egui::Response;
// Импортируем вид обводки: рамка ложится внутрь границ кнопки.
use eframe::egui::StrokeKind;
// Импортируем описание виджета для программы чтения с экрана.
use eframe::egui::{WidgetInfo, WidgetType};
// Импортируем конфиг для размеров и цветов.
use crate::config::AppConfig;
// Импортируем корневое состояние и утилиты времени.
use crate::state::{UiState, format_timecode_short};
// Импортируем типы инструментов таймлайна из его подсостояния.
use crate::state::timeline::TimelineTool;
// Импортируем типы дорожек и проект: таймлайн читает документ.
use crate::model::project::{Project, Track, TrackKind, TrackState};
// Импортируем устойчивые идентификаторы: команды таймлайна адресуют объекты значениями.
use crate::model::ids::{ClipId, TrackId};
// Импортируем типизированные команды монтажа: панель их отправляет, а не меняет проект.
use crate::editor::{EditorAction, EditorCommand};
// Импортируем точное время и размер тика: время документа живёт в тиках, а не в пикселях.
use crate::model::time::{TICKS_PER_SECOND, Time};
// Импортируем состояния контролов: доступность гаснет, фокус виден, причина объясняется словами.
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
    focus_stroke,
};
// Импортируем рисованные значки таймлайна.
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
// Импортируем рисованную плашку клипа и пакет параметров.
use crate::widgets::clip::{ClipChipParams, clip_chip};
// Импортируем кастомный слайдер зума той же школы, что и инспектор.
use crate::widgets::chrome::track_slider;

// Переводим длительность в ширину полосы таймлайна.
// Это единственное место, где время документа становится пикселями экрана.
fn duration_to_width(
    // Длительность или позиция документа.
    time: Time,
    // Текущий зум таймлайна в пикселях на секунду.
    pixels_per_second: f32,
) -> f32 {
    // Секунды здесь нужны только для геометрии: документ хранит тики.
    time.as_secs_f64() as f32 * pixels_per_second
}

// Переводим целую секунду линейки в точное время документа.
fn whole_second(second: i64) -> Time {
    // Умножаем номер секунды на размер секунды в тиках.
    Time::from_ticks(second * TICKS_PER_SECOND)
}

// Считаем паузу между курсором отрисовки и началом клипа.
fn gap_between(
    // Конец предыдущего клипа на таймлайне.
    cursor: Time,
    // Начало следующего клипа.
    start: Time,
) -> Time {
    // Перекрытие клипов не даёт отрицательной паузы: она не может быть меньше нуля.
    Time::from_ticks((start.ticks() - cursor.ticks()).max(0))
}

// Просим удалить выбранный клип одной командой.
// Панель не меняет проект: она отправляет намерение, а решает владелец документа.
fn request_delete_selected_clip(
    // Состояние интерфейса: выделение и объяснение отказа.
    state: &mut UiState,
    // Список действий кадра, который панель вернёт слою приложения.
    actions: &mut Vec<EditorAction>,
) {
    // Без выбора нет цели удаления, поэтому объясняем отказ вместо тихого no-op.
    let Some(clip_id) = state.selected_clip else {
        state.notify("Select a clip before deleting it.");
        return;
    };
    // Отправляем команду удаления по устойчивому идентификатору.
    actions.push(EditorAction::Command(EditorCommand::DeleteClip {
        clip: clip_id,
    }));
}

// Просим разрезать конкретный клип в позиции плейхеда.
fn request_split_clip(
    // Список действий кадра, который панель вернёт слою приложения.
    actions: &mut Vec<EditorAction>,
    // Позиция разреза: время плейхеда.
    at: Time,
    // Клип, который пользователь выбрал кликом.
    clip_id: ClipId,
) {
    // Отправляем команду разреза: новый идентификатор правой части выдаст документ.
    actions.push(EditorAction::Command(EditorCommand::SplitClip {
        clip: clip_id,
        at,
    }));
}

// Просим изменить состояние дорожки одной командой.
fn request_track_state(
    // Список действий кадра, который панель вернёт слою приложения.
    actions: &mut Vec<EditorAction>,
    // Дорожка, состояние которой меняется.
    track_id: TrackId,
    // Какое состояние и его целевое значение.
    state: TrackState,
) {
    // Отправляем команду состояния дорожки по устойчивому идентификатору.
    actions.push(EditorAction::Command(EditorCommand::SetTrackState {
        track: track_id,
        state,
    }));
}

// Доступность кнопок истории правок: её считает владелец документа, а панель только показывает.
// Пока открыт жест, история недоступна: предпросмотр ещё не стал записью, отменять нечего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryButtons {
    // Можно ли отменить последнее изменение.
    pub undo: Availability,
    // Можно ли повторить отменённое изменение.
    pub redo: Availability,
}

// Рисуем квадратную кнопку тулбара с рисованной иконкой.
// Возвращаем `true`, только если кнопка доступна и нажата (мышью или клавиатурой):
// недоступная кнопка не выполняет действие и объясняет причину в подсказке.
fn toolbar_button(
    ui: &mut Ui,
    kind: TimelineIconKind,
    tooltip: &str,
    selection: Selection,
    // Доступность кнопки вместе с причиной: её считает владелец состояния.
    availability: Availability,
    config: &AppConfig,
) -> bool {
    // Место под кнопку занимает общий слой контролов: у недоступной кнопки ввод выключен,
    // поэтому она не принимает ни мышь, ни клавиатурный фокус, ни Tab с Enter.
    let response = allocate_control(
        ui,
        Vec2::new(26.0, 26.0),
        // Чувствительность к клику остаётся постоянной: её нельзя менять между кадрами.
        Sense::click(),
        availability,
    );
    // Кнопка инструмента: активный инструмент подсвечен отметкой модели, а недоступность —
    // приглушёнными цветами, которые выбирает семейство контролов.
    let state = ControlState::of(&response, selection, availability);
    let style = ControlStyle::tool(&config.theme);
    let painter = ui.painter_at(response.rect);
    painter.rect_filled(response.rect, 4.0, style.fill(state));
    // Кольцо клавиатурного фокуса: видно, какая кнопка получит Enter с клавиатуры.
    painter.rect_stroke(
        response.rect,
        4.0,
        focus_stroke(&config.theme, state, 1.5),
        StrokeKind::Inside,
    );
    let square =
        eframe::egui::Rect::from_center_size(response.rect.center(), Vec2::new(15.0, 15.0));
    draw_timeline_icon(&painter, square, kind, style.text(state));
    // Доступное имя и роль: подпись и причина недоступности доходят до программы чтения с экрана.
    report_control_accessibility(&response, availability, tooltip);
    // Нажатие запоминаем до подсказки: обработчики подсказки забирают отклик себе.
    // Доступная кнопка получает и клик мыши, и Enter со Space при клавиатурном фокусе.
    let pressed = response.clicked();
    // Подсказка объясняет действие, а у выключенной кнопки — ещё и причину.
    match availability.reason() {
        // Недоступная кнопка объясняет, почему она сейчас не работает.
        Some(reason) => response.on_disabled_hover_text(format!("{tooltip}: {reason}")),
        // Доступная кнопка объясняет только действие.
        None => response.on_hover_text(tooltip),
    };
    // Нажатие доходит только от работающей кнопки: недоступная его не получает вовсе.
    pressed
}

// Объявить кнопку тулбара программе чтения с экрана: роль, доступность и подпись.
fn report_control_accessibility(response: &Response, availability: Availability, label: &str) {
    // Имя собирается только тогда, когда его спрашивают.
    response.widget_info(|| {
        // Кнопка с подписью и, для недоступной, с причиной недоступности.
        WidgetInfo::labeled(
            WidgetType::Button,
            availability.is_enabled(),
            accessible_label(label, availability),
        )
    });
}

// Рисуем мини-кнопку заголовка дорожки с иконкой 12 пикселей.
fn header_button(
    // Контекст заголовка дорожки.
    ui: &mut Ui,
    // Какой значок рисовать внутри.
    kind: TimelineIconKind,
    // Отметка кнопки по состоянию модели: включена ли дорожка или режим.
    selection: Selection,
    // Всплывающая подсказка.
    tooltip: &str,
    // Конфиг с цветами иконок.
    config: &AppConfig,
) -> bool {
    // Резервируем квадрат 22 на 22 с чувствительностью к клику.
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    // Берём живописца кнопки.
    let painter = ui.painter_at(rect);
    // Цвет значка несёт состояние: активное бирюзовое, спокойное приглушённое.
    let state = ControlState::of(&response, selection, Availability::enabled());
    let color = ControlStyle::tool(&config.theme).text(state);
    // Кольцо клавиатурного фокуса: видно, какая кнопка заголовка получит Enter.
    painter.rect_stroke(
        rect,
        3.0,
        focus_stroke(&config.theme, state, 1.5),
        StrokeKind::Inside,
    );
    // Готовим квадрат 12 на 12 под значок по центру.
    let square = eframe::egui::Rect::from_center_size(
        // Центр кнопки для значка.
        rect.center(),
        // Размер области значка.
        Vec2::new(12.0, 12.0),
    );
    // Рисуем значок выбранным цветом.
    draw_timeline_icon(&painter, square, kind, color);
    // Запоминаем клик до добавления всплывающей подсказки.
    let pressed = response.clicked();
    // Подпись кнопки узнаёт и программа чтения с экрана: значок ей ничего не говорит.
    report_control_accessibility(&response, Availability::enabled(), tooltip);
    // Вешаем подсказку на реально работающую кнопку.
    response.on_hover_text(tooltip);
    // Возвращаем действие вызывающему коду.
    pressed
}

// Выбираем высоту дорожки по её типу из конфига.
fn track_height(
    // Дорожка для проверки узости.
    track: &Track,
    // Конфиг с высотами дорожек.
    config: &AppConfig,
) -> f32 {
    // Проверяем, узкая ли дорожка.
    if track.is_narrow() {
        // Берём узкую высоту для текста и эффектов.
        config.layout.narrow_track_height
    } else {
        // Берём обычную высоту для видео и аудио.
        config.layout.track_height
    }
}

// Выбираем цвет клипа по типу дорожки из темы.
fn clip_color(
    // Тип дорожки для выбора цвета.
    kind: TrackKind,
    // Конфиг с палитрой клипов.
    config: &AppConfig,
) -> Color32 {
    // Выбираем цвет по варианту типа.
    match kind {
        // Видео заливаем синим из темы.
        TrackKind::Video => config.theme.clip_video,
        // Текст заливаем фиолетовым из темы.
        TrackKind::Text => config.theme.clip_text,
        // Аудио заливаем зелёным из темы.
        TrackKind::Audio => config.theme.clip_audio,
    }
}

// Рисуем нижнюю зону таймлайна и собираем действия, которые запросил пользователь.
// Панель не меняет документ: она читает его и возвращает типизированные действия.
pub fn show(
    // Контекст нижней панели.
    ui: &mut Ui,
    // Состояние зума, плейхеда и выделения.
    state: &mut UiState,
    // Конфиг с высотами дорожек и цветами клипов.
    config: &AppConfig,
    // Документ проекта: только чтение.
    document: &Project,
    // Доступность кнопок истории правок: её считает владелец документа.
    history: HistoryButtons,
) -> Vec<EditorAction> {
    // Действия кадра: панель собирает их, а применяет владелец документа.
    let mut actions: Vec<EditorAction> = Vec::new();
    // Запоминаем высоту тулбара из конфига вместо хардкода.
    let toolbar_height = config.layout.timeline_toolbar_height;
    // Длительность последовательности нужна тулбару, линейке, плейхеду и seek.
    let content_duration = document.content_duration();
    // Соотношение сторон кадра проекта нужно кадрам плёнки на клипах.
    let frame_aspect = document.settings().frame_size().aspect_ratio();
    // Рисуем тулбар таймлайна фиксированной высоты.
    ui.allocate_ui_with_layout(
        // Резервируем полную ширину и высоту тулбара.
        [ui.available_width(), toolbar_height].into(),
        // Выравниваем кнопки по левому центру строки.
        eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
        // Рисуем кнопки тулбара внутри строки.
        |row| {
            row.spacing_mut().item_spacing.x = 2.0;
            row.add_space(6.0);
            if toolbar_button(
                row,
                TimelineIconKind::Cursor,
                "Select clips",
                Selection::of(state.timeline.tool == TimelineTool::Select),
                Availability::enabled(),
                config,
            ) {
                state.timeline.select_tool(TimelineTool::Select);
            }
            // Кнопка отмены гаснет, когда отменять нечего или когда открыт жест.
            if toolbar_button(
                row,
                TimelineIconKind::Undo,
                "Undo",
                Selection::Normal,
                history.undo,
                config,
            ) {
                // Отмена идёт тем же маршрутом, что и правки документа.
                actions.push(EditorAction::Undo);
            }
            // Кнопка повтора гаснет, когда отменённых изменений нет.
            if toolbar_button(
                row,
                TimelineIconKind::Redo,
                "Redo",
                Selection::Normal,
                history.redo,
                config,
            ) {
                // Повтор идёт тем же маршрутом, что и отмена.
                actions.push(EditorAction::Redo);
            }
            if toolbar_button(
                row,
                TimelineIconKind::Split,
                "Split selected clip at playhead",
                Selection::of(state.timeline.tool == TimelineTool::Split),
                Availability::enabled(),
                config,
            ) {
                state.timeline.select_tool(TimelineTool::Split);
                state.notify("Click a clip to split it at the playhead.");
            }
            let _ = toolbar_button(
                row,
                TimelineIconKind::SplitLeft,
                "Split and delete left",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::SplitRight,
                "Split and delete right",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            if toolbar_button(
                row,
                TimelineIconKind::Delete,
                "Delete selected clip",
                Selection::Normal,
                Availability::enabled(),
                config,
            ) {
                request_delete_selected_clip(state, &mut actions);
            }
            if toolbar_button(
                row,
                TimelineIconKind::Marker,
                "Add marker at playhead",
                Selection::Normal,
                Availability::enabled(),
                config,
            ) {
                // Маркер ставится по точному времени плейхеда командой документа.
                actions.push(EditorAction::Command(EditorCommand::AddMarker {
                    // Позиция маркера — текущий плейхед.
                    at: state.player.playhead,
                }));
            }
            let _ = toolbar_button(
                row,
                TimelineIconKind::Freeze,
                "Freeze",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::Reverse,
                "Reverse",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::Mirror,
                "Mirror",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::Rotate,
                "Rotate",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::Crop,
                "Crop",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::Transcript,
                "Transcript",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::SplitScreen,
                "Split screens",
                Selection::Normal,
                Availability::enabled(),
                config,
            );
            row.with_layout(
                eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                |right| {
                    right.spacing_mut().item_spacing.x = 2.0;
                    right.add_space(8.0);
                    if toolbar_button(
                        right,
                        TimelineIconKind::ZoomIn,
                        "Zoom in",
                        Selection::Normal,
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.zoom_in();
                    }
                    // Кастомный слайдер вместо стандартного egui::Slider.
                    let _ = track_slider(
                        right,
                        &mut state.timeline.pixels_per_second,
                        0.5..=16.0,
                        90.0,
                        // Подпись нужна программе чтения с экрана: значков рядом с дорожкой нет.
                        "Timeline zoom",
                        config,
                    );
                    if toolbar_button(
                        right,
                        TimelineIconKind::ZoomOut,
                        "Zoom out",
                        Selection::Normal,
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.zoom_out();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Fit,
                        "Zoom to fit timeline",
                        Selection::Normal,
                        Availability::enabled(),
                        config,
                    ) {
                        // Вписываем длительность содержимого проекта, а не хранимый размер линейки.
                        state.timeline.fit(
                            right.available_width().max(400.0),
                            document.content_duration(),
                        );
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::PreviewAxis,
                        "Preview axis",
                        Selection::of(state.timeline.preview_axis),
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.toggle_preview_axis();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Link,
                        "Linkage",
                        Selection::of(state.timeline.linked_tracks),
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.toggle_linked_tracks();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Snap,
                        "Autosnapping",
                        Selection::of(state.timeline.snapping),
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.toggle_snapping();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Magnet,
                        "Main track magnet",
                        Selection::of(state.timeline.main_magnet),
                        Availability::enabled(),
                        config,
                    ) {
                        state.timeline.toggle_main_magnet();
                    }
                    let _ = toolbar_button(
                        right,
                        TimelineIconKind::Mic,
                        "Voiceover",
                        Selection::Normal,
                        Availability::enabled(),
                        config,
                    );
                },
            );
        },
    );
    // Показываем результат команды, чтобы ошибки не пропадали молча.
    ui.add_space(1.0);
    // Считаем ширину области клипов по длительности содержимого и зуму.
    let clips_width = duration_to_width(content_duration, state.timeline.pixels_per_second);
    // Рисуем линейку и дорожки в одном двойном скролле для синхронности.
    eframe::egui::ScrollArea::both()
        // Даём скроллу свой id, чтобы не делил состояние с библиотекой.
        .id_salt("timeline_body")
        // Показываем тело таймлайна внутри скролла.
        .show(ui, |body| {
            // Запоминаем верх линейки: от него начинается вертикаль плейхеда.
            let ruler_top = body.cursor().min.y;
            // Рисуем строку линейки времени.
            body.horizontal(|ruler| {
                // Резервируем ячейку под колонку заголовков.
                ruler.allocate_ui_with_layout(
                    // Размер ячейки из конфига.
                    [config.layout.track_header_width, config.layout.ruler_height].into(),
                    // Выравниваем подпись по левому центру.
                    eframe::egui::Layout::left_to_right(eframe::egui::Align::Center),
                    // Рисуем короткое время плейхеда.
                    |cell| {
                        // Выводим время форматом мм:сс.
                        cell.label(format_timecode_short(state.player.playhead));
                    },
                );
                // Резервируем область линейки с кликом для перемещения плейхеда.
                let (rect, response) = ruler.allocate_exact_size(
                    // Ширина области по длительности, высота из конфига.
                    Vec2::new(clips_width.max(200.0), config.layout.ruler_height),
                    // Чувствительность к клику для seek.
                    Sense::click(),
                );
                // Берём живописца линейки.
                let painter = ruler.painter_at(rect);
                // Берём видимую скроллом часть линейки, чтобы не рисовать весь проект.
                let visible = painter.clip_rect().intersect(rect);
                // Переводим левый край видимой части в первую секунду.
                let first_second = (((visible.left() - rect.left())
                    / state.timeline.pixels_per_second)
                    .floor() as i64)
                    .max(0);
                // Переводим правый край видимой части в последнюю секунду.
                let last_second = (((visible.right() - rect.left())
                    / state.timeline.pixels_per_second)
                    .ceil() as i64)
                    // Линейка не заходит дальше конца содержимого проекта.
                    .min(content_duration.as_secs_f64() as i64);
                // Рисуем минутные подписи и короткие десятки секунд без наложения текста.
                for second in first_second..=last_second.max(first_second) {
                    // Считаем горизонталь метки от начала области.
                    let x = rect.left() + second as f32 * state.timeline.pixels_per_second;
                    // Каждую минуту рисуем высокую риску с подписью.
                    if second % 60 == 0 {
                        // Рисуем высокую риску метки.
                        painter.line_segment(
                            // Риска от низа области вверх.
                            [
                                Pos2::new(x, rect.bottom()),
                                Pos2::new(x, rect.bottom() - 8.0),
                            ],
                            // Серая линия риски.
                            eframe::egui::Stroke::new(1.0, config.theme.text_secondary),
                        );
                        // Рисуем подпись метки форматом мм:сс.
                        painter.text(
                            // Позиция подписи правее риски.
                            Pos2::new(x + 3.0, rect.top() + 2.0),
                            // Якорим текст по левому верху.
                            Align2::LEFT_TOP,
                            // Форматируем подпись короткой строкой.
                            format_timecode_short(whole_second(second)),
                            // Шрифт 10 пунктов.
                            FontId::proportional(10.0),
                            // Приглушённый цвет меток.
                            config.theme.text_secondary,
                        );
                    } else if second % 10 == 0 {
                        // Рисуем короткую риску промежуточных десяти секунд.
                        painter.line_segment(
                            // Короткая риска от низа области.
                            [
                                Pos2::new(x, rect.bottom()),
                                Pos2::new(x, rect.bottom() - 4.0),
                            ],
                            // Более тёмная линия риски.
                            eframe::egui::Stroke::new(1.0, config.theme.card_bg),
                        );
                    }
                }
                // Рисуем маркеры проекта поверх обычных рисок линейки.
                for marker in document.markers() {
                    // Переводим время маркера в горизонтальную координату линейки.
                    let x = rect.left()
                        + duration_to_width(marker.at(), state.timeline.pixels_per_second);
                    // Маркер выделяется короткой циановой линией.
                    painter.line_segment(
                        [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                        eframe::egui::Stroke::new(2.0, config.theme.accent_teal),
                    );
                }
                // Если кликнули по линейке, двигаем плейхед к месту клика.
                if response.clicked() {
                    // Читаем позицию последнего клика мыши.
                    if let Some(pos) = ruler.pointer_interact_pos() {
                        // Переводим пиксели в секунды: экран снова становится временем только здесь.
                        let seconds =
                            ((pos.x - rect.left()) / state.timeline.pixels_per_second) as f64;
                        // Переводим секунды в точное время документа без догадок.
                        if let Ok(position) = Time::try_from_secs_f64(seconds) {
                            // Устанавливаем плейхед с границами длительности последовательности.
                            state.player.set_playhead(position, content_duration);
                        }
                    }
                }
            });
            // Создаём свободную область между линейкой и клипами, как у референса.
            let body_top = body.cursor().min.y;
            // Перебираем дорожки документа: команды адресуются их идентификаторами.
            for track in document.tracks() {
                // Выбираем высоту по типу дорожки.
                let height = track_height(track, config);
                // Рисуем одну строку дорожки горизонтально.
                body.horizontal(|row| {
                    // Рисуем заголовок дорожки фиксированной ширины.
                    row.allocate_ui_with_layout(
                        // Размер ячейки заголовка из конфига.
                        [config.layout.track_header_width, height].into(),
                        // Раскладываем заголовок сверху вниз двумя рядами.
                        eframe::egui::Layout::top_down(eframe::egui::Align::Min),
                        // Рисуем имя, кнопки и подпись заголовка.
                        |title| {
                            title.spacing_mut().item_spacing.y = 0.0;
                            let kind_icon = match track.kind() {
                                TrackKind::Video => TimelineIconKind::Film,
                                TrackKind::Text => TimelineIconKind::Transcript,
                                TrackKind::Audio => TimelineIconKind::Volume,
                            };
                            title.horizontal(|row| {
                                row.spacing_mut().item_spacing.x = 0.0;
                                let _ = header_button(
                                    row,
                                    kind_icon,
                                    Selection::Normal,
                                    track.name(),
                                    config,
                                );
                                if header_button(
                                    row,
                                    TimelineIconKind::Lock,
                                    Selection::of(track.locked()),
                                    "Lock / unlock track",
                                    config,
                                ) {
                                    // Замок просит обратное текущему состояние дорожки.
                                    request_track_state(
                                        &mut actions,
                                        track.id(),
                                        TrackState::Lock(!track.locked()),
                                    );
                                }
                                if header_button(
                                    row,
                                    TimelineIconKind::Eye,
                                    Selection::of(track.visible()),
                                    "Show / hide track",
                                    config,
                                ) {
                                    // Глаз просит обратное текущей видимости.
                                    request_track_state(
                                        &mut actions,
                                        track.id(),
                                        TrackState::Visibility(!track.visible()),
                                    );
                                }
                                if track.kind() == TrackKind::Audio
                                    && header_button(
                                        row,
                                        TimelineIconKind::Volume,
                                        Selection::of(!track.muted()),
                                        "Mute / unmute track",
                                        config,
                                    )
                                {
                                    // Динамик просит обратное текущему приглушению.
                                    request_track_state(
                                        &mut actions,
                                        track.id(),
                                        TrackState::Muted(!track.muted()),
                                    );
                                }
                                let _ = header_button(
                                    row,
                                    TimelineIconKind::More,
                                    Selection::Normal,
                                    "More",
                                    config,
                                );
                            });
                            if track.kind() == TrackKind::Video {
                                title.colored_label(config.theme.text_secondary, "Cover");
                            }
                        },
                    );
                    // Рисуем клипы дорожки с отступами по времени.
                    row.horizontal(|row| {
                        // Ведём курсор времени от нуля дорожки.
                        let mut cursor = Time::ZERO;
                        // Перебираем клипы дорожки: выделение и команды идут по идентификатору.
                        for clip in track.clips() {
                            // Считаем паузу перед клипом в пикселях.
                            let gap = duration_to_width(
                                // Пауза считается по точному времени, а не по индексам.
                                gap_between(cursor, clip.start()),
                                // Зум таймлайна переводит время в пиксели.
                                state.timeline.pixels_per_second,
                            );
                            // Добавляем пустое место паузы.
                            row.add_space(gap);
                            // Считаем ширину клипа по длительности и зуму.
                            let width = duration_to_width(
                                // Длительность клипа приходит из документа.
                                clip.duration(),
                                // Зум таймлайна переводит время в пиксели.
                                state.timeline.pixels_per_second,
                            );
                            // Проверяем выделение по устойчивому идентификатору клипа.
                            let selection = Selection::of(state.is_clip_selected(clip.id()));
                            // Рисуем плашку клипа пакетом параметров.
                            let response = clip_chip(
                                row,
                                ClipChipParams {
                                    // Передаём данные клипа.
                                    clip,
                                    // Передаём тип дорожки.
                                    kind: track.kind(),
                                    // Передаём ширину по зуму.
                                    width,
                                    // Передаём высоту за вычетом отступов.
                                    height: height - 8.0,
                                    // Передаём заливку по типу дорожки.
                                    fill: clip_color(track.kind(), config),
                                    // Передаём отметку выделения.
                                    selection,
                                    // Сдвиг силуэтов кадров идёт от идентификатора, а не от позиции.
                                    offset: clip.id().value() as usize,
                                    // Кадры плёнки повторяют соотношение сторон кадра проекта.
                                    frame_aspect,
                                    // Передаём конфиг для рамки.
                                    config,
                                },
                            );
                            // По клику переключаем выделение клипа.
                            if response.clicked() {
                                // Разрез требует второго явного действия: клик по конкретному клипу.
                                if state.timeline.tool == TimelineTool::Split {
                                    // Отправляем команду разреза в позиции плейхеда.
                                    request_split_clip(
                                        &mut actions,
                                        state.player.playhead,
                                        clip.id(),
                                    );
                                    // После команды возвращаем безопасный инструмент выбора.
                                    state.timeline.select_tool(TimelineTool::Select);
                                    // Не переключаем выделение тем же кликом-разрезом.
                                    continue;
                                }
                                // Если клип уже выбран, снимаем выделение.
                                if selection.is_selected() {
                                    // Убираем выделение осмысленным методом.
                                    state.clear_selection();
                                } else {
                                    // Запоминаем выделение по идентификатору клипа.
                                    state.select_clip(clip.id());
                                }
                            }
                            // Двигаем курсор времени к концу клипа.
                            cursor = clip.end();
                        }
                        // Добиваем строку до полной ширины области.
                        let remainder = (clips_width
                            - duration_to_width(cursor, state.timeline.pixels_per_second))
                        .max(0.0);
                        // Добавляем пустое место до конца области.
                        row.add_space(remainder);
                    });
                });
                // Рисуем тонкий разделитель между дорожками.
            }
            // Запоминаем низ тела дорожек для плейхеда.
            let body_bottom = body.cursor().min.y;
            // Читаем отступ между заголовком и клипами из стиля.
            let gap = body.spacing().item_spacing.x;
            // Считаем горизонталь плейхеда от начала области клипов.
            let x = body.cursor().min.x
                + config.layout.track_header_width
                + gap
                + duration_to_width(state.player.playhead, state.timeline.pixels_per_second);
            // Достаём рисовальщик текущего слоя.
            let painter = body.painter();
            // Рисуем белую линию плейхеда через линейку и дорожки.
            painter.line_segment(
                [Pos2::new(x, ruler_top), Pos2::new(x, body_bottom)],
                eframe::egui::Stroke::new(1.5, Color32::WHITE),
            );
            let handle_top = ruler_top;
            painter.add(eframe::egui::Shape::convex_polygon(
                vec![
                    Pos2::new(x - 6.0, handle_top),
                    Pos2::new(x + 6.0, handle_top),
                    Pos2::new(x, handle_top + 10.0),
                ],
                Color32::WHITE,
                eframe::egui::Stroke::NONE,
            ));
            let _ = body_top;
        });
    // Возвращаем действия кадра: применяет их владелец документа в слое приложения.
    actions
}

// Тесты тулбара таймлайна: доступность кнопок видна и мыши, и клавиатуре.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{Fixture, FixtureId};
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, Rect};

    // Кнопка отмены стоит второй: сразу после выбора курсора.
    const UNDO_BUTTON_INDEX: usize = 1;
    // Отступ строки тулбара от левого края панели.
    const ROW_PADDING: f32 = 6.0;
    // Размер квадратной кнопки тулбара.
    const BUTTON_SIZE: f32 = 26.0;
    // Зазор между кнопками строки.
    const BUTTON_SPACING: f32 = 2.0;
    // Размер кадра теста: тулбару нужна ширина строки, остальное неважно.
    const FRAME_SIZE: Vec2 = Vec2::new(900.0, 200.0);

    // Собираем нажатие клавиши без модификаторов.
    fn key_press(key: Key) -> Vec<Event> {
        vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        }]
    }

    // Собираем события мыши: перевести курсор в точку и нажать или отпустить кнопку.
    fn pointer_events(at: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            },
        ]
    }

    // Считаем центр кнопки тулбара по её номеру: кнопки идут слева направо.
    // Размеры строки берём из тех же значений конфига, с которыми идёт прогон кадров.
    fn button_center(index: usize) -> Pos2 {
        // Тулбар занимает верх кадра: кнопки выровнены по центру его высоты.
        let y = AppConfig::default().layout.timeline_toolbar_height / 2.0;
        // Центр кнопки по горизонтали.
        let x = ROW_PADDING + index as f32 * (BUTTON_SIZE + BUTTON_SPACING) + BUTTON_SIZE / 2.0;
        Pos2::new(x, y)
    }

    // Прогоняем заданные кадры одного тулбара и собираем действия панели.
    // Ничего кроме тулбара в кадре не рисуется: обход клавиатуры ограничен его кнопками.
    fn run_toolbar(undo: Availability, frames: Vec<Vec<Event>>) -> Vec<EditorAction> {
        // Документ эталонного набора: тулбару он нужен на чтение.
        let (project, _library) = Fixture::load(FixtureId::Demo).into_parts();
        // Конфиг с цветами и высотами панели.
        let config = AppConfig::default();
        // Состояние таймлайна: инструмент, зум, переключатели режимов.
        let mut state = UiState::default();
        // Контекст один на все кадры: фокус и нажатия живут в нём.
        let context = Context::default();
        // Действия, собранные всеми кадрами.
        let mut collected = Vec::new();
        for events in frames {
            // Ввод кадра: экран задан, окно в фокусе.
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, FRAME_SIZE)),
                time: Some(0.0),
                events,
                focused: true,
                ..RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                // Тулбар занимает весь кадр теста.
                let mut toolbar = ui.new_child(
                    eframe::egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(Pos2::ZERO, FRAME_SIZE)),
                );
                // Показываем тулбар с заданной доступностью кнопки истории.
                collected.extend(show(
                    &mut toolbar,
                    &mut state,
                    &config,
                    &project,
                    HistoryButtons { undo, redo: undo },
                ));
            });
            // Текстуры в тесте не рисуются, но egui требует их подтверждения.
            output.textures_delta.clear();
        }
        // Отдаём собранные действия вызывающему коду.
        collected
    }

    // Проверяем, что клик по недоступной кнопке отмены не доходит до панели.
    #[test]
    fn unavailable_undo_ignores_mouse_click() {
        // Нажимаем и отпускаем кнопку отмены: она выключена.
        let actions = run_toolbar(
            Availability::disabled("Nothing to undo"),
            vec![
                Vec::new(),
                pointer_events(button_center(UNDO_BUTTON_INDEX), true),
                pointer_events(button_center(UNDO_BUTTON_INDEX), false),
            ],
        );
        // Ни одного действия кнопка не породила.
        assert!(
            actions.is_empty(),
            "недоступная кнопка отменила правку: {actions:?}"
        );
    }

    // Проверяем, что Tab и Enter не доходят до недоступной кнопки отмены.
    #[test]
    fn unavailable_undo_ignores_keyboard() {
        // Tab переводит фокус на выбор курсора, второй Tab — на кнопку отмены, Enter её нажимает.
        let actions = run_toolbar(
            Availability::disabled("Nothing to undo"),
            vec![
                Vec::new(),
                key_press(Key::Tab),
                key_press(Key::Tab),
                key_press(Key::Enter),
            ],
        );
        // Клавиатура не получила действия: недоступная кнопка выключена и в обходе фокуса.
        assert!(
            !actions.contains(&EditorAction::Undo),
            "недоступная кнопка отмены сработала с клавиатуры: {actions:?}"
        );
    }

    // Проверяем, что доступная кнопка отмены отвечает и мыши, и клавиатуре.
    #[test]
    fn available_undo_answers_mouse_and_keyboard() {
        // Клик по доступной кнопке отмены.
        let mouse = run_toolbar(
            Availability::enabled(),
            vec![
                Vec::new(),
                pointer_events(button_center(UNDO_BUTTON_INDEX), true),
                pointer_events(button_center(UNDO_BUTTON_INDEX), false),
            ],
        );
        // Мышь получила ту же отмену, что и остальные панели.
        assert!(
            mouse.contains(&EditorAction::Undo),
            "клик не дал отмены: {mouse:?}"
        );
        // Tab переводит фокус, Enter нажимает кнопку с клавиатуры.
        let keys = run_toolbar(
            Availability::enabled(),
            vec![
                Vec::new(),
                key_press(Key::Tab),
                key_press(Key::Tab),
                key_press(Key::Enter),
            ],
        );
        // Клавиатура даёт тот же результат, что и мышь: маршрут действия один.
        assert!(
            keys.contains(&EditorAction::Undo),
            "клавиатура не дала отмены: {keys:?}"
        );
    }
}
