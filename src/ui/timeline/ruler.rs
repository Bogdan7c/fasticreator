//! Линейка времени: деления, подписи, маркеры проекта и клик по времени.
//!
//! Шаг делений выбирает [`RulerPlan`] из масштаба и частоты кадров проекта, а координаты
//! приходят из общего окна времени [`TimelineView`] — той же формулы, что у клипов и плейхеда.
//! Поэтому деление линейки и граница клипа не могут разойтись.
//!
//! Клик и перетаскивание по линейке переводят экранную координату в точное время документа
//! и просят плейхед встать туда: клик даёт скачок, перетаскивание — непрерывный скраббинг.
//! Линейка не меняет документ и не хранит плейхед: она отправляет намерение.

use eframe::egui::{Align2, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui};

use crate::config::AppConfig;
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::state::{format_timecode_compact, format_timecode_frames};
use crate::timeline::layout::TimelineFrame;
use crate::timeline::ruler::{
    Divisions, LabelPrecision, MAJOR_TICK_HEIGHT_PX, MINOR_TICK_HEIGHT_PX, RulerPlan, TickKind,
};
use crate::timeline::view::TimelineView;

// Отступ подписи деления от его риски по горизонтали.
const LABEL_OFFSET_PX: f32 = 3.0;
// Отступ подписи от верха линейки.
const LABEL_TOP_INSET_PX: f32 = 2.0;
// Толщина риски деления.
const TICK_WIDTH: f32 = 1.0;
// Толщина линии маркера проекта.
const MARKER_WIDTH: f32 = 2.0;

// Рисуем линейку времени со всеми делениями и маркерами проекта.
pub fn show(
    // Полоса линейки в экранных координатах.
    ui: &mut Ui,
    // Области кадра: полоса времени линейки и общий перевод координат.
    frame: TimelineFrame,
    // Видимое окно времени: из него считаются все координаты.
    view: TimelineView,
    // Частота кадров проекта: от неё зависит шаг кадровых делений и подпись кадра.
    frame_rate: FrameRate,
    // Маркеры проекта: линейка не хранит их у себя и не копирует список.
    markers: &[crate::model::marker::Marker],
    // Конфиг с цветами и шрифтами.
    config: &AppConfig,
) -> Option<Time> {
    // Полоса времени внутри линейки: часть делений и клик живут только здесь.
    let ruler_clips = frame.ruler_clips();
    // Клик и перетаскивание по линейке ловим по прямоугольнику, не занимая места в раскладке:
    // место панели уже поделено между тулбаром, телом и полосой прокрутки.
    let response = ui.interact(
        ruler_clips,
        ui.make_persistent_id("timeline_ruler"),
        // Перетаскивание даёт скраббинг: плейхед едет за курсором, пока кнопка нажата.
        Sense::click_and_drag(),
    );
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
    draw_markers(&painter, ruler_clips, view, markers, config);
    // Клик и перетаскивание по линейке переводят экранную координату в точное время документа.
    response
        .interact_pointer_pos()
        // Обработку ведут настоящий клик и скраббинг: наведение плейхед не двигает.
        .filter(|_| response.clicked() || response.dragged())
        // Перевод тот же, что у клипов и плейхеда: второй формулы в панели нет.
        .map(|pos| frame.time_at_screen_x(view, pos.x))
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
            TickKind::Minor => (MINOR_TICK_HEIGHT_PX, config.theme.card_bg, None),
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
                FontId::proportional(10.0),
                // Приглушённый цвет подписей.
                config.theme.text_secondary,
            );
        }
    }
}

// Рисуем маркеры проекта: короткие вертикальные линии на своих позициях.
fn draw_markers(
    painter: &Painter,
    area: Rect,
    view: TimelineView,
    markers: &[crate::model::marker::Marker],
    config: &AppConfig,
) {
    // Перебираем маркеры проекта: их порядок задан документом.
    for marker in markers {
        // Координата маркера считается тем же переводом, что и деления.
        let x = area.min.x + view.x_for_time(marker.at());
        // Маркер выделяется бирюзовой линией во всю высоту линейки.
        painter.line_segment(
            [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
            Stroke::new(MARKER_WIDTH, config.theme.accent_teal),
        );
    }
}

// Тесты линейки: подписи и маркеры рисуются в границах полосы времени.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    use super::*;
    use crate::timeline::ruler::RulerPlan;

    // Секунды в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Проверяем, что деления не выходят за видимый диапазон и видны при обычном масштабе.
    #[test]
    fn divisions_cover_the_visible_range() {
        // Окно времени: двадцать пикселей на секунду, видно с сороковой секунды.
        let view = TimelineView::new(secs(40.0), 20.0);
        let plan = RulerPlan::for_view(view, FrameRate::whole(30).expect("30 fps верно"));
        // Считаем видимый диапазон для полосы шириной 800 точек.
        let visible = view.visible_range(800.0);
        // Первое деление не раньше начала видимого диапазона, последнее — не позже конца.
        let times: Vec<Time> = plan
            .divisions(visible.start(), visible.end())
            .map(|division| division.at)
            .collect();
        assert!(!times.is_empty());
        assert!(
            times
                .iter()
                .all(|at| *at >= visible.start() && *at <= visible.end())
        );
        // Начало видимого диапазона попадает на левый край: деление сороковой секунды стоит в нуле.
        assert!((view.x_for_time(secs(40.0))).abs() < 0.001);
    }
}
