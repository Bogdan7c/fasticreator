//! Рамка окна без системного оформления: изменение размера за кромки.
//!
//! Окно рисуется без системной рамы (`with_decorations(false)`), поэтому за перемещение,
//! разворот и закрытие отвечает интерфейс: перемещение и разворот живут в шапке
//! (см. [`crate::ui::top_bar`]), а изменение размера — здесь. Без этих полос окно без рамы
//! нельзя растянуть мышью: системной рамки, за которую тянут, у него нет.
//!
//! Полосы захвата узкие и лежат по самому краю окна. Изменение размера начинается командой окна:
//! саму тягу и её окончание ведёт система, поэтому окно ведёт себя как обычное, а не как
//! самодельная отрисовка. Развёрнутому окну кромки не отдаются: его размером распоряжается система.

// Импортируем рисование, курсор и команду изменения размера окна.
use eframe::egui::{CursorIcon, Id, Rect, ResizeDirection, Sense, Ui, ViewportCommand};

// Ширина полосы захвата у кромки окна: она же сторона углового квадрата.
const EDGE_BAND: f32 = 6.0;

// Одна полоса захвата: имя для номера, прямоугольник и направление тяги.
#[derive(Debug, Clone, Copy)]
struct EdgeZone {
    // Постоянное имя полосы: по нему egui различает её между кадрами.
    name: &'static str,
    // Прямоугольник полосы в точках окна.
    rect: Rect,
    // В какую сторону тянется окно за эту полосу.
    direction: ResizeDirection,
}

// Рисуем полосы захвата по кромкам и углам окна.
// Вызывается последним: полосы должны получать ввод раньше панелей под ними.
pub fn resize_edges(
    // Место отрисовки: полосы считаются от полного прямоугольника окна.
    ui: &mut Ui,
) {
    // Узнаём, развёрнуто ли окно: развёрнутое окно размером не управляется.
    let maximized = ui
        .input(|input| input.viewport().maximized)
        .unwrap_or(false);
    // Развёрнутому окну кромки не нужны: иначе тяга у края экрана спорила бы с системой.
    if maximized {
        // Выходим, не занимая ввод.
        return;
    }
    // Полный прямоугольник окна: от него отсчитываются кромки.
    let area = ui.max_rect();
    // Полоса не должна занимать половину маленького окна: иначе панели остались бы без ввода.
    let band = EDGE_BAND
        // Ограничиваем полосу четвертью ширины окна.
        .min(area.width() * 0.25)
        // И четвертью высоты.
        .min(area.height() * 0.25);
    // В вырожденном окне полосы смысла не имеют.
    if band <= 0.0 {
        // Выходим, не занимая ввод.
        return;
    }
    // Перебираем полосы в порядке отрисовки: сначала стороны, затем углы.
    // Угол регистрируется позже, поэтому в углу побеждает именно он.
    for zone in edge_zones(area, band) {
        // Спрашиваем у egui отклик полосы: она ловит только перетаскивание, клики ей не нужны.
        let response = ui.interact(zone.rect, Id::new(zone.name), Sense::drag());
        // Под курсором показываем, что за эту полосу можно тянуть.
        if response.hovered() {
            // Курсор подсказывает направление тяги.
            ui.ctx().set_cursor_icon(cursor_for(zone.direction));
        }
        // Тяга началась: просим окно изменить размер в эту сторону.
        if response.drag_started() {
            // Команду исполняет система: она же ведёт тягу до отпускания кнопки.
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(zone.direction));
        }
    }
}

// Собираем все полосы захвата: четыре стороны и четыре угла.
fn edge_zones(
    // Полный прямоугольник окна.
    area: Rect,
    // Толщина полосы захвата и сторона углового квадрата.
    band: f32,
) -> Vec<EdgeZone> {
    // Отдаём полосы в порядке отрисовки: стороны, затем углы.
    vec![
        // Верхняя сторона растягивает окно вверх.
        edge_zone("window_edge_north", area, band, ResizeDirection::North),
        // Нижняя сторона растягивает окно вниз.
        edge_zone("window_edge_south", area, band, ResizeDirection::South),
        // Левая сторона растягивает окно влево.
        edge_zone("window_edge_west", area, band, ResizeDirection::West),
        // Правая сторона растягивает окно вправо.
        edge_zone("window_edge_east", area, band, ResizeDirection::East),
        // Левый верхний угол тянет окно по двум осям.
        corner_zone(
            "window_corner_north_west",
            area,
            band,
            ResizeDirection::NorthWest,
        ),
        // Правый верхний угол.
        corner_zone(
            "window_corner_north_east",
            area,
            band,
            ResizeDirection::NorthEast,
        ),
        // Левый нижний угол.
        corner_zone(
            "window_corner_south_west",
            area,
            band,
            ResizeDirection::SouthWest,
        ),
        // Правый нижний угол.
        corner_zone(
            "window_corner_south_east",
            area,
            band,
            ResizeDirection::SouthEast,
        ),
    ]
}

