//! Рисованные значки вкладок: фигуры через Painter без шрифтовых глифов.
//! Шрифтовые значки не рисуются в Linux без эмодзи-шрифтов, поэтому рисуем линии.

// Импортируем живописца для линий и кругов.
use egui::Painter;
// Импортируем прямоугольник области значка.
use egui::Rect;
// Импортируем цвет линий и заливок.
use egui::Color32;
// Импортируем точку для концов отрезков.
use egui::Pos2;
// Импортируем обводку линий.
use egui::Stroke;
use egui::Vec2;

// Вид значка: вкладки библиотеки и контролы шапки, плеера и инспектора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Media,
    Audio,
    Text,
    Stickers,
    Graphics,
    Effects,
    Transitions,
    Captions,
    Filters,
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
    // Поднять строку списка выше.
    MoveUp,
    // Опустить строку списка ниже.
    MoveDown,
    // Отдельный переключатель мониторинга звука preview.
    Volume,
    FitFrame,
    Aspect,
    Menu,
    Reset,
    /// Игральная кость: другой случайный вариант.
    Dice,
    /// Круг в кадре: маска.
    Mask,
    /// Два звена цепочки: одно ведёт другое.
    Link,
    /// Прицел: за этим следят.
    Target,
    /// Пипетка: взяться за цвет на кадре.
    Dropper,
    // Корзина: удаление источника из библиотеки.
    Trash,
    Folder,
    /// Треугольник с восклицательным знаком: с этим что-то не так.
    Warning,
    /// Звезда: добавить в избранное.
    Star,
    /// Закрашенная звезда: уже в избранном.
    StarFilled,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
}

// Реализация связи вкладки и значка.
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

/// Уголок вершиной вниз (`direction` = 1) или вверх (`direction` = -1).
fn chevron(painter: &Painter, center: Pos2, direction: f32, stroke: Stroke) {
    let rise = 2.0 * direction;
    let tip = Pos2::new(center.x, center.y + rise);
    for side in [-4.0, 4.0] {
        let end = Pos2::new(center.x + side, center.y - rise);
        stroke_segment(painter, end, tip, stroke);
    }
}

/// Состояние значка: у значков вкладок выбранная вкладка рисуется залитым вариантом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconState {
    /// Обычное состояние: контурный значок.
    Rest,
    /// Вкладка выбрана: залитый значок, если он измерен у эталона.
    Active,
}

// Рисуем значок внутри прямоугольника заданным цветом в обычном состоянии.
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
    draw_icon_state(painter, area, kind, IconState::Rest, color);
}

