//! Клип таймлайна: рисованная плашка с киноплёнкой, волной и названием.
//! Видео показывает кадры, аудио волну, текст и эффекты простую плашку.
//!
//! Плашка рисуется по готовому прямоугольнику: место ей выделяет таймлайн из общего перевода
//! время↔пиксели. Раньше виджет сам занимал место в раскладке egui и растягивал короткий клип
//! до декоративной минимальной ширины — из-за этого клипы расходились с линейкой.

// Импортируем живописец: плашка рисуется в области дорожки, а не в своём элементе раскладки.
use egui::Painter;
// Импортируем прямоугольник: размер плашки приходит снаружи.
use egui::Rect;
// Импортируем точку для фигур кадров.
use egui::Pos2;
// Импортируем цвет заливок.
use egui::Color32;
// Импортируем якорь текста названия.
use egui::Align2;
// Импортируем шрифт названия.
use crate::theme::fonts;
use crate::theme::shape::CARD_RADIUS;
use egui::FontId;
use egui::text::{LayoutJob, TextWrapping};
// Импортируем конфиг для бирюзовой рамки.
use crate::config::{AppConfig, AppTheme};
// Импортируем тип клипа, тип дорожки и состояние признаков контрола.
use crate::model::project::{Clip, ClipMotion, Speed};
// Импортируем короткую строку времени для подписи.
use crate::state::format_timecode_short;
use crate::widgets::chrome::draw_focus_ring_in;
use crate::widgets::control::{Availability, ControlState, Selection, selection_stroke};

/// Высота строки с названием и длительностью.
const CLIP_TITLE_HEIGHT: f32 = 18.0;
const TITLE_INSET: f32 = 8.0;
/// Уже этого длительность не помещается рядом с именем.
const DURATION_MIN_WIDTH: f32 = 96.0;
/// Отступ начинки от нижней кромки клипа.
const CLIP_BODY_MARGIN: f32 = 2.0;

/// Как изменён ход времени клипа; у обычного клипа пусто.
fn retime_note(clip: &Clip) -> String {
    let speed = if clip.speed() == Speed::NORMAL {
        String::new()
    } else {
        format!("{}x ", (clip.speed().multiplier() * 100.0).round() / 100.0)
    };
    match clip.motion() {
        ClipMotion::Forward => speed,
        ClipMotion::Reverse => format!("Reverse {speed}"),
        ClipMotion::Hold => "Still ".to_owned(),
    }
}

/// Затенённые углы показывают, где клип ещё нарастает или уже затухает.
fn paint_fades(painter: &Painter, body: Rect, clip: &Clip, theme: &AppTheme) {
    let points_per_tick = body.width() / clip.duration().ticks().max(1) as f32;
    let fades = clip.fades();
    for (length, corner, inward) in [
        (fades.fade_in(), body.left_top(), 1.0),
        (fades.fade_out(), body.right_top(), -1.0),
    ] {
        let width = length.ticks() as f32 * points_per_tick;
        if width <= 0.0 {
            continue;
        }
        let bottom = Pos2::new(corner.x, body.bottom());
        let full = Pos2::new(corner.x + width * inward, corner.y);
        painter.add(egui::Shape::convex_polygon(
            vec![corner, full, bottom],
            theme.fade_shade,
            egui::Stroke::NONE,
        ));
        painter.line_segment([bottom, full], egui::Stroke::new(1.0, theme.fade_line));
    }
}

// Пакет параметров плашки клипа вместо восьми отдельных аргументов.
#[derive(Debug, Clone, Copy)]
// Объявляем публичную структуру параметров.
pub struct ClipChipParams<'a> {
    // Данные клипа для имени и длительности.
    pub clip: &'a Clip,
    // Заливка плашки из темы.
    pub fill: Color32,
    // Конфиг с бирюзовым цветом рамки.
    pub config: &'a AppConfig,
    /// Участвует ли дорожка в результате: скрытая и заглушённая бледнеют, как выключенный клип.
    pub track: TrackPresence,
}

/// Видно ли и слышно ли то, что лежит на дорожке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackPresence {
    Active,
    Silenced,
}