// Собираем полосу вдоль стороны окна.
fn edge_zone(
    // Постоянное имя полосы.
    name: &'static str,
    // Полный прямоугольник окна.
    area: Rect,
    // Толщина полосы захвата.
    band: f32,
    // Направление тяги: у стороны оно одноосное.
    direction: ResizeDirection,
) -> EdgeZone {
    // Полоса лежит по кромке: её толщина равна полосе захвата, а длина — стороне окна.
    let rect = match direction {
        // Верхняя сторона: полоса прижата к верхнему краю.
        ResizeDirection::North => Rect::from_min_max(
            // Левый верхний угол полосы.
            area.left_top(),
            // Правый нижний угол полосы.
            eframe::egui::pos2(area.right(), area.top() + band),
        ),
        // Нижняя сторона: полоса прижата к нижнему краю.
        ResizeDirection::South => Rect::from_min_max(
            // Левый верхний угол полосы.
            eframe::egui::pos2(area.left(), area.bottom() - band),
            // Правый нижний угол полосы.
            area.right_bottom(),
        ),
        // Левая сторона: полоса прижата к левому краю.
        ResizeDirection::West => Rect::from_min_max(
            // Левый верхний угол полосы.
            area.left_top(),
            // Правый нижний угол полосы.
            eframe::egui::pos2(area.left() + band, area.bottom()),
        ),
        // Остаётся правая сторона: у стороны других направлений нет.
        _ => Rect::from_min_max(
            // Левый верхний угол полосы.
            eframe::egui::pos2(area.right() - band, area.top()),
            // Правый нижний угол полосы.
            area.right_bottom(),
        ),
    };
    // Отдаём собранную полосу.
    EdgeZone {
        // Имя полосы.
        name,
        // Прямоугольник полосы.
        rect,
        // Направление тяги.
        direction,
    }
}

// Собираем квадрат в углу окна: он тянет окно сразу по двум осям.
fn corner_zone(
    // Постоянное имя полосы.
    name: &'static str,
    // Полный прямоугольник окна.
    area: Rect,
    // Сторона квадрата: она равна полосе захвата.
    band: f32,
    // Направление тяги: у угла оно двухосное.
    direction: ResizeDirection,
) -> EdgeZone {
    // Угол занимает квадрат полосы захвата в своём углу окна.
    let rect = match direction {
        // Левый верхний угол.
        ResizeDirection::NorthWest => Rect::from_min_max(
            // Начало квадрата.
            area.left_top(),
            // Конец квадрата.
            eframe::egui::pos2(area.left() + band, area.top() + band),
        ),
        // Правый верхний угол.
        ResizeDirection::NorthEast => Rect::from_min_max(
            // Начало квадрата.
            eframe::egui::pos2(area.right() - band, area.top()),
            // Конец квадрата.
            eframe::egui::pos2(area.right(), area.top() + band),
        ),
        // Левый нижний угол.
        ResizeDirection::SouthWest => Rect::from_min_max(
            // Начало квадрата.
            eframe::egui::pos2(area.left(), area.bottom() - band),
            // Конец квадрата.
            eframe::egui::pos2(area.left() + band, area.bottom()),
        ),
        // Остаётся правый нижний угол.
        _ => Rect::from_min_max(
            // Начало квадрата.
            eframe::egui::pos2(area.right() - band, area.bottom() - band),
            // Конец квадрата.
            area.right_bottom(),
        ),
    };
    // Отдаём собранный угол.
    EdgeZone {
        // Имя полосы.
        name,
        // Прямоугольник полосы.
        rect,
        // Направление тяги.
        direction,
    }
}

// Подбираем курсор по направлению тяги: он показывает, куда поедет окно.
fn cursor_for(direction: ResizeDirection) -> CursorIcon {
    // Направления у egui названы так же, как курсоры: переводим один в другой.
    match direction {
        // Тяга вверх.
        ResizeDirection::North => CursorIcon::ResizeNorth,
        // Тяга вниз.
        ResizeDirection::South => CursorIcon::ResizeSouth,
        // Тяга влево.
        ResizeDirection::West => CursorIcon::ResizeWest,
        // Тяга вправо.
        ResizeDirection::East => CursorIcon::ResizeEast,
        // Тяга вверх и влево.
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        // Тяга вверх и вправо.
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        // Тяга вниз и влево.
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
        // Тяга вниз и вправо.
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
    }
}

