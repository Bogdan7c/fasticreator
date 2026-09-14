//! Нижний таймлайн: тулбар, линейка, дорожки и полоса прокрутки.
//!
//! Панель не считает геометрию времени сама: её считает `timeline::view` из начала видимого
//! диапазона и масштаба, а панель только переводит время в экранные координаты одним вызовом
//! и рисует фигуры. Клипы размещаются по времени абсолютно, а не цепочкой элементов раскладки.
//!
//! Панель не меняет документ: она читает его и возвращает типизированные действия.
//! Масштаб, видимое окно и выделение живут в `state::timeline` и `state::UiState`.

// Тулбар с инструментами, зумом и режимами.
mod toolbar;
// Линейка времени: деления, подписи и маркеры проекта.
mod ruler;
// Дорожки: заголовки, клипы по абсолютному времени и hit-test.
mod tracks;
// Полоса горизонтальной прокрутки.
mod scrollbar;
// Тесты геометрии панели: настоящий кадр таймлайна без окна.
#[cfg(test)]
mod tests;

// Реэкспорт доступности кнопок истории: её считает владелец документа.
pub use toolbar::HistoryButtons;

use eframe::egui::{Rect, Ui, Vec2};

use crate::config::AppConfig;
use crate::editor::EditorAction;
use crate::model::project::Project;
use crate::model::time::{Time, TimeSpan};
use crate::state::UiState;
use crate::timeline::layout::{PanelSections, TRACK_GUTTER_PX, TimelineFrame, TimelineLayout};

// Рисуем нижнюю зону таймлайна и собираем действия, которые запросил пользователь.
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
    // Постоянная геометрия панели берётся из конфига.
    let layout = TimelineLayout::from_config(config);
    // Делим отведённое панели место: тулбар, тело, полоса прокрутки.
    let panel = ui.max_rect();
    let sections = PanelSections::split(panel, layout, config.layout.timeline_toolbar_height);
    // Рабочий диапазон проекта нужен линейке, прокрутке, вписыванию и плейхеду.
    let project = TimeSpan::of_project(document.content_duration());
    // Область дорожек занимает тело под линейкой.
    let tracks_area = Rect::from_min_max(
        eframe::egui::Pos2::new(
            sections.body.min.x,
            sections.body.min.y + layout.ruler_height,
        ),
        sections.body.max,
    );
    // Области кадра считаются один раз: из них живут линейка, дорожки и плейхед.
    let frame = TimelineFrame::new(layout, tracks_area);
    // Ширина области времени известна из раскладки: по ней считаются масштаб и границы прокрутки.
    let clips_width = frame.clips_width();
    // Тулбар: инструменты, зум и режимы.
    actions.extend(toolbar::show(
        // Место отрисовки: полоса тулбара с отступом в один пиксель под разделитель.
        ui,
        // Размер строки: ширина панели и высота тулбара из конфига.
        Vec2::new(sections.toolbar.width(), sections.toolbar.height()),
        state,
        // Данные кадра для тулбара: рабочий диапазон, плейхед, ширина области времени.
        toolbar::ToolbarFrame {
            project,
            playhead: state.player.playhead,
            clips_width,
            history,
        },
        config,
    ));
    // Колесо мыши над телом: горизонтальная прокрутка и зум вокруг курсора.
    handle_wheel(ui, state, frame, project, clips_width);
    // Пересобираем окно времени: колесо могло изменить и масштаб, и видимое начало.
    let view = state.timeline.view(project, clips_width);
    // Видимый диапазон нужен линейке и полосе прокрутки: он считается от готового окна.
    let visible = view.visible_range(clips_width);
    // Прокручиваемые дорожки: заголовки, клипы, линия плейхеда и действия пользователя.
    actions.extend(tracks::show(ui, frame, view, state, config, document));
    // Линейка рисуется поверх дорожек: она закреплена по вертикали и не уезжает с прокруткой.
    let seek = ruler::show(
        ui,
        frame,
        view,
        document.settings().frame_rate(),
        document.markers(),
        config,
    );
    // Клик по линейке переводит время в точное время документа и двигает плейхед.
    if let Some(at) = seek {
        // Плейхед не выходит за пределы длительности последовательности.
        state.player.set_playhead(at, document.content_duration());
    }
    // Полоса горизонтальной прокрутки: своё окно времени вместо встроенной прокрутки.
    scrollbar::show(
        ui,
        sections.scrollbar,
        frame.clips(),
        project,
        visible,
        &mut state.timeline,
        config,
    );
    // Плейхед рисуется последним: он лежит поверх линейки, дорожек и полосы прокрутки.
    tracks::draw_playhead(ui, frame, view, state.player.playhead);
    // Заголовок колонки линейки показывает время плейхеда: он рисуется поверх линейки.
    draw_playhead_time(
        ui,
        frame,
        state.player.playhead,
        document.settings().frame_rate(),
        config,
    );
    // Возвращаем действия кадра: применяет их владелец документа в слое приложения.
    actions
}

