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
use egui::FontId;
// Импортируем конфиг для бирюзовой рамки.
use crate::config::AppConfig;
// Импортируем тип клипа, тип дорожки и состояние признаков контрола.
use crate::model::project::{Clip, ClipMotion, Speed};
// Импортируем короткую строку времени для подписи.
use crate::state::format_timecode_short;
use crate::widgets::chrome::draw_focus_ring_in;
use crate::widgets::control::{Availability, ControlState, Selection, selection_stroke};

/// Высота строки с названием и длительностью.
const CLIP_TITLE_HEIGHT: f32 = 17.0;
/// Отступ начинки от нижней кромки клипа.
const CLIP_BODY_MARGIN: f32 = 2.0;
/// Выключенный клип затемнён целиком, но его содержимое ещё узнаётся.
const DISABLED_VEIL: Color32 = Color32::from_rgba_premultiplied(16, 17, 20, 178);
const FADE_SHADE: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 130);
const FADE_LINE: Color32 = Color32::from_rgba_premultiplied(170, 170, 170, 170);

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
fn paint_fades(painter: &Painter, body: Rect, clip: &Clip) {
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
            FADE_SHADE,
            egui::Stroke::NONE,
        ));
        painter.line_segment([bottom, full], egui::Stroke::new(1.0, FADE_LINE));
    }
}

// Обрезаем длинное имя под ширину с троеточием из точек.
fn shorten_name(
    // Полное имя клипа.
    name: &str,
    // Сколько символов влезает в плашку.
    maximum: usize,
) -> String {
    // Считаем символы имени без учёта байтов.
    let len = name.chars().count();
    // Если имя влезает, возвращаем как есть.
    if len <= maximum {
        // Копируем имя без изменений.
        return name.to_string();
    }
    // Режем имя по символам и добавляем три точки.
    let trimmed: String = name.chars().take(maximum).collect();
    // Склеиваем обрезок с точками.
    format!("{}...", trimmed)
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
    painter.rect_filled(rect, 6.0, params.fill);
    // Начинка занимает всё под строкой названия и не заходит на скруглённую рамку.
    let body = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + CLIP_TITLE_HEIGHT),
        Pos2::new(rect.right(), rect.bottom() - CLIP_BODY_MARGIN),
    );
    paint_body(painter, body);
    paint_fades(painter, body, params.clip);
    // Считаем, сколько символов имени влезает в ширину плашки.
    let maximum = ((rect.width() - 70.0) / 6.0).floor().max(3.0) as usize;
    // Рисуем имя клипа слева вверху шапки. У клипа в несколько точек оно не выходит за плашку,
    // иначе висело бы над соседом или над пустым местом.
    let inside = painter.with_clip_rect(painter.clip_rect().intersect(rect));
    inside.text(
        // Позиция имени с отступом от краёв.
        Pos2::new(rect.left() + 6.0, rect.top() + 3.0),
        // Якорим текст по левому верху.
        Align2::LEFT_TOP,
        // Обрезаем длинное имя под ширину.
        shorten_name(params.clip.title(), maximum),
        // Шрифт 11 пунктов.
        FontId::proportional(11.0),
        // Светлый текст названия.
        Color32::from_rgb(220, 224, 230),
    );
    // Длительность подписываем, только если для неё есть место: иначе подпись налезла бы на имя.
    if rect.width() >= 96.0 {
        // Рисуем длительность клипа справа вверху шапки.
        painter.text(
            // Позиция длительности справа с отступом.
            Pos2::new(rect.right() - 6.0, rect.top() + 3.0),
            // Якорим текст по правому верху.
            Align2::RIGHT_TOP,
            // Форматируем длительность короткой строкой.
            retime_note(params.clip) + &format_timecode_short(params.clip.duration()),
            // Шрифт 10 пунктов.
            FontId::proportional(10.0),
            // Приглушённый текст длительности.
            Color32::from_rgb(170, 176, 186),
        );
    }
    // Рамка выделения: бирюзовая у выбранного клипа, прозрачная у остальных.
    if !params.clip.enabled() || params.track == TrackPresence::Silenced {
        painter.rect_filled(rect, 6.0, DISABLED_VEIL);
    }
    painter.rect_stroke(
        // Обводим прямоугольник клипа по краю.
        rect.shrink(1.0),
        // Скругление рамки 6 пикселей.
        6.0,
        // Рамка 2 пикселя цветом выбора.
        selection_stroke(&params.config.theme, state, 2.0),
        // Линия строго по краю.
        egui::StrokeKind::Inside,
    );
    // Кольцо клавиатурного фокуса обводит плашку целиком.
    draw_focus_ring_in(painter.clone(), rect.shrink(1.0), 6.0, state, params.config);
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
