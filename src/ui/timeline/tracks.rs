//! Дорожки таймлайна: заголовки, клипы по абсолютному времени и hit-test клипов.
//!
//! Клипы больше не идут цепочкой элементов раскладки: место каждой плашки считается из времени
//! клипа и общего окна времени ([`TimelineView`]). Поэтому короткий клип остаётся коротким,
//! соседи не сдвигаются, а граница клипа совпадает с делением линейки.
//!
//! Дорожки прокручиваются только по вертикали — это и есть закрепление колонки заголовков
//! по горизонтали: её координата не зависит от прокрутки. Короткий клип получает расширенную
//! зону клика, но расширение ограничено свободным местом между соседями, поэтому зоны кликов
//! не перекрываются и выбор всегда однозначен.

use eframe::egui::{Align, Layout, Rangef, Rect, Response, ScrollArea, Sense, Ui, Vec2};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::ids::TrackId;
use crate::model::project::{Clip, Project, Track, TrackKind, TrackState};
use crate::model::time::Time;
use crate::state::UiState;
use crate::state::timeline::TimelineTool;
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::timeline::toolbar::report_control_accessibility;
use crate::widgets::clip::{ClipChipParams, announce_clip_chip, clip_chip, clip_chip_state};
use crate::widgets::control::{Availability, ControlState, Selection};
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};

// Пакет одного прохода отрисовки дорожек: геометрия, документ и конфиг вместе.
//
// Пакет нужен потому, что дорожки, заголовки и плашки рисуются из одних и тех же значений;
// передавать их по одному значило бы завести длинные списки аргументов у каждого помощника.
#[derive(Debug, Clone, Copy)]
struct TrackPainter<'a> {
    // Области кадра: колонка заголовков, область времени, линейка и дорожки.
    frame: TimelineFrame,
    // Видимое окно времени: единственный перевод время→пиксели.
    view: TimelineView,
    // Соотношение сторон кадра проекта для кадров плёнки на плашках.
    frame_aspect: f32,
    // Конфиг с высотами дорожек, цветами клипов и размерами заголовка.
    config: &'a AppConfig,
}

// Ключ вертикальной прокрутки дорожек: он помнит положение прокрутки между кадрами.
const TRACKS_SCROLL_ID: &str = "timeline_tracks";
// Отступ плашки клипа от кромок дорожки сверху и снизу.
const CLIP_VERTICAL_INSET_PX: f32 = 4.0;
// Высота мини-кнопок заголовка дорожки.
const HEADER_BUTTON_SIZE_PX: f32 = 22.0;
// Размер значка внутри мини-кнопки заголовка.
const HEADER_ICON_SIZE_PX: f32 = 12.0;
// Скругление мини-кнопки заголовка.
const HEADER_BUTTON_CORNER_PX: f32 = 3.0;

// Рисуем дорожки: заголовки, клипы и линию плейхеда.
pub fn show(
    // Место отрисовки: полоса тела целиком.
    ui: &mut Ui,
    // Области кадра: колонка заголовков, область времени, линейка и дорожки.
    frame: TimelineFrame,
    // Видимое окно времени.
    view: TimelineView,
    // Состояние интерфейса: выделение, инструмент и объяснение отказа.
    state: &mut UiState,
    // Конфиг с высотами дорожек и цветами клипов.
    config: &AppConfig,
    // Документ проекта: только чтение.
    document: &Project,
) -> Vec<EditorAction> {
    // Пакет отрисовки: он же несёт соотношение сторон кадра проекта для кадров плёнки.
    let painter = TrackPainter {
        frame,
        view,
        frame_aspect: document.settings().frame_size().aspect_ratio(),
        config,
    };
    // Действия кадра: дорожки собирают их, а применяет владелец документа.
    let mut actions: Vec<EditorAction> = Vec::new();
    // Прокрутка живёт строго в области дорожек: полоса линейки в неё не входит.
    // Иначе первая дорожка уезжала бы под линейку, и её нельзя было бы вернуть прокруткой.
    ui.scope_builder(
        eframe::egui::UiBuilder::new().max_rect(frame.tracks()),
        |ui| {
            // Дорожки прокручиваются только по вертикали: горизонталь задаёт окно времени.
            ScrollArea::vertical()
                // Постоянный ключ: положение прокрутки помнится между кадрами.
                .id_salt(TRACKS_SCROLL_ID)
                // Дорожки занимают отведённую область целиком: пустого места снизу не остаётся.
                .auto_shrink([false, false])
                .show(ui, |content| {
                    // Дорожки идут вплотную: зазор задавали бы интервалы раскладки, и высота
                    // дорожки перестала бы совпадать с конфигом.
                    content.spacing_mut().item_spacing.y = 0.0;
                    // Перебираем дорожки документа в порядке отображения.
                    for track in document.tracks() {
                        // Рисуем одну дорожку: заголовок слева и клипы по своим временам.
                        show_track(content, painter, state, track, &mut actions);
                    }
                });
        },
    );
    // Возвращаем действия кадра.
    actions
}

