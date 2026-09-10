//! Клип таймлайна: рисованная плашка с киноплёнкой, волной и названием.
//! Видео показывает кадры, аудио волну, текст и эффекты простую плашку.

// Импортируем контекст для размещения виджета.
use eframe::egui::Ui;
// Импортируем вектор размера клипа.
use eframe::egui::Vec2;
// Импортируем отклик кликабельности.
use eframe::egui::Response;
// Импортируем описание виджета для программы чтения с экрана.
use eframe::egui::{WidgetInfo, WidgetType};
// Импортируем чувствительность к кликам.
use eframe::egui::Sense;
// Импортируем точку для фигур кадров.
use eframe::egui::Pos2;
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
// Импортируем тип клипа и тип дорожки.
use crate::model::project::{Clip, TrackKind};
// Импортируем короткую строку времени для подписи.
use crate::state::format_timecode_short;
use crate::widgets::chrome::draw_focus_ring;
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
    // Контекст для живописца.
    ui: &Ui,
    // Прямоугольник клипа для кадров.
    area: eframe::egui::Rect,
    // Номер клипа для сдвига силуэтов.
    offset: usize,
    // Соотношение сторон кадра проекта: кадры плёнки не притворяются шестнадцать к девяти.
    frame_aspect: f32,
) {
    // Берём живописца клипа.
    let painter = ui.painter_at(area);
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
        let frame = eframe::egui::Rect::from_min_size(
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
    // Контекст для живописца.
    ui: &Ui,
    // Прямоугольник клипа для волны.
    area: eframe::egui::Rect,
) {
    // Берём живописца клипа.
    let painter = ui.painter_at(area);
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

// Пакет параметров плашки клипа вместо девяти отдельных аргументов.
#[derive(Debug, Clone, Copy)]
// Объявляем публичную структуру параметров.
pub struct ClipChipParams<'a> {
    // Данные клипа для имени и длительности.
    pub clip: &'a Clip,
    // Тип дорожки для выбора начинки.
    pub kind: TrackKind,
    // Ширина клипа по зуму таймлайна.
    pub width: f32,
    // Высота клипа по типу дорожки.
    pub height: f32,
    // Заливка плашки из темы.
    pub fill: Color32,
    // Отметка выбора клипа для бирюзовой рамки.
    pub selection: Selection,
    // Номер клипа для сдвига кадров плёнки.
    pub offset: usize,
    // Соотношение сторон кадра проекта для кадров плёнки.
    pub frame_aspect: f32,
    // Конфиг с бирюзовым цветом рамки.
    pub config: &'a AppConfig,
}

// Рисуем клип таймлайна, возвращаем отклик клика.
pub fn clip_chip(
    // Контекст дорожки, куда рисуем клип.
    ui: &mut Ui,
    // Пакет параметров плашки одной структурой.
    params: ClipChipParams<'_>,
) -> Response {
    // Резервируем место под клип с чувствительностью к клику.
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(params.width.max(60.0), params.height),
        Sense::click(),
    );
    // Берём живописца клипа.
    let painter = ui.painter_at(rect);
    // Заливаем плашку цветом типа дорожки.
    painter.rect_filled(rect, 6.0, params.fill);
    // Рисуем начинку по типу дорожки.
    match params.kind {
        // Видео показывает киноплёнку.
        TrackKind::Video => {
            // Рисуем ряд кадров внутри плашки.
            filmstrip_row(ui, rect, params.offset, params.frame_aspect);
        }
        // Аудио показывает волну звука.
        TrackKind::Audio => {
            // Рисуем волну внутри плашки.
            audio_waveform(ui, rect);
        }
        // Текст и эффекты остаются простой плашкой.
        _ => {}
    }
    // Считаем, сколько символов имени влезает в ширину.
    let maximum = ((params.width - 70.0) / 6.0).floor().max(3.0) as usize;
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
    // Рисуем длительность клипа справа вверху шапки.
    painter.text(
        // Позиция длительности справа с отступом.
        Pos2::new(rect.right() - 6.0, rect.top() + 3.0),
        // Якорим текст по правому верху.
        Align2::RIGHT_TOP,
        // Форматируем длительность короткой строкой.
        format_timecode_short(
            // Длительность клипа приходит из точной модели времени.
            params.clip.duration(),
        ),
        // Шрифт 10 пунктов.
        FontId::proportional(10.0),
        // Приглушённый текст длительности.
        Color32::from_rgb(170, 176, 186),
    );
    // Рамка выделения: бирюзовая у выбранного клипа, прозрачная у остальных.
    // Доступность полная: плашку клипа панель не выключает.
    let state = ControlState::of(&response, params.selection, Availability::enabled());
    painter.rect_stroke(
        // Обводим весь прямоугольник клипа.
        rect.shrink(1.0),
        // Скругление рамки 6 пикселей.
        6.0,
        // Рамка 2 пикселя цветом выбора.
        selection_stroke(&params.config.theme, state, 2.0),
        // Линия строго по краю.
        eframe::egui::StrokeKind::Inside,
    );
    // Кольцо клавиатурного фокуса обводит плашку целиком.
    draw_focus_ring(ui, rect.shrink(1.0), 6.0, state, params.config);
    // Имя клипа и его выбранность нужны программе чтения с экрана.
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            true,
            params.selection.is_selected(),
            params.clip.name(),
        )
    });
    // Вешаем подсказку с границами клипа.
    let response = response.on_hover_text(format!(
        // Форматируем границы клипа через дефис.
        "{}: {:.1}s - {:.1}s",
        // Подставляем имя клипа.
        params.clip.name(),
        // Подставляем начало клипа: секунды нужны только для подписи.
        params.clip.start().as_secs_f64(),
        // Подставляем конец клипа.
        params.clip.end().as_secs_f64()
    ));
    // Возвращаем отклик вызывателю.
    response
}
