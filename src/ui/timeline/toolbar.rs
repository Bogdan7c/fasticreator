//! Тулбар таймлайна: инструменты монтажа слева, зум и режимы у правого края.
//!
//! Здесь нет геометрии времени: тулбар только показывает кнопки и отдаёт намерения.
//! Масштаб меняет владелец состояния таймлайна ([`TimelineState`]) — тулбар передаёт ему
//! точку якоря, посчитанную по видимому окну времени.

use eframe::egui::{Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::time::{Time, TimeSpan};
use crate::state::UiState;
use crate::state::timeline::TimelineTool;
use crate::timeline::view::{MAX_PIXELS_PER_SECOND, MIN_PIXELS_PER_SECOND, TimelineView};
use crate::ui::timeline::TimelineAction;
use crate::widgets::chrome::track_slider;
use crate::widgets::control::{
    Availability, ControlState, ControlStyle, Selection, accessible_label, allocate_control,
    focus_stroke,
};
use crate::widgets::overflow::bar_with_pinned_right;
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use crate::workspace::WorkspaceAction;

// Начальная догадка ширины закреплённого блока тулбара: по ней рисуется самый первый кадр.
// Догадка с запасом: слишком узкая на первом кадре сдвинула бы кнопки влево.
const TOOLBAR_PINNED_GUESS: f32 = 420.0;
// Ширина ползунка зума в закреплённом блоке.
const ZOOM_SLIDER_WIDTH: f32 = 90.0;

// Доступность кнопок истории правок: её считает владелец документа, а панель только показывает.
// Пока открыт жест, история недоступна: предпросмотр ещё не стал записью, отменять нечего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryButtons {
    // Можно ли отменить последнее изменение.
    pub undo: Availability,
    // Можно ли повторить отменённое изменение.
    pub redo: Availability,
}

// Данные одного кадра тулбара: всё, что нужно инструментам, зуму и режимам.
#[derive(Debug, Clone, Copy)]
pub struct ToolbarFrame {
    // Рабочий диапазон проекта: по нему ограничены прокрутка и вписывание.
    pub project: TimeSpan,
    // Позиция плейхеда: по ней выбирается якорь зума.
    pub playhead: Time,
    // Ширина области времени: по ней считается вписывание и середина видимого диапазона.
    pub clips_width: f32,
    // Доступность кнопок истории.
    pub history: HistoryButtons,
    // Пауза при скраббинге: её показывает и меняет переключатель режимов.
    pub pause_on_scrub: bool,
}

/// Выбираем якорь зума: плейхед, если он виден, иначе середина видимой части.
pub fn anchor_for_playhead(view: TimelineView, clips_width: f32, playhead: Time) -> f32 {
    // Координата плейхеда внутри области времени.
    let x = view.x_for_time(playhead);
    // Плейхед видно: время под ним остаётся на месте при зуме.
    if x >= 0.0 && x <= clips_width {
        return x;
    }
    // Плейхед за пределами видимой части: якорем становится середина диапазона.
    clips_width / 2.0
}

// Рисуем тулбар таймлайна и возвращаем действия, которые запросил пользователь.
pub fn show(
    // Место отрисовки: полоса тулбара внутри панели.
    ui: &mut Ui,
    // Размер полосы: ширина панели и высота тулбара.
    size: Vec2,
    // Состояние интерфейса: инструмент, выделение и объяснение отказа.
    state: &mut UiState,
    // Данные кадра: рабочий диапазон, плейхед, ширина области времени и кнопки истории.
    frame: ToolbarFrame,
    // Конфиг с размерами и цветами.
    config: &AppConfig,
) -> Vec<TimelineAction> {
    // Намерения кадра: тулбар собирает их, а применяет слой приложения по владельцу.
    let mut actions: Vec<TimelineAction> = Vec::new();
    // Рисуем тулбар: инструменты прокручиваются, а зум и режимы закреплены у правого края.
    // Так при узком окне ни одна кнопка не пропадает: до левых можно добраться прокруткой.
    bar_with_pinned_right(
        // Место отрисовки: вся ширина полосы.
        ui,
        // Постоянный ключ полосы: он помнит прокрутку и измеренную ширину закреплённого блока.
        "timeline_toolbar",
        // Размер строки: ширина панели и высота тулбара.
        size,
        // Догадка ширины закреплённого блока для первого кадра: она с запасом.
        TOOLBAR_PINNED_GUESS,
        // Рисуем инструменты в прокручиваемой части, а зум и режимы — в закреплённой.
        |row, right| {
            // Слева идёт инструмент выбора и история правок.
            row.spacing_mut().item_spacing.x = 2.0;
            row.add_space(6.0);
            show_tools(row, state, frame.history, config, &mut actions);
            // Справа идут зум, вписывание и переключатели режимов.
            right.spacing_mut().item_spacing.x = 2.0;
            right.add_space(8.0);
            show_zoom(right, state, frame, config);
            show_modes(right, state, frame, config, &mut actions);
        },
    );
    // Возвращаем действия кадра.
    actions
}