// Рисуем одну дорожку: заголовок слева и клипы в области времени.
fn show_track(
    ui: &mut Ui,
    painter: TrackPainter<'_>,
    state: &mut UiState,
    track: &Track,
    actions: &mut Vec<EditorAction>,
) {
    // Высота дорожки выбирается по её типу.
    let height = track_height(track, painter.config);
    // Занимаем строку дорожки целиком: заголовок и область времени делят её по горизонтали.
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    // Заголовок рисуется в колонке заголовков.
    show_header(ui, painter.config, painter.frame, track, row, actions);
    // Клипы дорожки рисуются в области времени по абсолютным координатам.
    show_clips(ui, painter, state, track, row, actions);
}

// Рисуем заголовок дорожки: ряд мини-кнопок и подпись под ним.
fn show_header(
    ui: &mut Ui,
    config: &AppConfig,
    frame: TimelineFrame,
    track: &Track,
    row: Rect,
    actions: &mut Vec<EditorAction>,
) {
    // Заголовок рисуется в колонке заголовков: она прокручивается вместе с дорожками.
    let header = frame.header().intersect(row);
    // Пустая колонка (схлопнутая панель) ничего не рисует.
    if header.width() <= 0.0 || header.height() <= 0.0 {
        return;
    }
    // Заголовок идёт сверху вниз: сначала ряд кнопок, под ним подпись дорожки.
    let mut title = ui.new_child(
        eframe::egui::UiBuilder::new()
            .max_rect(header)
            .layout(Layout::top_down(Align::Min)),
    );
    // Кнопки ряда стоят вплотную друг к другу, как на макете.
    title.spacing_mut().item_spacing.y = 0.0;
    // Ряд мини-кнопок: значок типа, замок, глаз, громкость и дополнительные действия.
    title.horizontal(|row| {
        // Иконка типа дорожки показывает, что за материал на ней лежит.
        let kind_icon = match track.kind() {
            TrackKind::Video => TimelineIconKind::Film,
            TrackKind::Text => TimelineIconKind::Transcript,
            TrackKind::Audio => TimelineIconKind::Volume,
        };
        let _ = header_button(row, kind_icon, Selection::Normal, track.name(), config);
        // Замок: правки клипов дорожки проверяет владелец документа.
        if header_button(
            row,
            TimelineIconKind::Lock,
            Selection::of(track.locked()),
            "Lock / unlock track",
            config,
        ) {
            // Замок просит обратное текущему состояние дорожки.
            request_track_state(actions, track.id(), TrackState::Lock(!track.locked()));
        }
        // Глаз: показывать или скрыть дорожку.
        if header_button(
            row,
            TimelineIconKind::Eye,
            Selection::of(track.visible()),
            "Show / hide track",
            config,
        ) {
            // Глаз просит обратное текущей видимости.
            request_track_state(
                actions,
                track.id(),
                TrackState::Visibility(!track.visible()),
            );
        }
        // Громкость есть только у звуковых дорожек.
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
            request_track_state(actions, track.id(), TrackState::Muted(!track.muted()));
        }
        // Кнопка дополнительных действий дорожки: пока без исполнителя.
        let _ = header_button(
            row,
            TimelineIconKind::More,
            Selection::Normal,
            "More",
            config,
        );
    });
    // Подпись под кнопками есть у видеодорожки: так выглядит эталонный макет.
    if track.kind() == TrackKind::Video {
        title.colored_label(config.theme.text_secondary, "Cover");
    }
}