// Тесты кромок окна: полосы лежат по краям и начинают изменение размера.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем типы для кадра без окна.
    use eframe::egui::{
        Context, Event, Modifiers, PointerButton, Pos2, RawInput, Vec2, ViewportId,
    };

    // Размер проверяемого окна совпадает с типовым окном редактора.
    const WINDOW: Vec2 = Vec2::new(1200.0, 640.0);

    // Собираем ввод кадра с заданными событиями.
    fn input_with(events: Vec<Event>) -> RawInput {
        // Экран начинается в нуле и совпадает по размеру с проверяемым окном.
        RawInput {
            // Размер проверяемого окна.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            // Время кадра: по нему egui разбирает нажатие.
            time: Some(0.0),
            // События мыши.
            events,
            // Окно в фокусе.
            focused: true,
            // Остальной ввод пуст.
            ..RawInput::default()
        }
    }

    // Прогоняем кадр с полосами захвата и собираем команды окна.
    fn commands(context: &Context, events: Vec<Event>) -> Vec<ViewportCommand> {
        // Рисуем кадр: полосы захвата занимают место сами, без панелей.
        let mut output = context.run_ui(input_with(events), resize_edges);
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Команды окна лежат в выводе кадра по идентификатору окна.
        output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default()
    }

    // Проверяем, что тяга за правую кромку просит окно изменить размер вправо.
    #[test]
    fn dragging_the_right_edge_starts_a_resize() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Первый кадр: полосы занимают место, egui запоминает их прямоугольники.
        let _ = commands(&context, Vec::new());
        // Точка у правой кромки окна.
        let edge = Pos2::new(WINDOW.x - 2.0, WINDOW.y / 2.0);
        // Второй кадр: курсор встаёт на кромку без нажатия.
        let hovered = commands(&context, vec![Event::PointerMoved(edge)]);
        // Одно наведение размер не меняет: кромка ждёт нажатия.
        assert!(!hovered.contains(&ViewportCommand::BeginResize(ResizeDirection::East)));
        // Третий кадр: кнопка мыши нажата на кромке.
        let pressed = commands(
            &context,
            vec![
                // Курсор остаётся на кромке.
                Event::PointerMoved(edge),
                // Кнопка мыши нажата: система получает право вести тягу.
                Event::PointerButton {
                    // Точка нажатия.
                    pos: edge,
                    // Основная кнопка мыши.
                    button: PointerButton::Primary,
                    // Нажатие.
                    pressed: true,
                    // Модификаторы не участвуют.
                    modifiers: Modifiers::default(),
                },
            ],
        );
        // Окно просит изменить размер вправо: направление задаёт полоса, а не сторона движения.
        assert!(
            pressed.contains(&ViewportCommand::BeginResize(ResizeDirection::East)),
            "команды окна: {pressed:?}",
        );
    }

    // Проверяем, что тяга за левый верхний угол просит изменение размера по двум осям.
    #[test]
    fn dragging_the_corner_starts_a_two_axis_resize() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Первый кадр: полосы занимают место.
        let _ = commands(&context, Vec::new());
        // Точка в левом верхнем углу окна.
        let corner = Pos2::new(1.0, 1.0);
        // Второй кадр: курсор встаёт в угол и нажимает кнопку.
        let pressed = commands(
            &context,
            vec![
                // Курсор встаёт в угол.
                Event::PointerMoved(corner),
                // Кнопка мыши нажата.
                Event::PointerButton {
                    // Точка нажатия.
                    pos: corner,
                    // Основная кнопка мыши.
                    button: PointerButton::Primary,
                    // Нажатие.
                    pressed: true,
                    // Модификаторы не участвуют.
                    modifiers: Modifiers::default(),
                },
            ],
        );
        // В углу побеждает угловая полоса, а не сторона: окно едет по двум осям.
        assert!(
            pressed.contains(&ViewportCommand::BeginResize(ResizeDirection::NorthWest)),
            "команды окна: {pressed:?}",
        );
    }

    // Проверяем, что полосы захвата не заходят в середину окна.
    #[test]
    fn edges_stay_at_the_window_border() {
        // Полный прямоугольник окна.
        let area = Rect::from_min_size(Pos2::ZERO, WINDOW);
        // Собираем все полосы.
        let zones = edge_zones(area, EDGE_BAND);
        // Проверяем каждую полосу.
        for zone in zones {
            // Полоса лежит внутри окна.
            assert!(area.contains_rect(zone.rect), "полоса {zone:?} вне окна");
            // Полоса не заходит в середину окна.
            assert!(
                !zone.rect.contains(area.center()),
                "полоса {zone:?} в центре"
            );
            // Толщина полосы не больше полосы захвата: сторона тянется вдоль окна, угол — квадрат.
            let thickness = zone.rect.width().min(zone.rect.height());
            // Проверяем толщину полосы.
            assert!(thickness <= EDGE_BAND, "полоса {zone:?} слишком толста");
        }
    }
}
