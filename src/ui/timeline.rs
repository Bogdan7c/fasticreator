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
// Импортируем конфиг для размеров и цветов.
use crate::config::AppConfig;
// Импортируем корневое состояние и утилиты времени.
use crate::state::{UiState, format_timecode_short};
// Импортируем типы инструментов таймлайна из его подсостояния.
use crate::state::timeline::TimelineTool;
// Импортируем типы дорожек, дорожку и проект.
use crate::model::project::{Track, Project, TrackKind};
use crate::widgets::control::{ControlState, ControlStyle, InteractionPhase, Selection};
// Импортируем рисованные значки таймлайна.
use crate::widgets::timeline_icons::{
    TimelineIconKind, draw_timeline_icon
};
// Импортируем рисованную плашку клипа и пакет параметров.
use crate::widgets::clip::{ClipChipParams, clip_chip};
// Импортируем кастомный слайдер зума той же школы, что и инспектор.
use crate::widgets::chrome::track_slider;

// Команда, которую пользователь выполнил на заголовке одной дорожки.
#[derive(Debug, Clone, Copy)]
enum TrackAction {
    // Переключить видимость дорожки на холсте.
    Visibility,
    // Переключить блокировку её клипов.
    Lock,
    // Переключить приглушение аудиодорожки.
    Mute,
}

// Переводим точные причины отказа модели в короткий текст, видимый пользователю.
fn error_text(
    error: crate::model::project::ClipOpError
) -> &'static str {
    // Не сливаем разные ошибки в общий ложный успех.
    match error {
        // Индекс дорожки устарел после изменения проекта.
        crate::model::project::ClipOpError::TrackNotFound => "The track no longer exists.",
        // Индекс клипа устарел после изменения проекта.
        crate::model::project::ClipOpError::ClipNotFound => "The selected clip no longer exists.",
        // Пользователь пытается менять явно заблокированную дорожку.
        crate::model::project::ClipOpError::TrackLocked => "Unlock the track before editing it.",
        // Плейхед находится за пределами выбранного клипа.
        crate::model::project::ClipOpError::SplitPointOutsideClip => "Move the playhead inside the clip before splitting.",
    }
}

// Удаляем выбранный клип только по прямой команде с toolbar.
fn delete_selected_clip(
    state: &mut UiState,
    project: &mut Project,
) {
    // Без выбора нет цели удаления, поэтому объясняем отказ вместо тихого no-op.
    let Some((track_index, clip_index)) = state.selected_clip
    else {
        state.notify("Select a clip before deleting it.");
        return;
    };
    // Делегируем изменение модели проекту, который владеет клипами.
    match project.delete_clip(track_index, clip_index)
    {
        // После удаления больше не оставляем UI с висячим индексом.
        Ok(_) => {
            state.clear_selection();
            state.notify("Clip deleted.");
        }
        // Любую доменную ошибку делаем видимой в интерфейсе.
        Err(error) => state.notify(error_text(error)),
    }
}

// Разрезаем конкретный клип и выделяем появившуюся правую часть.
fn split_selected_clip(
    state: &mut UiState,
    project: &mut Project,
    track_index: usize,
    clip_index: usize,
) {
    // Передаём плейхед вместе с идентификатором клипа явной команде модели.
    match project.split_clip(track_index, clip_index, state.player.playhead_secs)
    {
        // Выделяем созданную часть, чтобы следующая команда была предсказуемой.
        Ok(right_index) => {
            state.select_clip(track_index, right_index);
            state.notify("Clip split at the playhead.");
        }
        // Любую доменную ошибку делаем видимой в интерфейсе.
        Err(error) => state.notify(error_text(error)),
    }
}