// Рисуем клипы дорожки по абсолютным координатам времени.
fn show_clips(
    ui: &mut Ui,
    painter_pack: TrackPainter<'_>,
    state: &mut UiState,
    track: &Track,
    row: Rect,
    actions: &mut Vec<EditorAction>,
) {
    // Разбираем пакет отрисовки: дальше помощники пользуются его частями.
    let TrackPainter {
        frame,
        view,
        frame_aspect,
        config,
    } = painter_pack;
    // Область клипов дорожки: горизонталь области времени панели и вертикаль строки прокрутки.
    // Плашка, уехавшая за край, не залезает на колонку заголовков и на соседнюю дорожку.
    let clip_area = frame.clips_at(row);
    // Пустая область (схлопнутая панель или дорожка за пределами вида) ничего не рисует.
    if clip_area.width() <= 0.0 || clip_area.height() <= 0.0 {
        return;
    }
    // Живописец плашек этой дорожки.
    let painter = ui.painter_at(clip_area);
    // Вертикальный отрезок плашки: дорожка минус отступы сверху и снизу.
    let top = row.min.y + CLIP_VERTICAL_INSET_PX;
    let bottom = (row.max.y - CLIP_VERTICAL_INSET_PX).max(top);
    // Клипы дорожки: соседей берём прямо из списка документа, без промежуточного набора.
    let clips = track.clips();
    // Рисуем и обслуживаем каждую плашку.
    for (index, clip) in clips.iter().enumerate() {
        // Координаты плашки считаются тем же окном времени, что у линейки.
        let visual = visual_range(frame, view, clip, clip_area);
        // Плашка целиком за пределами вида: рисовать и ловить клик нечего.
        if visual.max < clip_area.min.x || visual.min > clip_area.max.x {
            continue;
        }
        // Свободное место слева: от конца предыдущего клипа до начала этого.
        let free_left = free_space_before(index, clips, frame, view, clip_area);
        // Свободное место справа: от конца этого клипа до начала следующего.
        let free_right = free_space_after(index, clips, frame, view, clip_area);
        // Зона клика может быть шире плашки, но не залезает на соседей.
        let hit = frame.clip_hit_range(visual, free_left, free_right);
        // Прямоугольник плашки: по вертикали дорожка минус отступы.
        let rect = Rect::from_x_y_ranges(visual, Rangef::new(top, bottom));
        // Отклик клипа: клик, наведение и клавиатурный фокус приходят от egui.
        let response = ui.interact(
            hit_to_rect(hit, top, bottom),
            ui.make_persistent_id(("timeline_clip", clip.id())),
            Sense::click(),
        );
        // Отметка выбора приходит от модели состояния интерфейса.
        let selection = Selection::of(state.is_clip_selected(clip.id()));
        // Рисуем плашку в её настоящих координатах.
        clip_chip(
            &painter,
            rect,
            ClipChipParams {
                // Данные клипа для имени и длительности.
                clip,
                // Тип дорожки выбирает начинку плашки.
                kind: track.kind(),
                // Заливка зависит от типа дорожки.
                fill: clip_color(track.kind(), config),
                // Сдвиг силуэтов кадров идёт от идентификатора, а не от позиции в списке.
                offset: clip.id().value() as usize,
                // Кадры плёнки повторяют соотношение сторон кадра проекта.
                frame_aspect,
                // Конфиг для рамки и кольца фокуса.
                config,
            },
            // Признаки плашки собираются из отклика и отметки выбора.
            clip_chip_state(&response, selection),
        );
        // Обрабатываем клик по плашке: выделение или разрез инструментом.
        handle_clip_click(state, actions, clip, selection, response);
    }
}