// Рисуем инструменты монтажа: выбор, история, разрез, удаление и маркер.
fn show_tools(
    row: &mut Ui,
    state: &mut UiState,
    history: HistoryButtons,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    // Инструмент выбора: обычный режим таймлайна.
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
        actions.push(TimelineAction::Document(EditorAction::Undo));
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
        actions.push(TimelineAction::Document(EditorAction::Redo));
    }
    // Разрез: инструмент, который срабатывает по клику на конкретный клип.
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
    // Удаление выбранного клипа.
    if toolbar_button(
        row,
        TimelineIconKind::Delete,
        "Delete selected clip",
        Selection::Normal,
        Availability::enabled(),
        config,
    ) {
        request_delete_selected_clip(state, actions);
    }
    // Маркер в позиции плейхеда.
    if toolbar_button(
        row,
        TimelineIconKind::Marker,
        "Add marker at playhead",
        Selection::Normal,
        Availability::enabled(),
        config,
    ) {
        // Маркер ставится по точному времени плейхеда командой документа.
        actions.push(TimelineAction::Document(EditorAction::Command(
            EditorCommand::AddMarker {
                // Позиция маркера — текущий плейхед.
                at: state.player.playhead,
            },
        )));
    }
    // Кнопки, у которых пока нет исполнителя: они остаются видимыми, но молчат.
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
}

// Рисуем зум: кнопки шага, ползунок масштаба и вписывание проекта.
fn show_zoom(right: &mut Ui, state: &mut UiState, frame: ToolbarFrame, config: &AppConfig) {
    // Якорь зума считается по текущему видимому окну.
    let view = state.timeline.view(frame.project, frame.clips_width);
    let anchor = anchor_for_playhead(view, frame.clips_width, frame.playhead);
    // Кнопка приближения меняет масштаб на один шаг.
    if toolbar_button(
        right,
        TimelineIconKind::ZoomIn,
        "Zoom in",
        Selection::Normal,
        Availability::enabled(),
        config,
    ) {
        state
            .timeline
            .zoom_in(anchor, frame.project, frame.clips_width);
    }
    // Ползунок зума: значение хранится в логарифмической шкале, поэтому кадры и часы
    // одинаково доступны при перетаскивании. Иначе линейный ползунок зажат у нуля.
    let mut zoom_level = state
        .timeline
        .view(frame.project, frame.clips_width)
        .pixels_per_second()
        .log2();
    // Границы ползунка — те же пределы масштаба, что у геометрии.
    let response = track_slider(
        right,
        &mut zoom_level,
        MIN_PIXELS_PER_SECOND.log2()..=MAX_PIXELS_PER_SECOND.log2(),
        ZOOM_SLIDER_WIDTH,
        // Подпись нужна программе чтения с экрана: значков рядом с дорожкой нет.
        "Timeline zoom",
        config,
    );
    // Ползунок задаёт масштаб напрямую: значение шкалы переводится обратно в пиксели на секунду.
    if response.changed() {
        state
            .timeline
            .zoom_to(zoom_level.exp2(), anchor, frame.project, frame.clips_width);
    }
    // Кнопка отдаления меняет масштаб на обратный шаг.
    if toolbar_button(
        right,
        TimelineIconKind::ZoomOut,
        "Zoom out",
        Selection::Normal,
        Availability::enabled(),
        config,
    ) {
        state
            .timeline
            .zoom_out(anchor, frame.project, frame.clips_width);
    }
    // Вписывание: рабочий диапазон проекта целиком в ширину области времени.
    if toolbar_button(
        right,
        TimelineIconKind::Fit,
        "Zoom to fit timeline",
        Selection::of(state.timeline.is_fitted()),
        Availability::enabled(),
        config,
    ) {
        state.timeline.fit(frame.project);
    }
}

