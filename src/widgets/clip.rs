//! Клип таймлайна: рисованная плашка с киноплёнкой, волной и названием.
//! Видео показывает кадры, аудио волну, текст и эффекты простую плашку.
//!
//! Плашка рисуется по готовому прямоугольнику: место ей выделяет таймлайн из общего перевода
//! время↔пиксели. Раньше виджет сам занимал место в раскладке egui и растягивал короткий клип
//! до декоративной минимальной ширины — из-за этого клипы расходились с линейкой.

// Импортируем живописец: плашка рисуется в области дорожки, а не в своём элементе раскладки.
use eframe::egui::Painter;
// Импортируем прямоугольник: размер плашки приходит снаружи.
use eframe::egui::Rect;
// Импортируем точку для фигур кадров.
use eframe::egui::Pos2;
// Импортируем вектор размера кадра плёнки.
use eframe::egui::Vec2;
// Импортируем цвет заливок.
use eframe::egui::Color32;
// Импортируем обводку рамки выделения.
use eframe::egui::Stroke;
// Импортируем якорь текста названия.
use eframe::egui::Align2;
// Импортируем шрифт названия.
use eframe::egui::FontId;
// Импортируем конфиг для бирюзовой рамки.
use crate::config::AppConfig;
// Импортируем тип клипа, тип дорожки и состояние признаков контрола.
use crate::model::project::{Clip, TrackKind};
// Импортируем короткую строку времени для подписи.
use crate::state::format_timecode_short;
use crate::widgets::chrome::draw_focus_ring_in;
use crate::widgets::control::{Availability, ControlState, Selection, selection_stroke};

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

// Рисуем ряд кадров киноплёнки внутри клипа.
fn filmstrip_row(
    // Живописец плашки: он уже ограничен областью клипа.
    painter: &Painter,
    // Прямоугольник клипа для кадров.
    area: Rect,
    // Номер клипа для сдвига силуэтов.
    offset: usize,
    // Соотношение сторон кадра проекта: кадры плёнки не притворяются шестнадцать к девяти.
    frame_aspect: f32,
) {
    // Считаем высоту кадра с отступами сверху и снизу.
    let frame_height = area.height() - 22.0;
    // Считаем ширину кадра по соотношению сторон проекта.
    let frame_width = frame_height * frame_aspect;
    // Считаем, сколько кадров влезает в ширину.
    let count = ((area.width() - 8.0) / (frame_width + 3.0)).floor() as usize;
    // Рисуем кадры слева направо с зазорами.
    for n in 0..count.max(1) {
        // Считаем левый край кадра.
        let left = area.left() + 4.0 + n as f32 * (frame_width + 3.0);
        // Готовим прямоугольник кадра.
        let frame = Rect::from_min_size(
            // Левый верхний угол кадра под шапкой.
            Pos2::new(left, area.top() + 18.0),
            // Размер кадра 16:9.
            Vec2::new(frame_width, frame_height),
        );
        // Заливаем кадр тёмным цветом плёнки.
        painter.rect_filled(frame, 2.0, Color32::from_rgb(12, 14, 16));
        // Считаем сдвиг силуэта по номеру кадра.
        let phase = ((n + offset) % 3) as f32;
        // Рисуем силуэт в кадре кругом.
        painter.circle_filled(
            // Центр силуэта со сдвигом по фазе.
            Pos2::new(frame.center().x - 4.0 + phase * 4.0, frame.center().y - 2.0),
            // Радиус силуэта от высоты кадра.
            frame_height * 0.22,
            // Приглушённый серо-зелёный цвет.
            Color32::from_rgb(52, 62, 56),
        );
    }
}

// Рисуем волну аудиоклипа вертикальными чёрточками.
fn audio_waveform(
    // Живописец плашки: он уже ограничен областью клипа.
    painter: &Painter,
    // Прямоугольник клипа для волны.
    area: Rect,
) {
    // Считаем, сколько чёрточек влезает по ширине.
    let count = ((area.width() - 8.0) / 4.0).floor() as usize;
    // Рисуем чёрточки слева направо.
    for n in 0..count.max(1) {
        // Считаем высоту чёрточки псевдослучайно по номеру.
        let height = 4.0 + ((n * 37) % 17) as f32;
        // Считаем горизонталь чёрточки.
        let x = area.left() + 4.0 + n as f32 * 4.0;
        // Рисуем одну вертикальную чёрточку.
        painter.line_segment(
            // Точки чёрточки вокруг центра клипа.
            [
                Pos2::new(x, area.center().y - height / 2.0),
                Pos2::new(x, area.center().y + height / 2.0),
            ],
            // Тонкая светлая линия волны.
            Stroke::new(1.2, Color32::from_rgb(140, 180, 150)),
        );
    }
}