// Обрабатываем клик по клипу: выделение или разрез в позиции плейхеда.
fn handle_clip_click(
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
    clip: &Clip,
    selection: Selection,
    response: Response,
) {
    // Объявляем плашку программе чтения с экрана и вешаем подсказку с границами клипа.
    announce_clip_chip(&response, clip, selection);
    // Дальше нас интересует только настоящий клик.
    if !response.clicked() {
        return;
    }
    // Инструмент разреза срабатывает по конкретному клипу в позиции плейхеда.
    if state.timeline.tool == TimelineTool::Split {
        // Отправляем команду разреза: новый идентификатор правой части выдаст документ.
        actions.push(EditorAction::Command(EditorCommand::SplitClip {
            clip: clip.id(),
            at: state.player.playhead,
        }));
        // После команды возвращаем безопасный инструмент выбора.
        state.timeline.select_tool(TimelineTool::Select);
        return;
    }
    // Обычный клик переключает выделение по устойчивому идентификатору.
    if selection.is_selected() {
        // Повторный клик по выбранному клипу снимает выделение.
        state.clear_selection();
    } else {
        // Клик по другому клипу выделяет его.
        state.select_clip(clip.id());
    }
}

// Считаем координаты плашки клипа в экранных координатах.
fn visual_range(frame: TimelineFrame, view: TimelineView, clip: &Clip, area: Rect) -> Rangef {
    // Начало и конец клипа переводятся в координаты одним и тем же окном времени.
    let start = frame.screen_x(view, clip.start());
    let end = frame.screen_x(view, clip.end());
    // Плашка не бывает нулевой ширины: клип нулевой длительности в документе не существует,
    // но при очень мелком масштабе округление могло бы дать точку — оставляем минимальный штрих.
    let end = if end <= start { start + 1.0 } else { end };
    // Далеко уехавшие плашки не нужно тянуть через весь экран: обрезаем по видимой области.
    Rangef::new(start.max(area.min.x - 1.0), end.min(area.max.x + 1.0))
}

// Считаем свободное место слева от плашки: до соседа или до края области времени.
//
// Сосед берётся прямо из списка клипов дорожки: клипы идут по времени, поэтому предыдущий
// в списке и есть левый сосед. Промежуточный набор координат для этого не нужен.
fn free_space_before(
    index: usize,
    clips: &[Clip],
    frame: TimelineFrame,
    view: TimelineView,
    area: Rect,
) -> f32 {
    // Координата левого края плашки.
    let left = visual_range(frame, view, &clips[index], area).min;
    // Левый сосед: у первого клипа его нет, поэтому ограничением служит край области времени.
    let limit = match index.checked_sub(1).and_then(|prev| clips.get(prev)) {
        // Сосед есть: расширяться можно до его правого края.
        Some(previous) => visual_range(frame, view, previous, area).max,
        // Соседа нет: расширяться можно до левого края области времени.
        None => area.min.x,
    };
    // Свободное место не бывает отрицательным: перекрытие клипов расширения не даёт.
    (left - limit).max(0.0)
}

// Считаем свободное место справа от плашки: до соседа или до края области времени.
fn free_space_after(
    index: usize,
    clips: &[Clip],
    frame: TimelineFrame,
    view: TimelineView,
    area: Rect,
) -> f32 {
    // Координата правого края плашки.
    let right = visual_range(frame, view, &clips[index], area).max;
    // Правый сосед: у последнего клипа его нет, поэтому ограничением служит край области времени.
    let limit = match clips.get(index + 1) {
        // Сосед есть: расширяться можно до его левого края.
        Some(next) => visual_range(frame, view, next, area).min,
        // Соседа нет: расширяться можно до правого края области времени.
        None => area.max.x,
    };
    // Свободное место не бывает отрицательным: перекрытие клипов расширения не даёт.
    (limit - right).max(0.0)
}

// Переводим зону клика в прямоугольник по вертикали дорожки.
fn hit_to_rect(range: Rangef, top: f32, bottom: f32) -> Rect {
    // Зона клика повторяет вертикальные границы плашки.
    Rect::from_x_y_ranges(range, Rangef::new(top, bottom))
}

