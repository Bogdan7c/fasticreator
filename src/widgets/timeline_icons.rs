//! Рисованные значки таймлайна: кнопки тулбара и заголовков дорожек.
//! Фигуры через Painter, шрифтовые глифы не используются.

// Импортируем живописца для линий и кругов.
use eframe::egui::Painter;
// Импортируем прямоугольник области значка.
use eframe::egui::Rect;
// Импортируем цвет линий и заливок.
use eframe::egui::Color32;
// Импортируем точку для концов отрезков.
use eframe::egui::Pos2;
// Импортируем обводку линий.
use crate::widgets::icons::stroke_segment;
use eframe::egui::Stroke;
use eframe::egui::Vec2;

// Вид значка таймлайна: кнопки тулбара и заголовков дорожек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем рисуемые значки монтажа.
pub enum TimelineIconKind {
    // Стрелка-курсор выбора.
    Cursor,
    // Лезвие разделения.
    Split,
    // Корзина удаления.
    Delete,
    // Флажок маркера.
    Marker,
    // Раскрываемые keyframe-lanes на timeline.
    Keyframes,
    // Пауза при скраббинге: две стойки паузы и линия линейки под ними.
    PauseOnScrub,
    // Подкова магнита прилипания.
    Magnet,
    // Два кольца связи дорожек.
    Link,
    // Рамка вписывания проекта.
    Fit,
    // Глаз видимости дорожки.
    Eye,
    // Замок блокировки дорожки.
    Lock,
    Volume,
    Undo,
    Redo,
    SplitLeft,
    SplitRight,
    Freeze,
    Reverse,
    Mirror,
    Rotate,
    Crop,
    Transcript,
    SplitScreen,
    Mic,
    Snap,
    PreviewAxis,
    ZoomIn,
    ZoomOut,
    Film,
    More,
}

// Рисуем дугу окружности отрезками между углами в радианах.
fn arc(
    // Живописец текущего слоя.
    painter: &Painter,
    // Центр окружности дуги.
    center: Pos2,
    // Радиус дуги.
    radius: f32,
    // Начальный угол в радианах.
    start: f32,
    // Конечный угол в радианах.
    end: f32,
    // Число отрезков дуги.
    steps: usize,
    // Обводка линии дуги.
    stroke: Stroke,
) {
    // Перебираем шаги дуги для отрезков.
    for step in 0..steps {
        // Считаем долю начала отрезка.
        let start_t = step as f32 / steps as f32;
        // Считаем долю конца отрезка.
        let end_t = (step + 1) as f32 / steps as f32;
        // Считаем угол начала отрезка.
        let angle_a = start + (end - start) * start_t;
        // Считаем угол конца отрезка.
        let angle_b = start + (end - start) * end_t;
        // Рисуем один отрезок дуги.
        stroke_segment(
            // Передаём живописца дальше.
            painter,
            // Точка начала на окружности.
            Pos2::new(
                center.x + radius * angle_a.cos(),
                center.y + radius * angle_a.sin(),
            ),
            // Точка конца на окружности.
            Pos2::new(
                center.x + radius * angle_b.cos(),
                center.y + radius * angle_b.sin(),
            ),
            // Копируем обводку линии.
            stroke,
        );
    }
}