// Пакет параметров плашки клипа вместо восьми отдельных аргументов.
#[derive(Debug, Clone, Copy)]
// Объявляем публичную структуру параметров.
pub struct ClipChipParams<'a> {
    // Данные клипа для имени и длительности.
    pub clip: &'a Clip,
    // Тип дорожки для выбора начинки.
    pub kind: TrackKind,
    // Заливка плашки из темы.
    pub fill: Color32,
    // Номер клипа для сдвига кадров плёнки.
    pub offset: usize,
    // Соотношение сторон кадра проекта для кадров плёнки.
    pub frame_aspect: f32,
    // Конфиг с бирюзовым цветом рамки.
    pub config: &'a AppConfig,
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
) {
    // Заливаем плашку цветом типа дорожки.
    painter.rect_filled(rect, 6.0, params.fill);
    // Рисуем начинку по типу дорожки.
    match params.kind {
        // Видео показывает киноплёнку.
        TrackKind::Video => {
            // Рисуем ряд кадров внутри плашки.
            filmstrip_row(painter, rect, params.offset, params.frame_aspect);
        }
        // Аудио показывает волну звука.
        TrackKind::Audio => {
            // Рисуем волну внутри плашки.
            audio_waveform(painter, rect);
        }
        // Текст и эффекты остаются простой плашкой.
        _ => {}
    }
    // Считаем, сколько символов имени влезает в ширину плашки.
    let maximum = ((rect.width() - 70.0) / 6.0).floor().max(3.0) as usize;
    // Рисуем имя клипа слева вверху шапки.
    painter.text(
        // Позиция имени с отступом от краёв.
        Pos2::new(rect.left() + 6.0, rect.top() + 3.0),
        // Якорим текст по левому верху.
        Align2::LEFT_TOP,
        // Обрезаем длинное имя под ширину.
        shorten_name(params.clip.name(), maximum),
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
            format_timecode_short(params.clip.duration()),
            // Шрифт 10 пунктов.
            FontId::proportional(10.0),
            // Приглушённый текст длительности.
            Color32::from_rgb(170, 176, 186),
        );
    }
    // Рамка выделения: бирюзовая у выбранного клипа, прозрачная у остальных.
    painter.rect_stroke(
        // Обводим прямоугольник клипа по краю.
        rect.shrink(1.0),
        // Скругление рамки 6 пикселей.
        6.0,
        // Рамка 2 пикселя цветом выбора.
        selection_stroke(&params.config.theme, state, 2.0),
        // Линия строго по краю.
        eframe::egui::StrokeKind::Inside,
    );
    // Кольцо клавиатурного фокуса обводит плашку целиком.
    draw_focus_ring_in(painter.clone(), rect.shrink(1.0), 6.0, state, params.config);
}

// Описываем плашку для программы чтения с экрана: имя клипа и его выбранность.
pub fn announce_clip_chip(
    // Отклик плашки: он несёт признак выбранности и право на подсказку.
    response: &eframe::egui::Response,
    // Данные клипа для подписи и подсказки.
    clip: &Clip,
    // Отметка выбора клипа.
    selection: Selection,
) {
    // Имя клипа и его выбранность нужны программе чтения с экрана.
    response.widget_info(|| {
        eframe::egui::WidgetInfo::selected(
            eframe::egui::WidgetType::Button,
            true,
            selection.is_selected(),
            clip.name(),
        )
    });
    // Подсказка показывает границы клипа: секунды здесь нужны только для подписи.
    // Копия отклика нужна потому, что показ подсказки забирает отклик себе.
    response.clone().on_hover_text(format!(
        "{}: {:.1}s - {:.1}s",
        clip.name(),
        clip.start().as_secs_f64(),
        clip.end().as_secs_f64()
    ));
}

// Признаки плашки: мышь и фокус приходят от отклика, выделение — от модели.
pub fn clip_chip_state(
    // Отклик плашки из области дорожки.
    response: &eframe::egui::Response,
    // Отметка выбора клипа.
    selection: Selection,
) -> ControlState {
    // Доступность полная: плашку клипа панель не выключает.
    ControlState::of(response, selection, Availability::enabled())
}