// Рисуем клип таймлайна в готовом прямоугольнике.
pub fn clip_chip(
    // Живописец дорожки: он уже ограничен видимой частью области времени.
    painter: &Painter,
    // Прямоугольник клипа: место считает таймлайн из времени клипа и масштаба.
    rect: Rect,
    // Пакет параметров плашки одной структурой.
    params: ClipChipParams<'_>,
    // Состояние признаков плашки: выделение по модели, мышь и фокус от egui.
    state: ControlState,
    // Рисует содержимое материала: виджет не знает, откуда берутся кадры и волна.
    paint_body: impl FnOnce(&Painter, Rect),
) {
    // Заливаем плашку цветом типа дорожки.
    painter.rect_filled(rect, CARD_RADIUS, params.fill);
    // Начинка занимает всё под строкой названия и не заходит на скруглённую рамку.
    let body = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + CLIP_TITLE_HEIGHT),
        Pos2::new(rect.right(), rect.bottom() - CLIP_BODY_MARGIN),
    );
    paint_body(painter, body);
    paint_fades(painter, body, params.clip, &params.config.theme);
    paint_title(painter, rect, params);
    if !params.clip.enabled() || params.track == TrackPresence::Silenced {
        painter.rect_filled(rect, CARD_RADIUS, params.config.theme.clip_veil);
    }
    painter.rect_stroke(
        // Обводим прямоугольник клипа по краю.
        rect,
        // Скругление рамки 6 пикселей.
        CARD_RADIUS,
        // Рамка 2 пикселя цветом выбора.
        selection_stroke(&params.config.theme, state, 2.0),
        // Линия строго по краю.
        egui::StrokeKind::Inside,
    );
    // Кольцо клавиатурного фокуса обводит плашку целиком.
    draw_focus_ring_in(painter.clone(), rect, CARD_RADIUS, state, params.config);
}

/// Имя и длительность в видимой части клипа: у длинного клипа, начало которого уехало
/// за край, имя остаётся на экране.
fn paint_title(painter: &Painter, rect: Rect, params: ClipChipParams<'_>) {
    let theme = &params.config.theme;
    let shown = rect.intersect(painter.clip_rect());
    if !shown.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(shown);
    let middle = rect.top() + CLIP_TITLE_HEIGHT / 2.0;
    let mut right = shown.right() - TITLE_INSET;
    if shown.width() >= DURATION_MIN_WIDTH {
        let length = retime_note(params.clip) + &format_timecode_short(params.clip.duration());
        let place = painter.text(
            Pos2::new(right, middle),
            Align2::RIGHT_CENTER,
            length,
            fonts::digits(9.5),
            theme.clip_meta,
        );
        right = place.left() - TITLE_INSET;
    }
    let left = shown.left() + TITLE_INSET;
    let mut name = LayoutJob::simple_singleline(
        params.clip.title().to_owned(),
        FontId::proportional(11.0),
        theme.clip_label,
    );
    name.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
    let name = painter.layout_job(name);
    painter.galley(
        Pos2::new(left, middle - name.size().y / 2.0),
        name,
        theme.clip_label,
    );
}

// Описываем плашку для программы чтения с экрана: имя клипа и его выбранность.
pub fn announce_clip_chip(
    // Отклик плашки: он несёт признак выбранности и право на подсказку.
    response: &egui::Response,
    // Данные клипа для подписи и подсказки.
    clip: &Clip,
    // Отметка выбора клипа.
    selection: Selection,
) {
    // Имя клипа и его выбранность нужны программе чтения с экрана.
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            selection.is_selected(),
            clip.title(),
        )
    });
    // Во время жеста подсказка закрыла бы соседнюю дорожку и числа самой правки.
    if response.ctx.input(|input| input.pointer.any_down()) {
        return;
    }
    // Подсказка показывает границы клипа: секунды здесь нужны только для подписи.
    // Копия отклика нужна потому, что показ подсказки забирает отклик себе.
    response.clone().on_hover_text(format!(
        "{}: {:.1}s - {:.1}s",
        clip.title(),
        clip.start().as_secs_f64(),
        clip.end().as_secs_f64()
    ));
}

// Признаки плашки: мышь и фокус приходят от отклика, выделение — от модели.
pub fn clip_chip_state(
    // Отклик плашки из области дорожки.
    response: &egui::Response,
    // Отметка выбора клипа.
    selection: Selection,
) -> ControlState {
    // Доступность полная: плашку клипа панель не выключает.
    ControlState::of(response, selection, Availability::enabled())
}
