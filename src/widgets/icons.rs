//! Рисованные значки вкладок: фигуры через Painter без шрифтовых глифов.
//! Шрифтовые значки не рисуются в Linux без эмодзи-шрифтов, поэтому рисуем линии.

// Импортируем живописца для линий и кругов.
use eframe::egui::Painter;
// Импортируем прямоугольник области значка.
use eframe::egui::Rect;
// Импортируем цвет линий и заливок.
use eframe::egui::Color32;
// Импортируем точку для концов отрезков.
use eframe::egui::Pos2;
// Импортируем обводку линий.
use crate::library::LibraryTab;
use eframe::egui::Stroke;
use eframe::egui::Vec2;

// Вид значка: вкладки библиотеки и контролы шапки, плеера и инспектора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Media,
    Audio,
    Text,
    Stickers,
    Effects,
    Transitions,
    Captions,
    Filters,
    Adjustment,
    Search,
    Plus,
    Grid,
    List,
    Sort,
    Filter,
    Layout,
    Keyboard,
    Share,
    Export,
    Close,
    Minimize,
    Maximize,
    // Обычное воспроизведение.
    Play,
    // Пауза воспроизведения.
    Pause,
    // Переход к началу последовательности.
    JumpStart,
    // Шаг на один кадр назад.
    StepBack,
    // Шаг на один кадр вперёд.
    StepForward,
    // Переход к концу последовательности.
    JumpEnd,
    // Отдельный переключатель мониторинга звука preview.
    Volume,
    FitFrame,
    Aspect,
    Menu,
    Reset,
    // Корзина: удаление источника из библиотеки.
    Trash,
    Diamond,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
}

// Реализация связи вкладки и значка.
impl IconKind {
    // Возвращаем значок для вкладки библиотеки.
    pub fn for_tab(tab: LibraryTab) -> Self {
        // Выбираем вариант по вкладке.
        match tab {
            // Медиа рисуем папкой.
            LibraryTab::Media => Self::Media,
            // Аудио рисуем волной.
            LibraryTab::Audio => Self::Audio,
            // Текст рисуем буквой.
            LibraryTab::Text => Self::Text,
            // Наклейки рисуем улыбкой.
            LibraryTab::Stickers => Self::Stickers,
            // Эффекты рисуем искрой.
            LibraryTab::Effects => Self::Effects,
            LibraryTab::Transitions => Self::Transitions,
            LibraryTab::Captions => Self::Captions,
            LibraryTab::Filters => Self::Filters,
            // Настройку рисуем ползунками.
            LibraryTab::Adjustment => Self::Adjustment,
        }
    }
}

// Рисуем отрезок между двумя точками заданной обводкой.
pub(crate) fn stroke_segment(
    // Живописец текущего слоя.
    painter: &Painter,
    // Начало отрезка.
    start: Pos2,
    // Конец отрезка.
    end: Pos2,
    // Обводка линии.
    stroke: Stroke,
) {
    // Рисуем один отрезок на живописце.
    painter.line_segment([start, end], stroke);
}