// Рисуем линию плейхеда и его ручку.
//
// Плейхед рисуется последним, поверх линейки и дорожек: он не часть документа и не должен
// прятаться за делениями линейки. Поэтому вызов живёт у панели, а не внутри дорожек.
pub fn draw_playhead(ui: &Ui, frame: TimelineFrame, view: TimelineView, playhead: Time) {
    // Горизонтальная координата плейхеда считается общим окном времени.
    let x = frame.screen_x(view, playhead);
    // Плейхед за пределами видимой части не рисуется: он вне области времени.
    if x < frame.clips().min.x || x > frame.clips().max.x {
        return;
    }
    // Вертикальный отрезок плейхеда идёт от верха линейки до низа дорожек.
    let span = frame.playhead_span();
    // Живописец панели: линия проходит через линейку и дорожки.
    let painter = ui.painter();
    painter.line_segment(
        [
            eframe::egui::Pos2::new(x, span.min),
            eframe::egui::Pos2::new(x, span.max),
        ],
        eframe::egui::Stroke::new(1.5, eframe::egui::Color32::WHITE),
    );
    // Ручка плейхеда — треугольник у линейки: за неё плейхед будет тянуться на шаге 10.
    painter.add(eframe::egui::Shape::convex_polygon(
        vec![
            eframe::egui::Pos2::new(x - 6.0, span.min),
            eframe::egui::Pos2::new(x + 6.0, span.min),
            eframe::egui::Pos2::new(x, span.min + 10.0),
        ],
        eframe::egui::Color32::WHITE,
        eframe::egui::Stroke::NONE,
    ));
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
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(HEADER_BUTTON_SIZE_PX), Sense::click());
    // Берём живописца кнопки.
    let painter = ui.painter_at(rect);
    // Цвет значка несёт состояние: активное бирюзовое, спокойное приглушённое.
    let state = ControlState::of(&response, selection, Availability::enabled());
    let color = crate::widgets::control::ControlStyle::tool(&config.theme).text(state);
    // Кольцо клавиатурного фокуса: видно, какая кнопка заголовка получит Enter.
    painter.rect_stroke(
        rect,
        HEADER_BUTTON_CORNER_PX,
        crate::widgets::control::focus_stroke(&config.theme, state, 1.5),
        eframe::egui::StrokeKind::Inside,
    );
    // Готовим квадрат под значок по центру кнопки.
    let square = Rect::from_center_size(rect.center(), Vec2::splat(HEADER_ICON_SIZE_PX));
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

// Просим изменить состояние дорожки одной командой.
fn request_track_state(
    actions: &mut Vec<EditorAction>,
    track_id: TrackId,
    track_state: TrackState,
) {
    // Отправляем команду состояния дорожки по устойчивому идентификатору.
    actions.push(EditorAction::Command(EditorCommand::SetTrackState {
        track: track_id,
        state: track_state,
    }));
}

// Выбираем высоту дорожки по её типу из конфига.
pub fn track_height(track: &Track, config: &AppConfig) -> f32 {
    // Узкие дорожки текста и эффектов ниже видео и аудио.
    if track.is_narrow() {
        config.layout.narrow_track_height
    } else {
        config.layout.track_height
    }
}

// Выбираем цвет клипа по типу дорожки из темы.
fn clip_color(kind: TrackKind, config: &AppConfig) -> eframe::egui::Color32 {
    // Каждому типу дорожки соответствует свой цвет клипа.
    match kind {
        TrackKind::Video => config.theme.clip_video,
        TrackKind::Text => config.theme.clip_text,
        TrackKind::Audio => config.theme.clip_audio,
    }
}