// Обрабатываем колесо мыши над телом таймлайна: горизонтальная прокрутка и зум.
fn handle_wheel(
    ui: &Ui,
    state: &mut UiState,
    frame: TimelineFrame,
    project: TimeSpan,
    clips_width: f32,
) {
    // Колесо относится к таймлайну, только если курсор стоит над его телом.
    let Some(pointer) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    // Область тела: линейка и дорожки вместе.
    let body = frame.ruler().union(frame.tracks());
    if !body.contains(pointer) {
        return;
    }
    // Управление масштабом идёт модификатором: без него колесо прокручивает дорожки по вертикали.
    let (zoom_delta, scroll_delta) = ui.input(|input| {
        // Значение приближения собирается egui из колеса с модификатором масштаба.
        (input.zoom_delta(), input.smooth_scroll_delta())
    });
    // Приближение вокруг курсора: время под ним остаётся на месте.
    if zoom_delta != 1.0 {
        // Якорь — курсор внутри области времени.
        let anchor = (pointer.x - frame.clips().min.x).clamp(0.0, clips_width);
        state
            .timeline
            .zoom_around(zoom_delta, anchor, project, clips_width);
        return;
    }
    // Горизонтальная прокрутка приходит от горизонтального колеса или от Shift с колесом.
    if scroll_delta.x != 0.0 {
        // Положительная дельта означает сдвиг содержимого вправо, то есть вид назад во времени.
        state
            .timeline
            .scroll_by_pixels(-scroll_delta.x, project, clips_width);
    }
}

// Рисуем время плейхеда в колонке заголовков линейки.
fn draw_playhead_time(
    ui: &Ui,
    frame: TimelineFrame,
    playhead: Time,
    frame_rate: crate::model::settings::FrameRate,
    config: &AppConfig,
) {
    // Колонка заголовков линейки идёт от левого края дорожек до начала области времени.
    let header = Rect::from_min_max(
        frame.ruler().min,
        eframe::egui::Pos2::new(
            (frame.ruler().min.x + frame.header().width() + TRACK_GUTTER_PX)
                .min(frame.ruler().max.x),
            frame.ruler().max.y,
        ),
    );
    // Подпись рисуется только там, где для неё есть место.
    if header.width() < 20.0 {
        return;
    }
    // Живописец колонки: подпись не залезает в область времени.
    let painter = ui.painter_at(header);
    painter.text(
        // Подпись стоит по центру колонки.
        header.center(),
        // Якорь подписи по центру.
        eframe::egui::Align2::CENTER_CENTER,
        // Время плейхеда с кадрами: по нему видно, где стоит монтажный курсор.
        // У проекта короче часа часы не показываются: колонка заголовков узкая.
        crate::state::format_timecode_frames(playhead, frame_rate),
        // Шрифт подписи линейки.
        eframe::egui::FontId::proportional(10.0),
        // Цвет основного текста панели.
        config.theme.text_primary,
    );
}
