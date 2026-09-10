//! Рисуемое концертное превью для демо-редактора без внешнего декодера.
//! Сцена намеренно отделена от панели плеера: она отвечает только за кадр.

use eframe::egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

// Параметры визуального состояния сцены, которые принадлежат выбранному клипу.
#[derive(Debug, Clone, Copy)]
pub struct SceneParams {
    // Масштаб рамки преобразования в процентах.
    pub scale: f32,
    // Горизонтальное смещение рамки преобразования.
    pub offset_x: f32,
    // Вертикальное смещение рамки преобразования.
    pub offset_y: f32,
    // Непрозрачность рамки преобразования.
    pub opacity: f32,
}

// Интерполируем каналы двух цветов для мягкого света сцены.
fn mix_channel(start: u8, end: u8, t: f32) -> u8 {
    // Считаем канал и ограничиваем его допустимым диапазоном байта.
    (f32::from(start) + (f32::from(end) - f32::from(start)) * t.clamp(0.0, 1.0)) as u8
}

// Рисуем стилизованный концертный кадр и возвращаем отклик занимаемой области.
pub fn concert_frame(
    ui: &mut Ui,
    size: Vec2,
    params: SceneParams,
) -> Response {
    // Резервируем точную 16:9 область под кадр и принимаем клик по нему.
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Берём живописца, ограниченного границами кадра.
    let painter = ui.painter_at(rect);
    // Заполняем фон тёмным фиолетовым сценическим светом полосами.
    for band_index in 0..24 {
        // Переводим индекс в долю ширины кадра.
        let t = band_index as f32 / 23.0;
        // Вычисляем границы текущей вертикальной полосы.
        let band = Rect::from_min_max(
            Pos2::new(
                rect.left() + rect.width() * t,
                rect.top(),
            ),
            Pos2::new(
                rect.left() + rect.width() * (t + 1.0 / 23.0),
                rect.bottom(),
            ),
        );
        // Меняем цвет от синего прожектора слева к почти чёрному справа.
        let color = Color32::from_rgb(
            mix_channel(35, 8, t),
            mix_channel(28, 10, t),
            mix_channel(111, 24, t),
        );
        // Закрашиваем часть фона без зазоров.
        painter.rect_filled(band, 0.0, color);
    }
    // Добавляем размытый световой круг на дальнем плане.
    painter.circle_filled(
        Pos2::new(
            rect.left() + rect.width() * 0.25,
            rect.top() + rect.height() * 0.26,
        ),
        rect.width() * 0.22,
        Color32::from_rgba_unmultiplied(79, 72, 194, 70),
    );
    // Рисуем сцену и клавиатуру в нижней трети кадра.
    let keys = Rect::from_min_max(
        Pos2::new(
            rect.left(),
            rect.top() + rect.height() * 0.73,
        ),
        rect.right_bottom(),
    );
    // Тёмная крышка клавиатуры перекрывает нижний край артистов.
    painter.rect_filled(keys, 0.0, Color32::from_rgb(12, 14, 17));
    // Добавляем отражающийся край инструмента.
    painter.line_segment(
        [
            Pos2::new(keys.left(), keys.top() + 3.0),
            Pos2::new(keys.right(), keys.top() - 6.0),
        ],
        Stroke::new(2.0, Color32::from_rgb(105, 114, 128)),
    );
    // Рисуем силуэт рубашки музыканта слева.
    let musician_body = [
        Pos2::new(
            rect.left() + rect.width() * 0.12,
            rect.bottom(),
        ),
        Pos2::new(
            rect.left() + rect.width() * 0.19,
            rect.top() + rect.height() * 0.42,
        ),
        Pos2::new(
            rect.left() + rect.width() * 0.48,
            rect.bottom(),
        ),
    ];
    // Заливаем силуэт клетчатой красно-синей рубашкой.
    painter.add(Shape::convex_polygon(
        musician_body.to_vec(),
        Color32::from_rgb(53, 56, 85),
        Stroke::NONE,
    ));
    // Добавляем линии клетки на рубашке.
    for line_index in 0..8 {
        // Считаем горизонтальную координату полосы клетки.
        let x =
            rect.left() + rect.width() * (0.15 + line_index as f32 * 0.035);
        // Рисуем тонкую красную вертикаль поверх силуэта.
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + rect.height() * 0.48),
                Pos2::new(x + 24.0, rect.bottom()),
            ],
            Stroke::new(1.0, Color32::from_rgb(151, 73, 76)),
        );
    }
    // Рисуем голову музыканта.
    let musician_head = Pos2::new(
        rect.left() + rect.width() * 0.34,
        rect.top() + rect.height() * 0.30,
    );
    // Волосы лежат позади лица и дают узнаваемый тёмный контур.
    painter.circle_filled(
        musician_head,
        rect.height() * 0.16,
        Color32::from_rgb(42, 30, 24),
    );
    // Лицо рисуем поверх волос тёплым цветом сцены.
    painter.circle_filled(
        Pos2::new(musician_head.x + 8.0, musician_head.y + 5.0),
        rect.height() * 0.105,
        Color32::from_rgb(205, 166, 137),
    );
    // Рисуем микрофон и его стойку перед музыкантом.
    painter.line_segment(
        [
            Pos2::new(musician_head.x + 15.0, musician_head.y + 12.0),
            Pos2::new(
                rect.left() + rect.width() * 0.59,
                rect.top() + rect.height() * 0.57,
            ),
        ],
        Stroke::new(3.0, Color32::from_rgb(112, 120, 132)),
    );
    // Добавляем тёмную головку микрофона.
    painter.circle_filled(
        Pos2::new(
            rect.left() + rect.width() * 0.59,
            rect.top() + rect.height() * 0.57,
        ),
        5.0,
        Color32::from_rgb(48, 52, 57),
    );
    // Рисуем тёмную фигуру певицы справа.
    let singer_head = Pos2::new(
        rect.left() + rect.width() * 0.78,
        rect.top() + rect.height() * 0.37,
    );
    // Длинные волосы образуют внешний тёмный контур.
    painter.circle_filled(
        singer_head,
        rect.height() * 0.15,
        Color32::from_rgb(47, 30, 26),
    );
    // Лицо остаётся частично закрытым волосами и микрофоном.
    painter.circle_filled(
        Pos2::new(singer_head.x - 4.0, singer_head.y + 5.0),
        rect.height() * 0.09,
        Color32::from_rgb(217, 176, 150),
    );
    // Топ певицы завершаем простым светлым силуэтом до клавиатуры.
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(singer_head.x - 28.0, singer_head.y + 26.0),
            Pos2::new(singer_head.x + 22.0, singer_head.y + 28.0),
            Pos2::new(singer_head.x + 40.0, keys.top()),
            Pos2::new(singer_head.x - 40.0, keys.top()),
        ],
        Color32::from_rgb(186, 179, 180),
        Stroke::NONE,
    ));
    // Рисуем микрофон певицы вертикально у лица.
    painter.line_segment(
        [
            Pos2::new(singer_head.x + 13.0, singer_head.y + 5.0),
            Pos2::new(singer_head.x + 6.0, keys.top() + 7.0),
        ],
        Stroke::new(3.0, Color32::from_rgb(58, 60, 64)),
    );
    // Рисуем тонкую белую рамку активного клипа.
    let center = rect.center()
        + Vec2::new(
            params.offset_x * 0.05,
            params.offset_y * 0.05,
        );
    // Преобразуем масштаб из процентов в коэффициент без чрезмерного увеличения.
    let factor = (params.scale / 100.0).clamp(0.1, 2.0);
    // Строим рамку вокруг центра с учётом масштаба выбранного клипа.
    let frame = Rect::from_center_size(center, rect.size() * factor);
    // Переводим процент прозрачности в альфа-канал границы.
    let alpha = (params.opacity.clamp(0.0, 100.0) * 2.55) as u8;
    // Рамка показывает, что transform-инспектор действительно влияет на превью.
    painter.rect_stroke(
        frame,
        0.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(238, 247, 248, alpha)),
        eframe::egui::StrokeKind::Inside,
    );
    // Возвращаем отклик для возможного дальнейшего управления кадром.
    response
}