// Рисуем значок внутри прямоугольника заданным цветом в заданном состоянии.
pub fn draw_icon_state(
    // Живописец текущего слоя.
    painter: &Painter,
    // Прямоугольник области значка.
    area: Rect,
    // Какой значок рисовать.
    kind: IconKind,
    // В каком состоянии: выбранная вкладка рисуется залитым вариантом.
    state: IconState,
    // Цвет линий и заливок.
    color: Color32,
) {
    // Значки вкладок описаны таблицами штрихов: форма измерена по эталону.
    if let Some(glyph) = crate::glyphs::for_icon(kind, state) {
        glyph.paint(painter, area.center(), color);
        return;
    }
    // Считаем центр области для симметрии.
    let center = area.center();
    // Считаем половину меньшего размера для масштаба.
    let radius = area.width().min(area.height()) / 2.0;
    // Собираем обводку линий толщиной 1.5.
    let stroke = Stroke::new(1.5, color);
    // Выбираем рисунок по виду значка.
    match kind {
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
        // Эти виды описаны таблицами штрихов и рисуются выше; сюда они попасть не могут.
        IconKind::Media
        | IconKind::Audio
        | IconKind::Text
        | IconKind::Stickers
        | IconKind::Graphics
        | IconKind::Effects
        | IconKind::Transitions
        | IconKind::Captions
        | IconKind::Layout
        | IconKind::Keyboard
        | IconKind::Minimize
        | IconKind::Maximize
        | IconKind::Close
        | IconKind::Menu
        | IconKind::Play
        | IconKind::FitFrame
        | IconKind::Search
        | IconKind::Sort
        | IconKind::Filter
        | IconKind::Pause
        | IconKind::Reset => {
            unreachable!("значок {kind:?} описан таблицей штрихов")
        }
        IconKind::Dice => {
            let face = Rect::from_center_size(center, Vec2::splat(12.0));
            painter.rect_stroke(face, 2.5, Stroke::new(1.2, color), egui_stroke_kind());
            for along in [-3.0, 0.0, 3.0] {
                painter.circle_filled(center + Vec2::splat(along), 1.1, color);
            }
        }
        IconKind::Dropper => {
            // Пипетка: груша справа сверху, поясок поперёк и трубка к левому нижнему углу.
            let along = Vec2::new(1.0, -1.0) / f32::sqrt(2.0);
            let across = along.rot90();
            let tip = center - along * 7.0;
            painter.line_segment(
                [center + along * 3.0, center + along * 6.5],
                Stroke::new(4.4, color),
            );
            let collar = center + along * 2.0;
            stroke_segment(
                painter,
                collar - across * 3.6,
                collar + across * 3.6,
                stroke,
            );
            for side in [-1.6, 1.6] {
                stroke_segment(
                    painter,
                    collar + across * side,
                    tip + across * side + along * 2.0,
                    stroke,
                );
                stroke_segment(painter, tip + across * side + along * 2.0, tip, stroke);
            }
        }
        IconKind::Link => {
            // Два вытянутых звена по диагонали, заходящие друг за друга.
            let along = Vec2::new(1.0, -1.0) / f32::sqrt(2.0);
            let across = along.rot90();
            let (half_length, half_width) = (radius * 0.52, radius * 0.34);
            for side in [-1.0, 1.0] {
                let middle = center + along * side * radius * 0.42;
                let corner = |length: f32, width: f32| middle + along * length + across * width;
                // Торцы скошены: при таком размере это читается как скругление.
                let straight = half_length - half_width * 0.6;
                let outline = vec![
                    corner(-straight, -half_width),
                    corner(straight, -half_width),
                    corner(half_length, 0.0),
                    corner(straight, half_width),
                    corner(-straight, half_width),
                    corner(-half_length, 0.0),
                ];
                painter.add(egui::Shape::closed_line(outline, Stroke::new(1.3, color)));
            }
        }
        IconKind::Mask => {
            let frame = Rect::from_center_size(center, Vec2::new(13.0, 11.0));
            painter.rect_stroke(frame, 1.5, Stroke::new(1.2, color), egui_stroke_kind());
            painter.circle_filled(center, 2.8, color);
        }
        IconKind::Target => {
            let line = Stroke::new(1.2, color);
            let reach = area.width() * 0.5;
            painter.circle_stroke(center, reach * 0.62, line);
            painter.circle_filled(center, reach * 0.18, color);
            for side in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                let (inner, outer) = (center + side * reach * 0.62, center + side * reach);
                stroke_segment(painter, inner, outer, line);
            }
        }
        IconKind::Plus => {
            // Доля, а не точки: в маленькой кнопке плюс иначе превращается в пылинку.
            let area = area.shrink(area.width() * 0.12);
            stroke_segment(
                painter,
                Pos2::new(center.x, area.top()),
                Pos2::new(center.x, area.bottom()),
                stroke,
            );
            stroke_segment(
                painter,
                Pos2::new(area.left(), center.y),
                Pos2::new(area.right(), center.y),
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
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        IconKind::StepBack => {
            let points = vec![
                Pos2::new(center.x + 4.5, center.y - 6.0),
                Pos2::new(center.x - 4.5, center.y),
                Pos2::new(center.x + 4.5, center.y + 6.0),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        IconKind::StepForward => {
            let points = vec![
                Pos2::new(center.x - 4.5, center.y - 6.0),
                Pos2::new(center.x + 4.5, center.y),
                Pos2::new(center.x - 4.5, center.y + 6.0),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        IconKind::MoveUp => chevron(painter, center, -1.0, stroke),
        IconKind::MoveDown => chevron(painter, center, 1.0, stroke),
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
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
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
        IconKind::Aspect => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::new(radius * 1.7, radius * 1.0)),
                1.0,
                stroke,
                egui_stroke_kind(),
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
        IconKind::Folder => {
            // Язычок папки выше её правой половины.
            let outline = [
                (-5.5, 4.5),
                (-5.5, -4.5),
                (-1.5, -4.5),
                (0.0, -2.5),
                (5.5, -2.5),
                (5.5, 4.5),
            ];
            let points = outline.map(|(x, y)| center + Vec2::new(x, y));
            painter.add(egui::Shape::closed_line(points.to_vec(), stroke));
        }
        IconKind::Star => {
            painter.add(egui::Shape::closed_line(star(center).to_vec(), stroke));
        }
        IconKind::StarFilled => {
            // Звезда вогнутая, поэтому собрана треугольниками от середины.
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(center, color);
            for corner in star(center) {
                mesh.colored_vertex(corner, color);
            }
            for side in 0..STAR_CORNERS as u32 {
                mesh.add_triangle(0, 1 + side, 1 + (side + 1) % STAR_CORNERS as u32);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        IconKind::Warning => {
            let outline = [(0.0, -5.5), (6.0, 5.0), (-6.0, 5.0)];
            let points = outline.map(|(x, y)| center + Vec2::new(x, y));
            painter.add(egui::Shape::closed_line(points.to_vec(), stroke));
            stroke_segment(
                painter,
                center + Vec2::new(0.0, -1.8),
                center + Vec2::new(0.0, 1.4),
                stroke,
            );
            painter.circle_filled(center + Vec2::new(0.0, 3.2), 0.8, color);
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
fn egui_stroke_kind() -> egui::StrokeKind {
    // Используем линию внутри фигуры.
    egui::StrokeKind::Inside
}

/// Углы звезды: пять лучей и пять впадин между ними.
const STAR_CORNERS: usize = 10;

fn star(center: Pos2) -> [Pos2; STAR_CORNERS] {
    std::array::from_fn(|corner| {
        let turn = std::f32::consts::TAU * corner as f32 / STAR_CORNERS as f32;
        let reach = if corner % 2 == 0 { 6.0 } else { 2.7 };
        center + Vec2::angled(turn - std::f32::consts::FRAC_PI_2) * reach
    })
}