// Выполняем действие над дорожкой через методы модели после её отрисовки.
fn apply_track_action(
    state: &mut UiState,
    project: &mut Project,
    track_index: usize,
    action: TrackAction,
) {
    // Выбираем intent-method модели, соответствующий нажатой иконке.
    let result = match action {
        // Глаз меняет только видимость дорожки.
        TrackAction::Visibility => {
            project.toggle_track_visibility(track_index)
        }
        // Замок меняет только защиту от редактирования клипов.
        TrackAction::Lock => {
            project.toggle_track_lock(track_index)
        }
        // Динамик меняет только приглушение аудиодорожки.
        TrackAction::Mute => {
            project.toggle_track_mute(track_index)
        }
    };
    // Подтверждаем успех или показываем точную ошибку пользователю.
    match result {
        // Сообщаем, что действие действительно сохранено моделью.
        Ok(()) => state.notify("Track setting updated."),
        // Не игнорируем ошибку с устаревшим индексом или состоянием дорожки.
        Err(error) => state.notify(error_text(error)),
    }
}

// Рисуем квадратную кнопку тулбара с рисованной иконкой.
fn toolbar_button(
    ui: &mut Ui,
    kind: TimelineIconKind,
    tooltip: &str,
    selection: Selection,
    config: &AppConfig,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
    let painter = ui.painter_at(rect);
    // Кнопка инструмента: активный инструмент подсвечен отметкой модели.
    let state = ControlState::new(InteractionPhase::from_response(&response), selection);
    let style = ControlStyle::tool(&config.theme);
    painter.rect_filled(rect, 4.0, style.fill(state));
    let square = eframe::egui::Rect::from_center_size(rect.center(), Vec2::new(15.0, 15.0));
    let color = style.text(state);
    draw_timeline_icon(&painter, square, kind, color);
    response.on_hover_text(tooltip).clicked()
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
    let state = ControlState::new(InteractionPhase::from_response(&response), selection);
    let color = ControlStyle::tool(&config.theme).text(state);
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

// Рисуем нижнюю зону таймлайна.
pub fn show(
    // Контекст нижней панели.
    ui: &mut Ui,
    // Состояние зума, плейхеда и выделения.
    state: &mut UiState,
    // Конфиг с высотами дорожек и цветами клипов.
    config: &AppConfig,
    // Проект с дорожками и клипами для отрисовки.
    project: &mut Project,
) {
    // Запоминаем высоту тулбара из конфига вместо хардкода.
    let toolbar_height = config.layout.timeline_toolbar_height;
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
                config,
            ) {
                state.timeline.select_tool(TimelineTool::Select);
            }
            let _ = toolbar_button(row, TimelineIconKind::Undo, "Undo", Selection::Normal, config);
            let _ = toolbar_button(row, TimelineIconKind::Redo, "Redo", Selection::Normal, config);
            if toolbar_button(
                row,
                TimelineIconKind::Split,
                "Split selected clip at playhead",
                Selection::of(state.timeline.tool == TimelineTool::Split),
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
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::SplitRight,
                "Split and delete right",
                Selection::Normal,
                config,
            );
            if toolbar_button(
                row,
                TimelineIconKind::Delete,
                "Delete selected clip",
                Selection::Normal,
                config,
            ) {
                delete_selected_clip(state, project);
            }
            if toolbar_button(
                row,
                TimelineIconKind::Marker,
                "Add marker at playhead",
                Selection::Normal,
                config,
            ) {
                state.timeline.add_marker(state.player.playhead_secs);
            }
            let _ = toolbar_button(row, TimelineIconKind::Freeze, "Freeze", Selection::Normal, config);
            let _ = toolbar_button(row, TimelineIconKind::Reverse, "Reverse", Selection::Normal, config);
            let _ = toolbar_button(row, TimelineIconKind::Mirror, "Mirror", Selection::Normal, config);
            let _ = toolbar_button(row, TimelineIconKind::Rotate, "Rotate", Selection::Normal, config);
            let _ = toolbar_button(row, TimelineIconKind::Crop, "Crop", Selection::Normal, config);
            let _ = toolbar_button(
                row,
                TimelineIconKind::Transcript,
                "Transcript",
                Selection::Normal,
                config,
            );
            let _ = toolbar_button(
                row,
                TimelineIconKind::SplitScreen,
                "Split screens",
                Selection::Normal,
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
                        config,
                    );
                    if toolbar_button(
                        right,
                        TimelineIconKind::ZoomOut,
                        "Zoom out",
                        Selection::Normal,
                        config,
                    ) {
                        state.timeline.zoom_out();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Fit,
                        "Zoom to fit timeline",
                        Selection::Normal,
                        config,
                    ) {
                        state.timeline.fit(
                            right.available_width().max(400.0),
                            project.duration_secs,
                        );
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::PreviewAxis,
                        "Preview axis",
                        Selection::of(state.timeline.preview_axis),
                        config,
                    ) {
                        state.timeline.toggle_preview_axis();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Link,
                        "Linkage",
                        Selection::of(state.timeline.linked_tracks),
                        config,
                    ) {
                        state.timeline.toggle_linked_tracks();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Snap,
                        "Autosnapping",
                        Selection::of(state.timeline.snapping),
                        config,
                    ) {
                        state.timeline.toggle_snapping();
                    }
                    if toolbar_button(
                        right,
                        TimelineIconKind::Magnet,
                        "Main track magnet",
                        Selection::of(state.timeline.main_magnet),
                        config,
                    ) {
                        state.timeline.toggle_main_magnet();
                    }
                    let _ = toolbar_button(
                        right,
                        TimelineIconKind::Mic,
                        "Voiceover",
                        Selection::Normal,
                        config,
                    );
                },
            );
        },
    );
    // Показываем результат команды, чтобы ошибки не пропадали молча.
    ui.add_space(1.0);
    // Считаем ширину области клипов по длительности и зуму.
    let clips_width = project.duration_secs as f32 * state.timeline.pixels_per_second;
    // Запоминаем действие над дорожкой до конца immutable-отрисовки проекта.
    let mut track_action: Option<(usize, TrackAction)> = None;
    // Запоминаем разрез до конца immutable-отрисовки проекта.
    let mut split_clip: Option<(usize, usize)> = None;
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
                            cell.label(format_timecode_short(state.player.playhead_secs));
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
                    .min(project.duration_secs as i64);
                // Рисуем минутные подписи и короткие десятки секунд без наложения текста.
                for second in first_second..=last_second.max(first_second) {
                    // Считаем горизонталь метки от начала области.
                    let x = rect.left() + second as f32 * state.timeline.pixels_per_second;
                    // Каждую минуту рисуем высокую риску с подписью.
                    if second % 60 == 0 {
                        // Рисуем высокую риску метки.
                        painter.line_segment(
                            // Риска от низа области вверх.
                            [Pos2::new(x, rect.bottom()), Pos2::new(x, rect.bottom() - 8.0)],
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
                            format_timecode_short(second as f64),
                            // Шрифт 10 пунктов.
                            FontId::proportional(10.0),
                            // Приглушённый цвет меток.
                            config.theme.text_secondary,
                        );
                    } else if second % 10 == 0 {
                        // Рисуем короткую риску промежуточных десяти секунд.
                        painter.line_segment(
                            // Короткая риска от низа области.
                            [Pos2::new(x, rect.bottom()), Pos2::new(x, rect.bottom() - 4.0)],
                            // Более тёмная линия риски.
                            eframe::egui::Stroke::new(1.0, config.theme.card_bg),
                        );
                    }
                }
                // Рисуем созданные пользователем маркеры поверх обычных рисок линейки.
                for marker_secs in &state.timeline.markers_secs {
                    // Переводим время маркера в горизонтальную координату линейки.
                    let x = rect.left() + *marker_secs as f32 * state.timeline.pixels_per_second;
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
                        // Переводим пиксели в секунды от начала области.
                        let seconds =
                            (pos.x - rect.left()) / state.timeline.pixels_per_second;
                        // Устанавливаем плейхед с границами проекта.
                        state
                            .player
                            .set_playhead(seconds as f64, project.duration_secs);
                    }
                }
            });
            // Создаём свободную область между линейкой и клипами, как у референса.
            let body_top = body.cursor().min.y;
            // Перебираем дорожки с индексами для выделения.
            for (track_index, track) in project.tracks.iter().enumerate() {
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
                            let kind_icon = match track.kind {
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
                                    track.name.as_str(),
                                    config,
                                );
                                if header_button(
                                    row,
                                    TimelineIconKind::Lock,
                                    Selection::of(track.locked),
                                    "Lock / unlock track",
                                    config,
                                ) {
                                    track_action =
                                        Some((track_index, TrackAction::Lock));
                                }
                                if header_button(
                                    row,
                                    TimelineIconKind::Eye,
                                    Selection::of(track.visible),
                                    "Show / hide track",
                                    config,
                                ) {
                                    track_action =
                                        Some((track_index, TrackAction::Visibility));
                                }
                                if track.kind == TrackKind::Audio
                                    && header_button(
                                        row,
                                        TimelineIconKind::Volume,
                                        Selection::of(!track.muted),
                                        "Mute / unmute track",
                                        config,
                                    )
                                {
                                    track_action =
                                        Some((track_index, TrackAction::Mute));
                                }
                                let _ = header_button(
                                    row,
                                    TimelineIconKind::More,
                                    Selection::Normal,
                                    "More",
                                    config,
                                );
                            });
                            if track.kind == TrackKind::Video {
                                title.colored_label(
                                    config.theme.text_secondary,
                                    "Cover",
                                );
                            }
                        },
                    );
                    // Рисуем клипы дорожки с отступами по времени.
                    row.horizontal(|row| {
                        // Ведём курсор времени от нуля дорожки.
                        let mut cursor_secs = 0.0;
                        // Перебираем клипы с индексами для выделения.
                        for (clip_index, clip) in track.clips.iter().enumerate() {
                            // Считаем паузу перед клипом в пикселях.
                            let gap = ((clip.start_secs - cursor_secs).max(0.0) as f32)
                                * state.timeline.pixels_per_second;
                            // Добавляем пустое место паузы.
                            row.add_space(gap);
                            // Считаем ширину клипа по длительности и зуму.
                            let width = clip.duration_secs as f32
                                * state.timeline.pixels_per_second;
                            // Проверяем выделение через метод состояния.
                            let selection =
                                Selection::of(state.is_clip_selected(track_index, clip_index));
                            // Рисуем плашку клипа пакетом параметров.
                            let response = clip_chip(
                                row,
                                ClipChipParams {
                                    // Передаём данные клипа.
                                    clip,
                                    // Передаём тип дорожки.
                                    kind: track.kind,
                                    // Передаём ширину по зуму.
                                    width,
                                    // Передаём высоту за вычетом отступов.
                                    height: height - 8.0,
                                    // Передаём заливку по типу дорожки.
                                    fill: clip_color(track.kind, config),
                                    // Передаём отметку выделения.
                                    selection,
                                    // Передаём номер для сдвига кадров.
                                    offset: clip_index,
                                    // Передаём конфиг для рамки.
                                    config,
                                },
                            );
                            // По клику переключаем выделение клипа.
                            if response.clicked() {
                                // Разрез требует второго явного действия: клик по конкретному клипу.
                                if state.timeline.tool == TimelineTool::Split {
                                    // Откладываем изменение модели до завершения прохода отрисовки.
                                    split_clip = Some((track_index, clip_index));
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
                                    // Запоминаем выделение в состоянии.
                                    state.select_clip(track_index, clip_index);
                                }
                            }
                            // Двигаем курсор времени к концу клипа.
                            cursor_secs = clip.end_secs();
                        }
                        // Добиваем строку до полной ширины области.
                        let remainder = (clips_width
                            - cursor_secs as f32 * state.timeline.pixels_per_second)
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
                + state.player.playhead_secs as f32 * state.timeline.pixels_per_second;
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
    // Выполняем отложенную команду дорожки через model boundary после отрисовки.
    if let Some((track_index, action)) = track_action {
        apply_track_action(
            state,
            project,
            track_index,
            action,
        );
    }
    // Выполняем разрез только после завершения всех immutable-заимствований дорожек.
    if let Some((track_index, clip_index)) = split_clip
    {
        split_selected_clip(
            state,
            project,
            track_index,
            clip_index,
        );
    }
}
