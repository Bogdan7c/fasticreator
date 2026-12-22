//! Рисованные значки таймлайна: кнопки тулбара и заголовков дорожек.
//! Фигуры через Painter, шрифтовые глифы не используются.

// Импортируем живописца для линий и кругов.
use egui::Painter;
// Импортируем прямоугольник области значка.
use egui::Rect;
// Импортируем цвет линий и заливок.
use egui::Color32;
// Импортируем точку для концов отрезков.
use egui::Pos2;
// Импортируем обводку линий.
use crate::icons::stroke_segment;
use egui::Stroke;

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
    /// Склейка, которую тянут в обе стороны.
    Trim,
    Freeze,
    /// Спидометр: полукруг шкалы и стрелка.
    Speed,
    /// Микшер: три ползунка на разной высоте.
    Mixer,
    /// Баланс звука: волна, уложенная между двумя линиями.
    Balance,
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
    // Заголовок дорожки текста: буквы «TI».
    TextTrack,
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
    // Значки, уже описанные таблицами штрихов, рисует общий код: форма измерена по эталону.
    if let Some(glyph) = crate::glyphs::for_timeline_icon(kind) {
        glyph.paint(painter, area.center(), color);
        return;
    }
    // Считаем центр квадрата для симметрии.
    let center = area.center();
    // Собираем тонкую обводку линий.
    let stroke = Stroke::new(1.4, color);
    // Константа половины пи для вертикалей дуг.
    let pi = std::f32::consts::PI;
    // Выбираем рисунок по виду значка.
    match kind {
        // Эти виды описаны таблицами штрихов и рисуются выше; сюда они попасть не могут.
        TimelineIconKind::Cursor
        | TimelineIconKind::Split
        | TimelineIconKind::Delete
        | TimelineIconKind::Marker
        | TimelineIconKind::Magnet
        | TimelineIconKind::Link
        | TimelineIconKind::Fit
        | TimelineIconKind::Undo
        | TimelineIconKind::Redo
        | TimelineIconKind::SplitLeft
        | TimelineIconKind::SplitRight
        | TimelineIconKind::Crop
        | TimelineIconKind::Mic
        | TimelineIconKind::Snap
        | TimelineIconKind::PreviewAxis
        | TimelineIconKind::ZoomIn
        | TimelineIconKind::ZoomOut
        | TimelineIconKind::Eye
        | TimelineIconKind::Lock
        | TimelineIconKind::Volume
        | TimelineIconKind::Film
        | TimelineIconKind::More
        | TimelineIconKind::TextTrack => {
            unreachable!("значок {kind:?} описан таблицей штрихов")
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
        // Снежинка: три оси с зубцами на концах.
        TimelineIconKind::Trim => {
            let vertical = |x: f32| [Pos2::new(x, center.y - 6.0), Pos2::new(x, center.y + 6.0)];
            let [top, bottom] = vertical(center.x);
            stroke_segment(painter, top, bottom, stroke);
            for side in [-1.0, 1.0] {
                let tip = Pos2::new(center.x + side * 7.0, center.y);
                let base = center.x + side * 3.0;
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        tip,
                        Pos2::new(base, center.y - 3.5),
                        Pos2::new(base, center.y + 3.5),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        TimelineIconKind::Freeze => {
            for turn in 0..3 {
                let axis = egui::Vec2::angled(
                    std::f32::consts::FRAC_PI_3 * turn as f32 + std::f32::consts::FRAC_PI_2,
                );
                for arm in [axis, -axis] {
                    let fork = center + arm * 3.2;
                    stroke_segment(painter, center, center + arm * 6.0, stroke);
                    for side in [arm.rot90(), -arm.rot90()] {
                        stroke_segment(painter, fork, fork + arm * 1.8 + side * 1.8, stroke);
                    }
                }
            }
        }
        TimelineIconKind::Mixer => {
            for (x, knob) in [(-5.0, 2.5), (0.0, -2.5), (5.0, 0.5)] {
                let x = center.x + x;
                let line = [Pos2::new(x, center.y - 6.0), Pos2::new(x, center.y + 6.0)];
                stroke_segment(painter, line[0], line[1], stroke);
                painter.circle_filled(Pos2::new(x, center.y + knob), 2.2, color);
            }
        }
        TimelineIconKind::Balance => {
            for y in [-6.5, 6.5] {
                let line = [-6.5, 6.5].map(|x| Pos2::new(center.x + x, center.y + y));
                stroke_segment(painter, line[0], line[1], stroke);
            }
            for (x, half) in [(-4.5, 1.5), (-1.5, 3.8), (1.5, 2.6), (4.5, 3.8)] {
                let x = center.x + x;
                let bar = [Pos2::new(x, center.y - half), Pos2::new(x, center.y + half)];
                stroke_segment(painter, bar[0], bar[1], stroke);
            }
        }
        TimelineIconKind::Speed => {
            let hub = Pos2::new(center.x, center.y + 3.0);
            arc(
                painter,
                hub,
                6.5,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                14,
                stroke,
            );
            stroke_segment(painter, hub, hub + egui::Vec2::new(3.2, -3.6), stroke);
            painter.circle_filled(hub, 1.4, color);
        }
        // Две стрелки назад, как на кнопке перемотки.
        TimelineIconKind::Reverse => {
            for tip in [center.x - 6.0, center.x] {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(tip, center.y),
                        Pos2::new(tip + 5.5, center.y - 4.5),
                        Pos2::new(tip + 5.5, center.y + 4.5),
                    ],
                    color,
                    egui::Stroke::NONE,
                ));
            }
        }
        TimelineIconKind::Mirror => {
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y - 6.0),
                Pos2::new(center.x, center.y + 6.0),
                stroke,
            );
            painter.add(egui::Shape::convex_polygon(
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
        TimelineIconKind::Transcript => {
            painter.rect_stroke(area.shrink(2.5), 1.5, stroke, egui::StrokeKind::Inside);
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
            painter.rect_stroke(area.shrink(2.5), 1.0, stroke, egui::StrokeKind::Inside);
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 2.5),
                Pos2::new(center.x, area.bottom() - 2.5),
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
    }
}
