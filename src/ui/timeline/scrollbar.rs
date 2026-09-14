//! Полоса горизонтальной прокрутки таймлайна: своя, а не встроенная.
//!
//! Встроенная прокрутка egui сдвигает координаты содержимого, и время перестаёт однозначно
//! переводиться в место на экране. Здесь полоса сама переводит своё положение во время начала
//! видимого диапазона ([`ScrollBarGeometry`]) и не трогает содержимое: окно времени остаётся
//! единственным источником координат.
//!
//! Полоса нарисована в стиле панели: тёмная дорожка и светлый ползунок. Когда проект виден
//! целиком, прокручивать нечего и ползунок занимает всю дорожку.

use eframe::egui::{Rangef, Rect, Sense, StrokeKind, Ui};

use crate::config::AppConfig;
use crate::model::time::TimeSpan;
use crate::state::timeline::TimelineState;
use crate::timeline::scrollbar::{MIN_THUMB_LENGTH_PX, ScrollBarGeometry};
use crate::widgets::control::{Availability, ControlState, Selection, focus_stroke};

// Скругление дорожки полосы и ползунка.
const CORNER_PX: f32 = 4.0;
// Отступ дорожки полосы от кромок полосы панели.
const TRACK_VERTICAL_INSET_PX: f32 = 4.0;

// Рисуем полосу прокрутки и обрабатываем перетаскивание ползунка.
pub fn show(
    // Контекст панели: полоса занимает отведённую ей полосу целиком.
    ui: &mut Ui,
    // Полоса панели, отведённая под прокрутку.
    strip: Rect,
    // Область времени, которой соответствует дорожка полосы.
    clips: Rect,
    // Рабочий диапазон проекта и видимый диапазон: по ним считается ползунок.
    project: TimeSpan,
    visible: TimeSpan,
    // Владелец видимого окна: полоса меняет только начало диапазона.
    state: &mut TimelineState,
    // Конфиг с цветами дорожки и ползунка.
    config: &AppConfig,
) {
    // Дорожка полосы идёт по горизонтали области времени: ползунок виден там же, где клипы.
    let track = Rangef::new(clips.min.x, clips.max.x);
    // Геометрия полосы переводит место ползунка во время и обратно.
    let geometry = ScrollBarGeometry::new(track, MIN_THUMB_LENGTH_PX);
    // Место под полосу занимаем явно: перетаскивание должно доходить до панели.
    let response = ui.interact(
        strip,
        ui.make_persistent_id("timeline_scrollbar"),
        Sense::click_and_drag(),
    );
    // Прокручивать есть что только тогда, когда видимая часть короче проекта.
    let scrollable = geometry.can_scroll(visible, project);
    // Дальше полоса реагирует на ввод только при настоящей прокрутке.
    if scrollable {
        // Перетаскивание ползунка: он едет за мышью, а видимый диапазон следует за ним.
        if response.dragged() {
            // Сдвиг мыши за кадр переводится в то же смещение ползунка по дорожке.
            let start = geometry.moved_by_pixels(response.drag_delta().x, visible, project);
            // Просим владельца окна встать на это время: ширина области времени нужна для границ.
            state.scroll_to(start, project, clips.width());
        } else if response.clicked() {
            // Щелчок по дорожке ставит ползунок серединой под курсор.
            if let Some(pointer) = response.interact_pointer_pos() {
                // Переводим щелчок в начало видимого диапазона.
                let start = geometry.start_at_click(pointer.x, visible, project);
                // Просим владельца окна встать на это время.
                state.scroll_to(start, project, clips.width());
            }
        }
    }
    // Отклик нужен и для оформления: ползунок показывает наведение, нажатие и фокус.
    let control = ControlState::of(&response, Selection::Normal, Availability::enabled());
    // Рисуем дорожку и ползунок.
    let thumb = geometry.thumb(visible, project);
    let thumb_rect = draw(ui, strip, track, thumb, scrollable, config);
    // Кольцо клавиатурного фокуса обводит ползунок: видно, куда уйдёт клавиатурный ввод.
    focus_stroke_ring(ui, thumb_rect, control, config);
}

// Рисуем дорожку полосы и ползунок, возвращаем прямоугольник ползунка.
fn draw(
    ui: &Ui,
    strip: Rect,
    track: Rangef,
    thumb: Rangef,
    scrollable: bool,
    config: &AppConfig,
) -> Rect {
    // Живописец ограничен полосой панели.
    let painter = ui.painter_at(strip);
    // Дорожка полосы: тёмная полоса во всю ширину области времени.
    let track_rect = Rect::from_x_y_ranges(
        track,
        Rangef::new(
            strip.min.y + TRACK_VERTICAL_INSET_PX,
            strip.max.y - TRACK_VERTICAL_INSET_PX,
        ),
    );
    // Заливаем дорожку цветом непройденной части ползунка свойств.
    painter.rect_filled(track_rect, CORNER_PX, config.theme.slider_track);
    // Ползунок светлый: по нему видно, какая часть проекта показана.
    let thumb_rect = Rect::from_x_y_ranges(thumb, track_rect.y_range());
    // Заливка ползунка: у нечего прокручивать он выглядит спокойнее фона дорожки.
    let fill = if scrollable {
        config.theme.slider_fill
    } else {
        config.theme.card_bg
    };
    painter.rect_filled(thumb_rect, CORNER_PX, fill);
    // Возвращаем прямоугольник: по нему рисуется кольцо фокуса.
    thumb_rect
}

// Рисуем кольцо клавиатурного фокуса вокруг ползунка.
fn focus_stroke_ring(ui: &Ui, thumb_rect: Rect, control: ControlState, config: &AppConfig) {
    // Живописец берётся у панели: полоса рисуется в её слое.
    let painter = ui.painter_at(thumb_rect);
    painter.rect_stroke(
        thumb_rect,
        CORNER_PX,
        focus_stroke(&config.theme, control, 1.5),
        StrokeKind::Inside,
    );
}