// Рисуем значок внутри прямоугольника заданным цветом.
pub fn draw_icon(
    // Живописец текущего слоя.
    painter: &Painter,
    // Прямоугольник области значка.
    area: Rect,
    // Какой значок рисовать.
    kind: IconKind,
    // Цвет линий и заливок.
    color: Color32,
) {
    // Считаем центр области для симметрии.
    let center = area.center();
    // Считаем половину меньшего размера для масштаба.
    let radius = area.width().min(area.height()) / 2.0;
    // Собираем обводку линий толщиной 1.5.
    let stroke = Stroke::new(1.5, color);
    // Выбираем рисунок по виду значка.
    match kind {
        // Папка с треугольником для медиа.
        IconKind::Media => {
            // Рисуем контур папки-кадра.
            painter.rect_stroke(area.shrink(2.0), 2.0, stroke, egui_stroke_kind());
            // Рисуем треугольник воспроизведения внутри.
            let points = vec![
                // Левая вершина треугольника.
                Pos2::new(center.x - 3.0, center.y - 4.5),
                // Правая вершина треугольника.
                Pos2::new(center.x + 4.5, center.y),
                // Нижняя вершина треугольника.
                Pos2::new(center.x - 3.0, center.y + 4.5),
            ];
            // Заливаем треугольник тем же цветом.
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        // Волна для аудио.
        IconKind::Audio => {
            // Рисуем вертикальную ось волны.
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 2.0),
                Pos2::new(center.x, area.bottom() - 2.0),
                stroke,
            );
            // Рисуем пять горизонтальных чёрточек волны.
            for step in -2i32..=2 {
                // Считаем высоту чёрточки: края короче центра.
                let half = 6.0 - (step.abs() as f32) * 2.0;
                // Считаем вертикаль чёрточки.
                let y = center.y + (step as f32) * 3.0;
                // Рисуем чёрточку поперёк оси.
                stroke_segment(
                    painter,
                    Pos2::new(center.x - half, y),
                    Pos2::new(center.x + half, y),
                    stroke,
                );
            }
        }
        // Буква Т линиями для текста.
        IconKind::Text => {
            // Рисуем верхнюю перекладину буквы.
            stroke_segment(
                painter,
                Pos2::new(center.x - 6.0, area.top() + 3.0),
                Pos2::new(center.x + 6.0, area.top() + 3.0),
                stroke,
            );
            // Рисуем ножку буквы вниз.
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 3.0),
                Pos2::new(center.x, area.bottom() - 2.0),
                stroke,
            );
        }
        // Улыбка в круге для наклеек.
        IconKind::Stickers => {
            // Рисуем контур лица.
            painter.circle_stroke(center, radius - 1.0, stroke);
            // Рисуем левый глаз точкой.
            painter.circle_filled(Pos2::new(center.x - 3.5, center.y - 2.5), 1.3, color);
            // Рисуем правый глаз точкой.
            painter.circle_filled(Pos2::new(center.x + 3.5, center.y - 2.5), 1.3, color);
            // Рисуем дугу улыбки тремя отрезками.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.5, center.y + 2.0),
                Pos2::new(center.x - 1.5, center.y + 4.0),
                stroke,
            );
            // Рисуем середину улыбки.
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.5, center.y + 4.0),
                Pos2::new(center.x + 1.5, center.y + 4.0),
                stroke,
            );
            // Рисуем правый край улыбки.
            stroke_segment(
                painter,
                Pos2::new(center.x + 1.5, center.y + 4.0),
                Pos2::new(center.x + 4.5, center.y + 2.0),
                stroke,
            );
        }
        // Звезда-искра для эффектов.
        IconKind::Effects => {
            // Рисуем вертикальный луч искры.
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 1.0),
                Pos2::new(center.x, area.bottom() - 1.0),
                stroke,
            );
            // Рисуем горизонтальный луч искры.
            stroke_segment(
                painter,
                Pos2::new(area.left() + 1.0, center.y),
                Pos2::new(area.right() - 1.0, center.y),
                stroke,
            );
            // Рисуем диагональ слева сверху вправо вниз.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.5, center.y - 4.5),
                Pos2::new(center.x + 4.5, center.y + 4.5),
                stroke,
            );
            // Рисуем диагональ справа сверху влево вниз.
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.5, center.y - 4.5),
                Pos2::new(center.x - 4.5, center.y + 4.5),
                stroke,
            );
        }
        // Две стрелки для переходов.
        IconKind::Transitions => {
            // Рисуем верхнюю стрелку вправо.
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, center.y - 3.5),
                Pos2::new(area.right() - 2.0, center.y - 3.5),
                stroke,
            );
            // Рисуем наконечник верхней стрелки.
            stroke_segment(
                painter,
                Pos2::new(area.right() - 5.0, center.y - 6.0),
                Pos2::new(area.right() - 2.0, center.y - 3.5),
                stroke,
            );
            // Рисуем нижний край наконечника верхней стрелки.
            stroke_segment(
                painter,
                Pos2::new(area.right() - 5.0, center.y - 1.0),
                Pos2::new(area.right() - 2.0, center.y - 3.5),
                stroke,
            );
            // Рисуем нижнюю стрелку влево.
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, center.y + 3.5),
                Pos2::new(area.right() - 2.0, center.y + 3.5),
                stroke,
            );
            // Рисуем наконечник нижней стрелки.
            stroke_segment(
                painter,
                Pos2::new(area.left() + 5.0, center.y + 1.0),
                Pos2::new(area.left() + 2.0, center.y + 3.5),
                stroke,
            );
            // Рисуем нижний край наконечника нижней стрелки.
            stroke_segment(
                painter,
                Pos2::new(area.left() + 5.0, center.y + 6.0),
                Pos2::new(area.left() + 2.0, center.y + 3.5),
                stroke,
            );
        }
        // Круг с полосами для фильтров.
        IconKind::Filters => {
            // Рисуем контур круга.
            painter.circle_stroke(center, radius - 1.0, stroke);
            // Рисуем верхнюю полосу внутри круга.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y - 2.5),
                Pos2::new(center.x + 5.0, center.y - 2.5),
                stroke,
            );
            // Рисуем нижнюю полосу внутри круга.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y + 2.5),
                Pos2::new(center.x + 5.0, center.y + 2.5),
                stroke,
            );
        }
        // Три ползунка для настройки.
        IconKind::Adjustment => {
            // Рисуем три горизонтальные линии ползунков.
            for step in -1i32..=1 {
                // Считаем вертикаль линии.
                let y = center.y + (step as f32) * 5.0;
                // Рисуем линию ползунка.
                stroke_segment(
                    painter,
                    Pos2::new(area.left() + 1.0, y),
                    Pos2::new(area.right() - 1.0, y),
                    stroke,
                );
                // Считаем горизонталь ручки: чередуем стороны.
                let x = center.x + (step as f32) * 3.0;
                // Рисуем круглую ручку ползунка.
                painter.circle_filled(Pos2::new(x, y), 2.2, color);
            }
        }
        IconKind::Captions => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::new(radius * 1.6, radius * 1.15)),
                1.5,
                stroke,
                egui_stroke_kind(),
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y + 1.5),
                Pos2::new(center.x + 5.0, center.y + 1.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y + 4.0),
                Pos2::new(center.x + 3.0, center.y + 4.0),
                stroke,
            );
        }
        IconKind::Search => {
            painter.circle_stroke(
                Pos2::new(center.x - 1.2, center.y - 1.2),
                radius * 0.55,
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 2.0, center.y + 2.0),
                Pos2::new(center.x + 5.5, center.y + 5.5),
                stroke,
            );
        }
        IconKind::Plus => {
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 3.0),
                Pos2::new(center.x, area.bottom() - 3.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(area.left() + 3.0, center.y),
                Pos2::new(area.right() - 3.0, center.y),
                stroke,
            );
        }
        IconKind::Grid => {
            for row in 0..2 {
                for column in 0..2 {
                    let cell = Rect::from_min_size(
                        Pos2::new(
                            center.x - 5.5 + column as f32 * 6.5,
                            center.y - 5.5 + row as f32 * 6.5,
                        ),
                        Vec2::splat(5.0),
                    );
                    painter.rect_stroke(cell, 1.0, stroke, egui_stroke_kind());
                }
            }
        }
        IconKind::List => {
            for step in -1i32..=1 {
                let y = center.y + step as f32 * 4.5;
                painter.circle_filled(Pos2::new(center.x - 5.0, y), 1.2, color);
                stroke_segment(
                    painter,
                    Pos2::new(center.x - 2.0, y),
                    Pos2::new(center.x + 6.0, y),
                    stroke,
                );
            }
        }
        IconKind::Sort => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.0, area.top() + 2.0),
                Pos2::new(center.x - 1.0, area.bottom() - 2.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.0, area.bottom() - 2.0),
                Pos2::new(center.x - 4.0, area.bottom() - 5.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 3.0, area.top() + 2.0),
                Pos2::new(center.x + 3.0, area.bottom() - 2.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 3.0, area.top() + 2.0),
                Pos2::new(center.x + 6.0, area.top() + 5.0),
                stroke,
            );
        }
        IconKind::Filter => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 6.0, center.y - 4.5),
                Pos2::new(center.x + 6.0, center.y - 4.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 6.0, center.y - 4.5),
                Pos2::new(center.x - 1.5, center.y + 1.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 6.0, center.y - 4.5),
                Pos2::new(center.x + 1.5, center.y + 1.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.5, center.y + 1.0),
                Pos2::new(center.x - 1.5, center.y + 6.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 1.5, center.y + 1.0),
                Pos2::new(center.x + 1.5, center.y + 4.0),
                stroke,
            );
        }
        IconKind::Layout => {
            painter.rect_stroke(area.shrink(2.5), 1.5, stroke, egui_stroke_kind());
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 2.5),
                Pos2::new(center.x, area.bottom() - 2.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, center.y),
                Pos2::new(area.right() - 2.5, center.y),
                stroke,
            );
        }
        IconKind::Keyboard => {
            painter.rect_stroke(area.shrink(2.0), 1.5, stroke, egui_stroke_kind());
            for row in 0..2 {
                for column in 0..3 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(
                                center.x - 5.0 + column as f32 * 4.0,
                                center.y - 3.0 + row as f32 * 4.0,
                            ),
                            Vec2::splat(2.2),
                        ),
                        0.5,
                        color,
                    );
                }
            }
        }
        IconKind::Share => {
            painter.circle_filled(Pos2::new(center.x + 3.5, center.y - 4.0), 1.6, color);
            painter.circle_filled(Pos2::new(center.x - 4.0, center.y), 1.6, color);
            painter.circle_filled(Pos2::new(center.x + 3.5, center.y + 4.0), 1.6, color);
            stroke_segment(
                painter,
                Pos2::new(center.x + 3.0, center.y - 3.2),
                Pos2::new(center.x - 3.2, center.y - 0.4),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 3.0, center.y + 3.2),
                Pos2::new(center.x - 3.2, center.y + 0.4),
                stroke,
            );
        }
        IconKind::Export => {
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 1.5),
                Pos2::new(center.x, center.y + 2.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 1.5),
                Pos2::new(center.x - 3.5, area.top() + 5.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 1.5),
                Pos2::new(center.x + 3.5, area.top() + 5.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, center.y + 2.0),
                Pos2::new(area.left() + 2.0, area.bottom() - 2.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(area.right() - 2.0, center.y + 2.0),
                Pos2::new(area.right() - 2.0, area.bottom() - 2.0),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, area.bottom() - 2.0),
                Pos2::new(area.right() - 2.0, area.bottom() - 2.0),
                stroke,
            );
        }
        IconKind::Close => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.5, center.y - 4.5),
                Pos2::new(center.x + 4.5, center.y + 4.5),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.5, center.y - 4.5),
                Pos2::new(center.x - 4.5, center.y + 4.5),
                stroke,
            );
        }
        IconKind::Minimize => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.0, center.y),
                Pos2::new(center.x + 5.0, center.y),
                stroke,
            );
        }
        IconKind::Maximize => {
            painter.rect_stroke(area.shrink(3.5), 1.0, stroke, egui_stroke_kind());
        }
        IconKind::Play => {
            let points = vec![
                Pos2::new(center.x - 3.5, center.y - 6.0),
                Pos2::new(center.x + 6.0, center.y),
                Pos2::new(center.x - 3.5, center.y + 6.0),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        IconKind::Pause => {
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x - 3.0, center.y), Vec2::new(3.0, 11.0)),
                1.0,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x + 3.0, center.y), Vec2::new(3.0, 11.0)),
                1.0,
                color,
            );
        }
        IconKind::JumpStart => {
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.5, center.y - 6.0),
                Pos2::new(center.x - 5.5, center.y + 6.0),
                stroke,
            );
            let points = vec![
                Pos2::new(center.x + 5.0, center.y - 6.0),
                Pos2::new(center.x - 3.0, center.y),
                Pos2::new(center.x + 5.0, center.y + 6.0),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        IconKind::StepBack => {
            let points = vec![
                Pos2::new(center.x + 4.5, center.y - 6.0),
                Pos2::new(center.x - 4.5, center.y),
                Pos2::new(center.x + 4.5, center.y + 6.0),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        IconKind::StepForward => {
            let points = vec![
                Pos2::new(center.x - 4.5, center.y - 6.0),
                Pos2::new(center.x + 4.5, center.y),
                Pos2::new(center.x - 4.5, center.y + 6.0),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        IconKind::JumpEnd => {
            stroke_segment(
                painter,
                Pos2::new(center.x + 5.5, center.y - 6.0),
                Pos2::new(center.x + 5.5, center.y + 6.0),
                stroke,
            );
            let points = vec![
                Pos2::new(center.x - 5.0, center.y - 6.0),
                Pos2::new(center.x + 3.0, center.y),
                Pos2::new(center.x - 5.0, center.y + 6.0),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                color,
                Stroke::NONE,
            ));
        }
        IconKind::Volume => {
            for (index, height) in [4.0, 8.0, 6.0, 10.0].iter().enumerate() {
                let x = center.x - 6.0 + index as f32 * 4.0;
                stroke_segment(
                    painter,
                    Pos2::new(x, center.y - height / 2.0),
                    Pos2::new(x, center.y + height / 2.0),
                    stroke,
                );
            }
        }
        IconKind::FitFrame => {
            painter.rect_stroke(area.shrink(3.0), 1.0, stroke, egui_stroke_kind());
            painter.circle_filled(center, 1.5, color);
        }
        IconKind::Aspect => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::new(radius * 1.7, radius * 1.0)),
                1.0,
                stroke,
                egui_stroke_kind(),
            );
        }
        IconKind::Menu => {
            for step in -1i32..=1 {
                let y = center.y + step as f32 * 4.0;
                stroke_segment(
                    painter,
                    Pos2::new(center.x - 5.5, y),
                    Pos2::new(center.x + 5.5, y),
                    stroke,
                );
            }
        }
        IconKind::Reset => {
            let pi = std::f32::consts::PI;
            for step in 0..10 {
                let a = -pi * 0.1 + step as f32 / 10.0 * pi * 1.5;
                let b = -pi * 0.1 + (step + 1) as f32 / 10.0 * pi * 1.5;
                stroke_segment(
                    painter,
                    Pos2::new(center.x + 5.0 * a.cos(), center.y + 5.0 * a.sin()),
                    Pos2::new(center.x + 5.0 * b.cos(), center.y + 5.0 * b.sin()),
                    stroke,
                );
            }
            stroke_segment(
                painter,
                Pos2::new(center.x + 5.0, center.y - 1.0),
                Pos2::new(center.x + 2.0, center.y - 4.0),
                stroke,
            );
        }
        IconKind::Trash => {
            // Крышка корзины идёт поперёк значка.
            stroke_segment(
                painter,
                Pos2::new(center.x - 5.5, center.y - 3.5),
                Pos2::new(center.x + 5.5, center.y - 3.5),
                stroke,
            );
            // Ручка крышки стоит по центру.
            stroke_segment(
                painter,
                Pos2::new(center.x - 1.5, center.y - 5.5),
                Pos2::new(center.x + 1.5, center.y - 5.5),
                stroke,
            );
            // Стенки корзины сходятся книзу.
            stroke_segment(
                painter,
                Pos2::new(center.x - 4.0, center.y - 3.5),
                Pos2::new(center.x - 3.0, center.y + 5.5),
                stroke,
            );
            // Правая стенка корзины.
            stroke_segment(
                painter,
                Pos2::new(center.x + 4.0, center.y - 3.5),
                Pos2::new(center.x + 3.0, center.y + 5.5),
                stroke,
            );
            // Дно корзины замыкает стенки.
            stroke_segment(
                painter,
                Pos2::new(center.x - 3.0, center.y + 5.5),
                Pos2::new(center.x + 3.0, center.y + 5.5),
                stroke,
            );
        }
        IconKind::Diamond => {
            let points = vec![
                Pos2::new(center.x, center.y - 5.0),
                Pos2::new(center.x + 5.0, center.y),
                Pos2::new(center.x, center.y + 5.0),
                Pos2::new(center.x - 5.0, center.y),
            ];
            painter.add(eframe::egui::Shape::convex_polygon(
                points,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
        IconKind::AlignLeft => {
            stroke_segment(
                painter,
                Pos2::new(area.left() + 3.0, area.top() + 2.0),
                Pos2::new(area.left() + 3.0, area.bottom() - 2.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(center.x - 2.0, center.y - 4.0),
                    Vec2::new(7.0, 8.0),
                ),
                1.0,
                color,
            );
        }
        IconKind::AlignCenter => {
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top() + 2.0),
                Pos2::new(center.x, area.bottom() - 2.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_center_size(center, Vec2::new(8.0, 8.0)),
                1.0,
                color,
            );
        }
        IconKind::AlignRight => {
            stroke_segment(
                painter,
                Pos2::new(area.right() - 3.0, area.top() + 2.0),
                Pos2::new(area.right() - 3.0, area.bottom() - 2.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(center.x - 5.0, center.y - 4.0),
                    Vec2::new(7.0, 8.0),
                ),
                1.0,
                color,
            );
        }
        IconKind::AlignTop => {
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, area.top() + 3.0),
                Pos2::new(area.right() - 2.0, area.top() + 3.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(center.x - 4.0, center.y - 2.0),
                    Vec2::new(8.0, 7.0),
                ),
                1.0,
                color,
            );
        }
        IconKind::AlignMiddle => {
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, center.y),
                Pos2::new(area.right() - 2.0, center.y),
                stroke,
            );
            painter.rect_filled(
                Rect::from_center_size(center, Vec2::new(8.0, 8.0)),
                1.0,
                color,
            );
        }
        IconKind::AlignBottom => {
            stroke_segment(
                painter,
                Pos2::new(area.left() + 2.0, area.bottom() - 3.0),
                Pos2::new(area.right() - 2.0, area.bottom() - 3.0),
                stroke,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(center.x - 4.0, center.y - 5.0),
                    Vec2::new(8.0, 7.0),
                ),
                1.0,
                color,
            );
        }
    }
}

// Возвращаем сплошной тип штриха для контуров.
fn egui_stroke_kind() -> eframe::egui::StrokeKind {
    // Используем линию внутри фигуры.
    eframe::egui::StrokeKind::Inside
}

// Тесты значков: проверяем связь с вкладками.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля значков.
    use super::*;
    // Проверяем, что каждая вкладка превращается в значок без паники.
    #[test]
    // Тест полноты связи вкладок и значков.
    fn every_tab_has_an_icon() {
        // Перебираем все вкладки библиотеки.
        for tab in LibraryTab::ALL {
            // Строим значок для вкладки.
            let kind = IconKind::for_tab(tab);
            // Проверяем обратное соответствие через повторный вызов.
            let again = IconKind::for_tab(tab);
            // Утверждаем устойчивость отображения.
            assert_eq!(kind, again);
        }
    }
}