// Рисуем значок таймлайна внутри квадрата заданным цветом.
pub fn draw_timeline_icon(
    // Живописец текущего слоя.
    painter: &Painter,
    // Квадрат области значка 16 на 16.
    area: Rect,
    // Какой значок рисовать.
    kind: TimelineIconKind,
    // Цвет линий и заливок.
    color: Color32,
) {
    // Считаем центр квадрата для симметрии.
    let center = area.center();
    // Собираем тонкую обводку линий.
    let stroke = Stroke::new(1.4, color);
    // Константа половины пи для вертикалей дуг.
    let pi = std::f32::consts::PI;
    // Выбираем рисунок по виду значка.
    match kind {
        // Стрелка-курсор выбора.
        TimelineIconKind::Cursor => {
            // Готовим точки стрелки курсора.
            let points = vec![
                // Остриё стрелки вверху слева.
                Pos2::new(center.x - 4.0, center.y - 6.0),
                // Правый край стрелки.
                Pos2::new(center.x + 2.0, center.y + 1.0),
                // Внутренний вырез стрелки.
                Pos2::new(center.x - 0.5, center.y + 0.5),
                // Низ ножки стрелки.
                Pos2::new(center.x + 1.0, center.y + 6.0),
                // Верх ножки стрелки.
                Pos2::new(center.x - 1.5, center.y + 6.0),
                // Внутренний угол стрелки.
                Pos2::new(center.x - 3.0, center.y + 0.5),
            ];
            // Заливаем стрелку цветом.
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        // Лезвие разделения.
        TimelineIconKind::Split => {
            // Рисуем диагональ лезвия.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y + 5.0),
                Pos2::new(center.x + 5.0, center.y - 5.0),
                stroke,
            );
            // Рисуем ручку лезвия короткой чертой.
            stroke_segment(
                painter,
                Pos2::new(center.x + 1.0, center.y + 5.0),
                Pos2::new(center.x + 5.0, center.y + 1.0),
                stroke,
            );
        }
        // Корзина удаления.
        TimelineIconKind::Delete => {
            // Рисуем крышку корзины.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y - 3.5),
                Pos2::new(center.x + 5.0, center.y - 3.5),
                stroke,
            );
            // Рисуем левую стенку корзины.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y - 3.5),
                Pos2::new(center.x - 3.0, center.y + 5.0),
                stroke,
            );
            // Рисуем правую стенку корзины.
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.0, center.y - 3.5),
                Pos2::new(center.x + 3.0, center.y + 5.0),
                stroke,
            );
            // Рисуем дно корзины.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y + 5.0),
                Pos2::new(center.x + 3.0, center.y + 5.0),
                stroke,
            );
            // Рисуем ручку крышки.
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.5, center.y - 3.5),
                Pos2::new(center.x - 1.5, center.y - 5.5),
                stroke,
            );
            // Рисуем вторую сторону ручки.
            stroke_segment(
                painter,
                Pos2::new(center.x + 1.5, center.y - 3.5),
                Pos2::new(center.x + 1.5, center.y - 5.5),
                stroke,
            );
        }
        // Флажок маркера.
        TimelineIconKind::Marker => {
            // Рисуем древко флажка.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y - 6.0),
                Pos2::new(center.x - 3.0, center.y + 6.0),
                stroke,
            );
            // Рисуем верх полотнища.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y - 6.0),
                Pos2::new(center.x + 5.0, center.y - 3.5),
                stroke,
            );
            // Рисуем низ полотнища.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y - 1.0),
                Pos2::new(center.x + 5.0, center.y - 3.5),
                stroke,
            );
        }
        // Diamond keyframe: контур совпадает с маркерами в раскрытой lane.
        TimelineIconKind::Keyframes => {
            let top = Pos2::new(center.x, center.y - 5.0);
            let right = Pos2::new(center.x + 5.0, center.y);
            let bottom = Pos2::new(center.x, center.y + 5.0);
            let left = Pos2::new(center.x - 5.0, center.y);
            stroke_segment(painter, top, right, stroke);
            stroke_segment(painter, right, bottom, stroke);
            stroke_segment(painter, bottom, left, stroke);
            stroke_segment(painter, left, top, stroke);
        }
        // Подкова магнита прилипания.
        TimelineIconKind::Magnet => {
            // Рисуем левую ножку подковы.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y - 6.0),
                Pos2::new(center.x - 4.0, center.y + 1.0),
                stroke,
            );
            // Рисуем правую ножку подковы.
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.0, center.y - 6.0),
                Pos2::new(center.x + 4.0, center.y + 1.0),
                stroke,
            );
            // Рисуем низ подковы дугой.
            arc(
                painter,
                Pos2::new(center.x, center.y + 1.0),
                4.0,
                0.0,
                pi,
                8,
                stroke,
            );
            // Рисуем левый наконечник белым утолщением.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y - 6.0),
                Pos2::new(center.x - 4.0, center.y - 3.5),
                Stroke::new(3.0, color),
            );
            // Рисуем правый наконечник белым утолщением.
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.0, center.y - 6.0),
                Pos2::new(center.x + 4.0, center.y - 3.5),
                Stroke::new(3.0, color),
            );
        }
        // Два кольца связи дорожек.
        TimelineIconKind::Link => {
            // Рисуем левое кольцо цепи.
            painter.circle_stroke(Pos2::new(center.x - 3.0, center.y), 3.5, stroke);
            // Рисуем правое кольцо цепи.
            painter.circle_stroke(Pos2::new(center.x + 3.0, center.y), 3.5, stroke);
        }
        // Рамка вписывания проекта.
        TimelineIconKind::Fit => {
            // Рисуем контур рамки.
            painter.rect_stroke(
                area.shrink(3.0),
                1.0,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
            // Рисуем горизонтальную стрелку внутри.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y),
                Pos2::new(center.x + 4.0, center.y),
                stroke,
            );
            // Рисуем левый наконечник стрелки.
            stroke_segment(
                painter,
                Pos2::new(center.x - 2.0, center.y - 2.0),
                Pos2::new(center.x - 4.0, center.y),
                stroke,
            );
            // Рисуем правый наконечник стрелки.
            stroke_segment(
                painter,
                Pos2::new(center.x + 2.0, center.y - 2.0),
                Pos2::new(center.x + 4.0, center.y),
                stroke,
            );
        }
        // Глаз видимости дорожки.
        TimelineIconKind::Eye => {
            // Рисуем контур глаза эллипсом из двух дуг.
            arc(painter, center, 5.5, pi * 0.15, pi * 0.85, 8, stroke);
            // Рисуем нижнюю дугу глаза.
            arc(painter, center, 5.5, pi * 1.15, pi * 1.85, 8, stroke);
            // Рисуем зрачок точкой.
            painter.circle_filled(center, 1.8, color);
        }
        // Замок блокировки дорожки.
        TimelineIconKind::Lock => {
            // Рисуем дужку замка верхней дугой.
            arc(
                painter,
                Pos2::new(center.x, center.y - 1.0),
                3.0,
                pi,
                pi * 2.0,
                8,
                stroke,
            );
            // Рисуем корпус замка прямоугольником.
            painter.rect_stroke(
                // Корпус занимает нижнюю половину значка.
                Rect::from_min_max(
                    // Левый верхний угол корпуса.
                    Pos2::new(center.x - 4.5, center.y - 1.0),
                    // Правый нижний угол корпуса.
                    Pos2::new(center.x + 4.5, center.y + 5.5),
                ),
                // Скругляем корпус на 1 пиксель.
                1.0,
                // Копируем обводку линий.
                stroke,
                // Линия строго по краю.
                eframe::egui::StrokeKind::Inside,
            );
        }
        // Динамик звука дорожки.
        TimelineIconKind::Volume => {
            // Готовим точки рупора динамика.
            let horn = vec![
                // Верхний левый угол рупора.
                Pos2::new(center.x - 5.5, center.y - 2.5),
                // Верхний правый угол рупора.
                Pos2::new(center.x - 1.5, center.y - 2.5),
                // Нижний правый угол рупора.
                Pos2::new(center.x - 1.5, center.y + 2.5),
                // Нижний левый угол рупора.
                Pos2::new(center.x - 5.5, center.y + 2.5),
            ];
            // Заливаем рупор цветом.
            painter.add(eframe::egui::Shape::convex_polygon(
                horn,
                color,
                Stroke::NONE,
            ));
            // Рисуем заднюю стенку динамика.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.5, center.y - 2.5),
                Pos2::new(center.x - 5.5, center.y + 2.5),
                stroke,
            );
            // Рисуем ближнюю волну звука.
            arc(
                painter,
                Pos2::new(center.x - 1.0, center.y),
                3.0,
                -pi * 0.4,
                pi * 0.4,
                6,
                stroke,
            );
            // Рисуем дальнюю волну звука.
            arc(
                painter,
                Pos2::new(center.x - 1.0, center.y),
                5.5,
                -pi * 0.4,
                pi * 0.4,
                6,
                stroke,
            );
        }
        TimelineIconKind::Undo => {
            arc(painter, center, 5.0, pi * 0.15, pi * 1.55, 10, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y - 1.0),
                Pos2::new(center.x - 2.0, center.y - 4.5),
                stroke,
            );
        }
        TimelineIconKind::Redo => {
            arc(painter, center, 5.0, pi * 0.45, pi * 1.85, 10, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x + 5.0, center.y - 1.0),
                Pos2::new(center.x + 2.0, center.y - 4.5),
                stroke,
            );
        }
        TimelineIconKind::SplitLeft => {
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.5, center.y),
                Pos2::new(center.x - 1.5, center.y),
                stroke,
            );
        }
        TimelineIconKind::SplitRight => {
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 1.5, center.y),
                Pos2::new(center.x + 5.5, center.y),
                stroke,
            );
        }
        TimelineIconKind::Freeze => {
            painter.circle_stroke(center, 5.5, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 5.5),
                Pos2::new(center.x, center.y + 5.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.5, center.y),
                Pos2::new(center.x + 5.5, center.y),
                stroke,
            );
        }
        TimelineIconKind::Reverse => {
            stroke_segment(
                painter,
                Pos2::new(center.x + 5.0, center.y - 4.5),
                Pos2::new(center.x - 5.0, center.y),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y),
                Pos2::new(center.x + 5.0, center.y + 4.5),
                stroke,
            );
        }
        TimelineIconKind::Mirror => {
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
            painter.add(eframe::egui::Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 5.5, center.y - 4.0),
                    Pos2::new(center.x - 1.0, center.y),
                    Pos2::new(center.x - 5.5, center.y + 4.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        TimelineIconKind::Rotate => {
            arc(painter, center, 5.0, pi * 0.2, pi * 1.6, 10, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.5, center.y - 2.0),
                Pos2::new(center.x + 1.0, center.y - 4.5),
                stroke,
            );
        }
        TimelineIconKind::Crop => {
            painter.rect_stroke(
                area.shrink(3.5),
                0.0,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
        }
        TimelineIconKind::Transcript => {
            painter.rect_stroke(
                area.shrink(2.5),
                1.5,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.5, center.y - 1.5),
                Pos2::new(center.x + 3.5, center.y - 1.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.5, center.y + 1.8),
                Pos2::new(center.x + 1.5, center.y + 1.8),
                stroke,
            );
        }
        TimelineIconKind::SplitScreen => {
            painter.rect_stroke(
                area.shrink(2.5),
                1.0,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 2.5),
                Pos2::new(center.x, area.bottom() - 2.5),
                stroke,
            );
        }
        TimelineIconKind::Mic => {
            painter.rect_stroke(
                Rect::from_center_size(Pos2::new(center.x, center.y - 1.5), Vec2::new(6.0, 8.0)),
                3.0,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
            arc(painter, center, 4.5, 0.15, pi - 0.15, 8, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y + 3.5),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
        }
        // Пауза при скраббинге: знак паузы над штрихом линейки.
        TimelineIconKind::PauseOnScrub => {
            // Левая стойка знака паузы.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y - 6.0),
                Pos2::new(center.x - 3.0, center.y + 1.5),
                stroke,
            );
            // Правая стойка знака паузы.
            stroke_segment(
                painter,
                Pos2::new(center.x + 3.0, center.y - 6.0),
                Pos2::new(center.x + 3.0, center.y + 1.5),
                stroke,
            );
            // Линия линейки под стойками: скраббинг идёт по линейке.
            stroke_segment(
                painter,
                Pos2::new(center.x - 6.0, center.y + 5.0),
                Pos2::new(center.x + 6.0, center.y + 5.0),
                stroke,
            );
        }
        TimelineIconKind::Snap => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y - 3.0),
                Pos2::new(center.x + 4.0, center.y - 3.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y + 3.0),
                Pos2::new(center.x + 4.0, center.y + 3.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 5.5),
                Pos2::new(center.x, center.y + 5.5),
                stroke,
            );
        }
        TimelineIconKind::PreviewAxis => {
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_center_size(center, Vec2::new(8.0, 4.0)),
                1.0,
                color,
            );
        }
        TimelineIconKind::ZoomIn => {
            painter.circle_stroke(center, 5.0, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y),
                Pos2::new(center.x + 3.0, center.y),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 3.0),
                Pos2::new(center.x, center.y + 3.0),
                stroke,
            );
        }
        TimelineIconKind::ZoomOut => {
            painter.circle_stroke(center, 5.0, stroke);
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y),
                Pos2::new(center.x + 3.0, center.y),
                stroke,
            );
        }
        TimelineIconKind::Film => {
            painter.rect_stroke(
                area.shrink(2.5),
                1.5,
                stroke,
                eframe::egui::StrokeKind::Inside,
            );
            painter.add(eframe::egui::Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 2.0, center.y - 3.0),
                    Pos2::new(center.x + 3.5, center.y),
                    Pos2::new(center.x - 2.0, center.y + 3.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        TimelineIconKind::More => {
            for step in -1i32..=1 {
                painter.circle_filled(
                    Pos2::new(center.x + step as f32 * 4.0, center.y),
                    1.2,
                    color,
                );
            }
        }
    }
}