// Тесты дорожек: свободное место для зон клика и координаты плашек.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::model::media::MediaKind;
    use crate::model::project::{ClipSpec, Project, Speed};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::{Time, TimeRange};
    use crate::timeline::layout::{TimelineFrame, TimelineLayout};
    use crate::timeline::view::TimelineView;
    use eframe::egui::Pos2;

    // Секунды в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Область дорожек теста: колонка заголовков слева, дальше время от нулевой координаты.
    fn frame() -> TimelineFrame {
        // Постоянная геометрия берётся из конфига приложения.
        let layout = TimelineLayout::from_config(&AppConfig::default());
        // Область дорожек занимает полосу шириной 1000 точек.
        let tracks = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(1000.0, 200.0));
        // Кадр собирается по области дорожек.
        TimelineFrame::new(layout, tracks)
    }

    // Минимальная ширина зоны захвата из постоянной геометрии панели.
    fn min_grab() -> f32 {
        // Значение задано постоянной геометрией панели таймлайна.
        TimelineLayout::from_config(&AppConfig::default()).min_clip_grab
    }

    // Документ с клипами заданных интервалов на одной видеодорожке.
    fn project_with_clips(intervals: &[(f64, f64)]) -> Project {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка несёт все клипы.
        let track = project.add_track(TrackKind::Video, "V1");
        // Каждый интервал становится клипом через настоящую команду документа.
        for (index, (start, end)) in intervals.iter().enumerate() {
            // Имя клипа нумеруется по порядку.
            let name = format!("Cut {}", index + 1);
            // Источник клипа длится ровно столько же, сколько клип.
            let source = project
                .add_media_source(&name, MediaKind::Video, secs(end - start))
                .expect("источник теста добавляется");
            // Описание клипа: материал берётся с начала источника.
            let spec = ClipSpec::media(
                &name,
                source,
                TimeRange::new(secs(*start), secs(*end)).expect("интервал клипа верен"),
                Time::ZERO,
                Speed::NORMAL,
            );
            // Добавляем клип настоящей командой документа.
            project
                .add_clip(track, spec)
                .expect("клип теста добавляется");
        }
        // Возвращаем готовый документ.
        project
    }

    // Проверяем свободное место: сосед вплотную не даёт расширять зону клика.
    #[test]
    fn neighbours_limit_the_hit_zone() {
        let frame = frame();
        // Окно времени: сто пикселей на секунду, видно с нулевой секунды.
        let view = TimelineView::new(Time::ZERO, 100.0);
        // Два клипа вплотную: [0, 1) и [1, 2).
        let project = project_with_clips(&[(0.0, 1.0), (1.0, 2.0)]);
        let clips = project.tracks()[0].clips();
        // Свободного места справа у первого клипа нет: сосед стоит вплотную.
        assert_eq!(free_space_after(0, clips, frame, view, frame.clips()), 0.0);
        // Свободного места слева у второго тоже нет.
        assert_eq!(free_space_before(1, clips, frame, view, frame.clips()), 0.0);
        // Расширять зону некуда: зона клика совпадает с плашкой.
        let visual = visual_range(frame, view, &clips[0], frame.clips());
        let hit = frame.clip_hit_range(visual, 0.0, 0.0);
        assert_eq!(hit, visual);
    }

    // Проверяем, что у одинокого клипа зона клика расширяется до ловимой ширины.
    #[test]
    fn lonely_clip_gets_a_grabbable_zone() {
        let frame = frame();
        // Окно времени: четыре пикселя на секунду, клип в полсекунды занимает две точки.
        let view = TimelineView::new(Time::ZERO, 4.0);
        // Один короткий клип в середине проекта.
        let project = project_with_clips(&[(60.0, 60.5)]);
        let clips = project.tracks()[0].clips();
        // Свободное место ограничено краями области времени.
        let free_left = free_space_before(0, clips, frame, view, frame.clips());
        let free_right = free_space_after(0, clips, frame, view, frame.clips());
        // Зона клика расширяется до минимальной ширины захвата.
        let visual = visual_range(frame, view, &clips[0], frame.clips());
        let hit = frame.clip_hit_range(visual, free_left, free_right);
        assert!(hit.span() >= min_grab() - 0.001);
        // Расширение не выходит за пределы области времени.
        assert!(hit.min >= frame.clips().min.x && hit.max <= frame.clips().max.x);
    }

    // Проверяем координаты плашек: время клипа переводится в координаты общим окном времени.
    // Клипы берутся из настоящего документа: набор собирается теми же командами, что и в окне.
    #[test]
    fn clip_visual_range_follows_the_view() {
        let frame = frame();
        // Окно времени: двадцать пикселей на секунду, видно с десятой секунды.
        let view = TimelineView::new(secs(10.0), 20.0);
        // Документ с двумя клипами: один уехал за левый край, второй виден целиком.
        let project = project_with_clips(&[(2.0, 3.0), (12.0, 13.0)]);
        let clips = project.tracks()[0].clips();
        // Первый клип обрезается по левому краю области времени: рисовать его целиком негде.
        let clipped = visual_range(frame, view, &clips[0], frame.clips());
        assert_eq!(clipped.min, frame.clips().min.x - 1.0);
        // Второй клип виден целиком: сорок точек от начала области, ширина двадцать точек.
        let range = visual_range(frame, view, &clips[1], frame.clips());
        assert!((range.min - (frame.clips().min.x + 40.0)).abs() < 0.001);
        assert!((range.span() - 20.0).abs() < 0.001);
    }
}