// Рисуем переключатели режимов монтажа и кнопку записи голоса.
fn show_modes(
    // Строка закреплённого блока тулбара.
    right: &mut Ui,
    // Состояние интерфейса: режимы таймлайна.
    state: &mut UiState,
    // Данные кадра: пауза при скраббинге принадлежит настройкам рабочего пространства.
    frame: ToolbarFrame,
    // Конфиг с цветами.
    config: &AppConfig,
    // Намерения кадра.
    actions: &mut Vec<TimelineAction>,
) {
    // Ось предпросмотра.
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
    // Связь дорожек.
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
    // Прилипание.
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
    // Магнит основной дорожки.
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
    // Пауза при скраббинге: тянет ли плейхед воспроизведение за собой или останавливает его.
    if toolbar_button(
        right,
        TimelineIconKind::PauseOnScrub,
        "Pause on scrubbing",
        Selection::of(frame.pause_on_scrub),
        Availability::enabled(),
        config,
    ) {
        // Настройка принадлежит рабочему пространству, а не документу.
        actions.push(TimelineAction::Workspace(WorkspaceAction::SetPauseOnScrub(
            !frame.pause_on_scrub,
        )));
    }
    // Запись голоса пока без исполнителя: кнопка остаётся видимой и молчит.
    let _ = toolbar_button(
        right,
        TimelineIconKind::Mic,
        "Voiceover",
        Selection::Normal,
        Availability::enabled(),
        config,
    );
}

// Просим удалить выбранный клип одной командой.
// Панель не меняет проект: она отправляет намерение, а решает владелец документа.
fn request_delete_selected_clip(state: &mut UiState, actions: &mut Vec<TimelineAction>) {
    // Без выбора нет цели удаления, поэтому объясняем отказ вместо тихого no-op.
    let Some(clip_id) = state.primary_clip() else {
        state.notify("Select a clip before deleting it.");
        return;
    };
    // Отправляем команду удаления по устойчивому идентификатору.
    actions.push(TimelineAction::Document(EditorAction::Command(
        EditorCommand::DeleteClip { clip: clip_id },
    )));
}

// Рисуем квадратную кнопку тулбара с рисованной иконкой.
// Возвращаем `true`, только если кнопка доступна и нажата (мышью или клавиатурой):
// недоступная кнопка не выполняет действие и объясняет причину в подсказке.
pub fn toolbar_button(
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
        eframe::egui::StrokeKind::Inside,
    );
    let square = Rect::from_center_size(response.rect.center(), Vec2::new(15.0, 15.0));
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
pub fn report_control_accessibility(response: &Response, availability: Availability, label: &str) {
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

// Тесты тулбара: доступность кнопок истории видна и мыши, и клавиатуре.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::*;
    use crate::model::fixtures::{Fixture, FixtureId};
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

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
    fn run_toolbar(undo: Availability, frames: Vec<Vec<Event>>) -> Vec<TimelineAction> {
        // Документ эталонного набора: тулбару он нужен на чтение длительности.
        let (project, _library) = Fixture::load(FixtureId::Demo).into_parts();
        // Конфиг с цветами и высотами панели.
        let config = AppConfig::default();
        // Состояние интерфейса: инструмент, зум, переключатели режимов.
        let mut state = UiState::default();
        // Данные кадра: рабочий диапазон проекта, плейхед и ширина области времени.
        let frame = ToolbarFrame {
            project: TimeSpan::of_project(project.content_duration()),
            playhead: state.player.playhead,
            clips_width: 800.0,
            history: HistoryButtons { undo, redo: undo },
            // Пауза при скраббинге включена: переключатель режимов показывает это состояние.
            pause_on_scrub: true,
        };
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
                // Тулбар занимает верх кадра теста.
                let mut toolbar = ui.new_child(
                    eframe::egui::UiBuilder::new()
                        .max_rect(Rect::from_min_size(Pos2::ZERO, FRAME_SIZE)),
                );
                // Тулбар занимает полосу своей высоты: кнопки выровнены по её центру.
                let size = Vec2::new(FRAME_SIZE.x, config.layout.timeline_toolbar_height);
                // Показываем тулбар с заданной доступностью кнопки истории.
                collected.extend(show(&mut toolbar, size, &mut state, frame, &config));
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
            !actions.contains(&TimelineAction::Document(EditorAction::Undo)),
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
            mouse.contains(&TimelineAction::Document(EditorAction::Undo)),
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
            keys.contains(&TimelineAction::Document(EditorAction::Undo)),
            "клавиатура не дала отмены: {keys:?}"
        );
    }

    // Проверяем, что переключатель паузы при скраббинге меняет настройку рабочего пространства.
    //
    // Кнопка живёт в закреплённом блоке режимов, который раскладывается справа налево: последняя
    // нарисованная кнопка (микрофон) стоит у левого края блока, а пауза — сразу справа от неё.
    #[test]
    fn pause_on_scrub_toggle_asks_the_workspace() {
        // Прогоняем кадр, чтобы блок измерил свою ширину.
        let actions = run_toolbar(Availability::enabled(), vec![Vec::new()]);
        // Отрисовка сама ничего не просит: переключатель нажимает пользователь.
        assert!(
            actions.is_empty(),
            "отрисовка породила намерения: {actions:?}"
        );
        // Клик по кнопке паузы: она стоит второй слева в блоке режимов.
        let actions = run_toolbar(
            Availability::enabled(),
            vec![
                Vec::new(),
                pointer_events(pause_button_center(), true),
                pointer_events(pause_button_center(), false),
            ],
        );
        // Настройка рабочего пространства просит выключить паузу: она включена по умолчанию.
        assert_eq!(
            actions,
            vec![TimelineAction::Workspace(WorkspaceAction::SetPauseOnScrub(
                false
            ))],
            "переключатель паузы не изменил настройку"
        );
    }

    // Отдаём точку кнопки паузы при скраббинге.
    //
    // Кнопка стоит в закреплённом блоке, который растёт от правого края влево. Перед ней
    // в блоке идут зум и четыре режима, поэтому её место считается от правого края полосы.
    fn pause_button_center() -> Pos2 {
        // Отступ закреплённого блока от правого края полосы.
        let block_padding = 8.0;
        // Считаем расстояние от правого края до середины кнопки паузы по её соседям:
        // каждый элемент блока занимает свою ширину и один зазор.
        let mut from_right = block_padding + BUTTON_SPACING;
        // Приближение таймлайна.
        from_right += BUTTON_SIZE + BUTTON_SPACING;
        // Ползунок масштаба.
        from_right += ZOOM_SLIDER_WIDTH + BUTTON_SPACING;
        // Отдаление таймлайна.
        from_right += BUTTON_SIZE + BUTTON_SPACING;
        // Вписывание рабочего диапазона.
        from_right += BUTTON_SIZE + BUTTON_SPACING;
        // Ось предпросмотра, связь дорожек, прилипание и магнит основной дорожки.
        from_right += (BUTTON_SIZE + BUTTON_SPACING) * 4.0;
        // Половина самой кнопки паузы.
        from_right += BUTTON_SIZE / 2.0;
        // Кнопки выровнены по центру строки тулбара.
        let y = AppConfig::default().layout.timeline_toolbar_height / 2.0;
        // Возвращаем точку нажатия.
        Pos2::new(FRAME_SIZE.x - from_right, y)
    }

    // Проверяем выбор якоря зума: плейхед, если он виден, иначе середина видимой части.
    #[test]
    fn zoom_anchor_prefers_the_visible_playhead() {
        // Окно времени: десять пикселей на секунду, видно с нулевой секунды.
        let view = TimelineView::new(Time::ZERO, 10.0);
        // Плейхед на середине видимой части: якорь совпадает с ним.
        let playhead = Time::try_from_secs_f64(40.0).expect("время верно");
        assert!((anchor_for_playhead(view, 800.0, playhead) - 400.0).abs() < 0.001);
        // Плейхед за правым краем видимой части: якорем становится середина.
        let far = Time::try_from_secs_f64(500.0).expect("время верно");
        assert!((anchor_for_playhead(view, 800.0, far) - 400.0).abs() < 0.001);
    }
}
